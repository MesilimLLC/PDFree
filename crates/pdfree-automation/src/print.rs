//! Platform printing primitives shared by automation and the GUI.
//!
//! Semantics are async-handoff on every platform: success means the operating
//! system accepted the job, never that paper printed. Windows retains the
//! print copy for the shell handler/spooler; Linux and macOS write into a
//! private `0700` directory that is removed after `lp` accepts or rejects the job.

use crate::{AutoError, AutomationSession, PrintResult, PrintSubmission};
use pdfree_protocol::Diagnostic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static PRINT_COPY_ID: AtomicU64 = AtomicU64::new(0);

/// A reserved print-copy location produced by [`create_print_target`].
pub struct PrintCopyTarget {
    path: PathBuf,
    /// Linux and macOS: the private `0700` directory removed by cleanup.
    private_directory: Option<PathBuf>,
}

impl PrintCopyTarget {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrintCopyTarget {
    /// Linux and macOS print copies live in a private directory that must not
    /// survive the handoff, however the target is released — normal cleanup, an
    /// early error return, a worker closure dropped on spawn failure, or GUI
    /// editor state reset mid-print. Windows copies are intentionally retained
    /// for the asynchronous shell handler/spooler, so this is a no-op there.
    fn drop(&mut self) {
        if let Some(directory) = self.private_directory.take() {
            // Recursive: a release while the engine was still staging can
            // leave more than the published copy, and the directory is
            // private to this process either way.
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

/// Reserve a collision-free print-copy path. `stem` and `operation` make the
/// Windows file name diagnosable; collision freedom comes from a process-wide
/// sequence plus the process id, not from caller-supplied values.
pub fn create_print_target(stem: &str, operation: u64) -> Result<PrintCopyTarget, AutoError> {
    create_platform_target(stem, operation)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn create_platform_target(_stem: &str, _operation: u64) -> Result<PrintCopyTarget, AutoError> {
    use std::os::unix::fs::DirBuilderExt;

    for _ in 0..64 {
        let id = PRINT_COPY_ID.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("pdfree-print-{}-{id}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&directory) {
            Ok(()) => {
                return Ok(PrintCopyTarget {
                    path: directory.join("print.pdf"),
                    private_directory: Some(directory),
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(AutoError::engine_message(format!(
                    "Could not prepare a private print folder: {error}"
                )));
            }
        }
    }
    Err(AutoError::engine(
        "Could not reserve a private print folder.",
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn create_platform_target(stem: &str, operation: u64) -> Result<PrintCopyTarget, AutoError> {
    let stem = if stem.is_empty() { "document" } else { stem };
    let directory = std::env::temp_dir().join("pdfree-print");
    if std::fs::create_dir_all(&directory).is_err() {
        return Err(AutoError::engine(
            "Could not prepare a print copy in the temp folder.",
        ));
    }
    // Print copies remain on disk for the asynchronous spooler. Use a
    // process-wide sequence so concurrent documents cannot choose the same
    // path, even when their operation counters match. The engine validates
    // the copy's file name against the 255 UTF-16 unit Windows limit, so the
    // stem is truncated to whatever the fixed suffix leaves room for;
    // trimming a document-name prefix never affects collision freedom, which
    // comes from the process id and sequence.
    for _ in 0..64 {
        let id = PRINT_COPY_ID.fetch_add(1, Ordering::Relaxed);
        let suffix = format!("-print-{}-{operation}-{id}.pdf", std::process::id());
        let budget = 255_usize.saturating_sub(suffix.encode_utf16().count());
        let mut units = 0;
        let mut end = stem.len();
        for (index, ch) in stem.char_indices() {
            if units + ch.len_utf16() > budget {
                end = index;
                break;
            }
            units += ch.len_utf16();
        }
        // Truncation can leave a trailing space or period, which Windows
        // rejects in file names; fall back rather than produce an unusable
        // target.
        let trimmed = stem[..end].trim_end_matches([' ', '.']);
        let bounded = if trimmed.is_empty() {
            "document"
        } else {
            trimmed
        };
        let candidate = directory.join(format!("{bounded}{suffix}"));
        if std::fs::symlink_metadata(&candidate).is_err() {
            return Ok(PrintCopyTarget {
                path: candidate,
                private_directory: None,
            });
        }
    }
    Err(AutoError::engine(
        "Could not reserve a print copy path in the temp folder.",
    ))
}

/// Release the target after the platform handoff resolves. The actual
/// removal happens in `Drop`; this function exists so call sites read
/// explicitly at the point the copy's lifetime intentionally ends.
pub fn cleanup_print_target(target: PrintCopyTarget) {
    drop(target);
}

/// Submit `path` to the operating system print path. On Windows this is the
/// asynchronous shell `print` verb; on Linux and macOS it is the blocking `lp`
/// submission primitive (the GUI wraps it in its own worker thread).
///
/// The path must be a disposable print copy the caller owns: on Linux and
/// macOS its permissions are tightened to owner-only before submission.
pub fn invoke_system_print(path: &Path) -> Result<PrintSubmission, AutoError> {
    platform_invoke_print(path)
}

#[cfg(target_os = "windows")]
fn platform_invoke_print(path: &Path) -> Result<PrintSubmission, AutoError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let operation: Vec<u16> = "print\0".encode_utf16().collect();
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if result as isize > 32 {
        Ok(PrintSubmission {
            submitted: true,
            platform: "windows".into(),
            async_handoff: true,
            message: None,
        })
    } else {
        Err(AutoError::engine_message(format!(
            "Windows could not start printing (error {}). The print copy is at {}",
            result as isize,
            path.display()
        )))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn platform_invoke_print(path: &Path) -> Result<PrintSubmission, AutoError> {
    submit_to_cups(std::ffi::OsStr::new("lp"), path).map_err(AutoError::engine_message)?;
    Ok(PrintSubmission {
        submitted: true,
        platform: std::env::consts::OS.into(),
        async_handoff: true,
        message: None,
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn platform_invoke_print(path: &Path) -> Result<PrintSubmission, AutoError> {
    Err(AutoError::new(
        pdfree_protocol::ERR_PLATFORM_UNAVAILABLE,
        format!(
            "Printing is only supported on Windows, Linux, and macOS. The print copy is at {}",
            path.display()
        ),
        false,
    ))
}

/// Blocking CUPS submission with a hard timeout, ported from the GUI's
/// implementation so behavior stays single-sourced.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn submit_to_cups(executable: &std::ffi::OsStr, path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    // A hung CUPS client or scheduler must not block saves forever.
    const TIMEOUT: Duration = Duration::from_secs(30);

    let original_permissions = std::fs::metadata(path).ok().map(|meta| meta.permissions());
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("Could not protect the temporary print copy: {error}"))?;
    // stderr is captured into a file next to the copy rather than a pipe: a
    // pipe would need a reader thread bounded against a leaked grandchild
    // holding the write end, and every leak mode there costs a thread and
    // descriptors. With a file there is nothing to drain — the bytes are
    // simply read after the child exits, however many helpers inherited the
    // descriptor.
    let capture_path = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(
            ".pdfree-lp-stderr-{}-{}.tmp",
            std::process::id(),
            PRINT_COPY_ID.fetch_add(1, Ordering::Relaxed)
        ));
    let capture = match std::fs::File::create(&capture_path) {
        Ok(file) => file,
        Err(error) => {
            if let Some(permissions) = original_permissions {
                let _ = std::fs::set_permissions(path, permissions);
            }
            return Err(format!("Could not prepare the print submission: {error}"));
        }
    };
    let mut child = match std::process::Command::new(executable)
        .arg(path)
        // The parent's stdin can be a protocol stream that belongs to it alone.
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(capture))
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_file(&capture_path);
            // lp never saw the file, so nothing may keep the tightened
            // permissions behind the caller's back.
            if let Some(permissions) = original_permissions {
                let _ = std::fs::set_permissions(path, permissions);
            }
            return Err(if error.kind() == std::io::ErrorKind::NotFound {
                cups_missing_client_message()
            } else {
                format!("Could not submit the PDF to CUPS: {error}")
            });
        }
    };
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&capture_path);
                // Only the local lp process was killed; the job may already be
                // queued, so do not claim it was cancelled.
                return Err("CUPS did not respond in time; the print job state is unknown.".into());
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&capture_path);
                return Err(format!("Could not submit the PDF to CUPS: {error}"));
            }
        }
    };
    // lp has exited, so everything it wrote is durable in the capture file;
    // a leaked helper inheriting the descriptor cannot block a plain file
    // read.
    let detail = read_capture_tail(&capture_path);
    let _ = std::fs::remove_file(&capture_path);
    if status.success() {
        Ok(())
    } else if detail.is_empty() {
        Err(format!("CUPS rejected the print job ({status})."))
    } else {
        Err(format!("CUPS rejected the print job: {detail}"))
    }
}

/// Read the last 2048 characters a print client wrote to stderr, trimmed.
/// Banners and progress noise come first in verbose lp output, while the
/// failure reason is at the end.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn cups_missing_client_message() -> String {
    #[cfg(target_os = "linux")]
    {
        "CUPS printing is unavailable. Install cups-client and configure a printer.".into()
    }
    #[cfg(target_os = "macos")]
    {
        "CUPS printing is unavailable. Configure a printer in System Settings.".into()
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn read_capture_tail(capture: &Path) -> String {
    let detail = std::fs::read(capture)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let skipped = detail.chars().count().saturating_sub(2048);
    let tail: String = detail.chars().skip(skipped).collect();
    tail.trim().to_owned()
}

impl AutomationSession {
    /// Print the current document state. The engine writes a print copy (so
    /// unsaved automation edits are included), then the platform handoff
    /// submits it. Success means submission, not physical printing.
    pub fn print(&self) -> Result<PrintResult, AutoError> {
        // Reject unsupported platforms before any copy work: the engine write
        // is wasted effort when no handoff exists, and the copy would be
        // retained with no purpose.
        if !cfg!(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos"
        )) {
            return Err(AutoError::platform_unavailable(
                "Printing is only supported on Windows, Linux, and macOS.",
            ));
        }
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let document = self.inner.document;
        let revision = state.revision;
        let stem = state
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        drop(state);
        let operation = self.next_operation();
        let target = create_print_target(&stem, operation)?;
        let target_path = target.path().to_path_buf();
        if !self
            .inner
            .engine()
            .print_copy(document, revision, operation, target_path.clone())
        {
            cleanup_print_target(target);
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let copy_path = match self.wait_file_done(operation) {
            Ok(done) => done.path,
            Err(error) => {
                if self.inner.outcome_unknown.load(Ordering::Acquire) {
                    // First pass now, because a process that reports and
                    // exits takes the reaper with it: a recursive delete
                    // unlinks everything already staged — open handles then
                    // write to unlinked inodes, which vanish when the writer
                    // closes — and nothing new can be created inside a
                    // directory that no longer exists. Only a creation that
                    // lands in the middle of the scan can survive it.
                    if let Some(directory) = &target.private_directory {
                        let _ = std::fs::remove_dir_all(directory);
                    }
                    // The reaper finishes what the scan can miss. It waits
                    // for the operation's terminal event: publication has
                    // definitely finished (or failed) once it arrives, and a
                    // channel disconnect means the engine is gone and no
                    // writer can exist either. The session is poisoned, so no
                    // foreground consumer competes for these events.
                    let events = self.inner.events.clone();
                    std::thread::spawn(move || {
                        loop {
                            match events.recv() {
                                Ok(pdf_engine::Event::FileDone {
                                    document: id,
                                    operation: op,
                                    ..
                                }) if id == document && op == operation => break,
                                Ok(pdf_engine::Event::FileError {
                                    document: id,
                                    operation: op,
                                    ..
                                }) if id == document && op == operation => break,
                                Ok(_) => {}
                                Err(_) => break,
                            }
                        }
                        cleanup_print_target(target);
                    });
                } else {
                    cleanup_print_target(target);
                }
                return Err(error);
            }
        };
        // A cancel that lands after publication but before the handoff must
        // still win: submitting anyway would start OS print work the caller
        // explicitly asked to stop.
        if self.is_cancelled() {
            cleanup_print_target(target);
            return Err(AutoError::cancelled());
        }
        let submission = invoke_system_print(&copy_path);
        let has_private_directory = target.private_directory.is_some();
        cleanup_print_target(target);
        let submission = submission?;
        let platform = submission.platform.clone();
        Ok(PrintResult {
            submitted: submission.submitted,
            platform: platform.clone(),
            // Windows retains the copy for the spooler; Linux and macOS removed
            // it with the private directory after lp accepted or rejected the job.
            copy_path: if has_private_directory {
                None
            } else {
                Some(copy_path)
            },
            diagnostics: vec![Diagnostic::info(
                "print_submitted_async",
                format!(
                    "Print job handed off on {platform}; submission does not mean physical printing completed."
                ),
            )],
        })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn test_dir() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "pdfree-automation-print-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        directory
    }

    // The clients below are immutable system binaries. Writing a stand-in `lp`
    // and running it races every other test's fork: a child that inherits the
    // still-open script makes execve fail with "Text file busy".

    #[test]
    fn cups_submission_protects_the_copy_and_reports_acceptance() {
        let directory = test_dir();
        let path = directory.join("print.pdf");
        std::fs::write(&path, b"print data").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        // `stat` succeeds only when it is handed exactly the existing copy.
        submit_to_cups(std::ffi::OsStr::new("stat"), &path).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_only_the_copy_remains(&directory);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn cups_rejection_without_stderr_reports_the_exit_status() {
        let directory = test_dir();
        let path = directory.join("print.pdf");
        std::fs::write(&path, b"print data").unwrap();

        let error = submit_to_cups(std::ffi::OsStr::new("false"), &path).unwrap_err();
        assert_eq!(error, "CUPS rejected the print job (exit status: 1).");
        assert_only_the_copy_remains(&directory);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn cups_rejection_reports_stderr_detail() {
        let directory = test_dir();
        let path = directory.join("print.pdf");
        std::fs::write(&path, b"print data").unwrap();

        // `mkdir` on an existing file always fails with a diagnostic naming it.
        let error = submit_to_cups(std::ffi::OsStr::new("mkdir"), &path).unwrap_err();
        assert!(
            error.starts_with("CUPS rejected the print job: mkdir: "),
            "unexpected error: {error}"
        );
        assert!(error.contains("print.pdf"), "unexpected error: {error}");
        assert_only_the_copy_remains(&directory);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn captured_stderr_keeps_the_tail_and_survives_invalid_utf8() {
        let directory = test_dir();
        let capture = directory.join("stderr");

        std::fs::write(&capture, b"lp: \xff unknown destination\n").unwrap();
        assert_eq!(
            read_capture_tail(&capture),
            "lp: \u{fffd} unknown destination"
        );

        let verbose = format!("banner{}the reason\n", "é".repeat(4096));
        std::fs::write(&capture, verbose).unwrap();
        let tail = read_capture_tail(&capture);
        assert!(tail.ends_with("the reason"), "lost the reason: {tail}");
        assert!(!tail.contains("banner"));
        assert!(tail.chars().count() <= 2048);

        assert_eq!(read_capture_tail(&directory.join("missing")), "");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn cups_submission_reports_a_missing_client() {
        let directory = test_dir();
        let path = directory.join("print.pdf");
        std::fs::write(&path, b"print data").unwrap();

        let error = submit_to_cups(directory.join("missing-lp").as_os_str(), &path).unwrap_err();
        assert!(
            error.contains("CUPS printing is unavailable"),
            "unexpected error: {error}"
        );
        assert_only_the_copy_remains(&directory);
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// The stderr capture file must never outlive the submission.
    fn assert_only_the_copy_remains(directory: &Path) {
        let names: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["print.pdf"]);
    }
}
