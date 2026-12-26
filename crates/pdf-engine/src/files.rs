//! Coordinator-only file transactions. Native baseline is never edited for Save As.
use mupdf::{
    Document, Point, Quad, Rect,
    color::AnnotationColor,
    pdf::{Encryption, PdfAnnotationType, PdfDocument, PdfWriteOptions, Permission},
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use viewer_core::{Annotation, validate_pdf_name};

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub(crate) fn open(path: &Path, password: Option<&str>) -> Result<PdfDocument, String> {
    let path = path.to_str().ok_or("Path is not valid Unicode")?;
    let mut doc = Document::open(path)
        .and_then(PdfDocument::try_from)
        .map_err(|e| e.to_string())?;
    if doc.needs_password().map_err(|e| e.to_string())?
        && !doc
            .authenticate(password.unwrap_or(""))
            .map_err(|e| e.to_string())?
    {
        return Err("PDF could not be authenticated after the file operation".into());
    }
    Ok(doc)
}
pub(crate) fn options() -> PdfWriteOptions {
    let mut options = PdfWriteOptions::default();
    options.set_encryption(Encryption::Keep);
    options
}
pub(crate) fn apply(doc: &PdfDocument, annotations: &[Annotation]) -> Result<(), String> {
    if annotations.len() > crate::constants::MAX_CREATE_FIELDS {
        return Err("Too many annotations (maximum 2,000)".into());
    }
    if !annotations.is_empty() && !crate::forms::permissions(doc).contains(Permission::ANNOTATE) {
        return Err("This PDF does not permit annotations".into());
    }
    let count = doc.page_count().map_err(|e| e.to_string())? as usize;
    for annotation in annotations {
        annotation.validate()?;
        if annotation.page() >= count {
            return Err("Annotation page is outside the document".into());
        }
        let mut page = doc
            .load_pdf_page(annotation.page() as i32)
            .map_err(|e| e.to_string())?;
        let bounds = page.bounds().map_err(|e| e.to_string())?;
        let valid = |x: f32, y: f32| {
            x.is_finite()
                && y.is_finite()
                && x >= 0.
                && y >= 0.
                && x <= bounds.width()
                && y <= bounds.height()
        };
        match annotation {
            Annotation::Highlight { rects, .. }
                if rects
                    .iter()
                    .any(|r| !valid(r.left, r.top) || !valid(r.right, r.bottom)) =>
            {
                return Err("Invalid highlight bounds".into());
            }
            Annotation::Note { x, y, .. } if !valid(*x, *y) => {
                return Err("Invalid note position".into());
            }
            _ => {}
        }
        let result = (|| -> Result<(), mupdf::Error> {
            match annotation {
                Annotation::Highlight {
                    rects,
                    rgb,
                    opacity,
                    ..
                } => {
                    // Validation precedes native creation to keep failures side-effect free.
                    let quads: Vec<_> = rects
                        .iter()
                        .map(|r| Quad {
                            ul: Point {
                                x: r.left + bounds.x0,
                                y: r.top + bounds.y0,
                            },
                            ur: Point {
                                x: r.right + bounds.x0,
                                y: r.top + bounds.y0,
                            },
                            ll: Point {
                                x: r.left + bounds.x0,
                                y: r.bottom + bounds.y0,
                            },
                            lr: Point {
                                x: r.right + bounds.x0,
                                y: r.bottom + bounds.y0,
                            },
                        })
                        .collect();
                    let mut a = page.create_annotation(PdfAnnotationType::Highlight)?;
                    a.set_quad_points(quads)?;
                    a.set_color(AnnotationColor::Rgb {
                        red: rgb[0],
                        green: rgb[1],
                        blue: rgb[2],
                    })?;
                    a.set_opacity(*opacity)?;
                    a.update()?;
                }
                Annotation::Note { x, y, text, .. } => {
                    let mut a = page.create_annotation(PdfAnnotationType::Text)?;
                    a.set_rect(Rect {
                        x0: x + bounds.x0,
                        y0: y + bounds.y0,
                        x1: (x + 20.).min(bounds.width()) + bounds.x0,
                        y1: (y + 20.).min(bounds.height()) + bounds.y0,
                    })?;
                    a.set_contents(text)?;
                    a.set_icon_name("Note")?;
                    a.set_color(AnnotationColor::Rgb {
                        red: 1.,
                        green: 0.85,
                        blue: 0.,
                    })?;
                    a.update()?;
                }
            }
            page.update()?;
            Ok(())
        })();
        result.map_err(|e| e.to_string())?;
    }
    Ok(())
}
static TEMP_ID: AtomicU64 = AtomicU64::new(0);
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) struct PreparedRename {
    pub baseline: PdfDocument,
    pub target: PathBuf,
    staged: Temporary,
}
pub(crate) struct CommitFailure {
    pub path: PathBuf,
    pub message: String,
}

pub(crate) fn prepare_rename(
    doc: &PdfDocument,
    source: &Path,
    password: Option<&str>,
    name: &str,
    annotations: &[Annotation],
    current: impl Fn() -> bool,
    cancel: &AtomicBool,
) -> Result<PreparedRename, String> {
    crate::forms::ensure_writable(doc)?;
    if !fs::symlink_metadata(source)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_file()
    {
        return Err(
            "Rename and save requires a regular PDF file; open the linked file directly.".into(),
        );
    }
    let target = renamed_path(source, name)?;
    if target != source && target.exists() {
        // Windows case-only names refer to the same directory entry and are allowed.
        let same_spelling = source
            .file_name()
            .and_then(|n| n.to_str())
            .zip(target.file_name().and_then(|n| n.to_str()))
            .is_some_and(|(a, b)| a.to_lowercase() == b.to_lowercase());
        if !cfg!(windows) || !same_spelling {
            return Err("That filename already exists. Choose a new name.".into());
        }
    }
    let mut bytes = Vec::new();
    doc.write_to_with_options(&mut bytes, options())
        .map_err(|e| e.to_string())?;
    let mut baseline = PdfDocument::from_bytes(&bytes).map_err(|e| e.to_string())?;
    if baseline.needs_password().map_err(|e| e.to_string())?
        && !baseline
            .authenticate(password.unwrap_or(""))
            .map_err(|e| e.to_string())?
    {
        return Err("Could not authenticate session baseline".into());
    }
    let parent = source.parent().ok_or("PDF folder is unavailable")?;
    let staged_path = parent.join(format!(
        ".pdfree-rename-{}-{}.pdf",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let staged = Temporary(save(
        &baseline,
        source,
        password,
        &staged_path,
        annotations,
        current,
        cancel,
    )?);
    Ok(PreparedRename {
        baseline,
        target,
        staged,
    })
}

impl PreparedRename {
    pub(crate) fn commit(self, source: &Path) -> (PdfDocument, Result<PathBuf, CommitFailure>) {
        let Self {
            baseline,
            target,
            staged,
        } = self;
        let moved = target != source;
        if moved && let Err(e) = move_no_replace(source, &target) {
            return (
                baseline,
                Err(CommitFailure {
                    path: source.into(),
                    message: format!(
                        "Could not rename PDF: {e}. Original and draft annotations are unchanged."
                    ),
                }),
            );
        }
        let (backup, backup_file) = loop {
            let path = target.with_file_name(format!(
                ".pdfree-backup-{}-{}.pdf",
                std::process::id(),
                TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            match create_private_file(&path) {
                Ok(file) => break (path, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return (
                        baseline,
                        rollback_rename(
                            source,
                            target,
                            moved,
                            format!("Could not reserve a recovery file: {e}"),
                        ),
                    );
                }
            }
        };
        match replace_file(&target, &staged.0, &backup, backup_file) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
                sync_parent(&target);
                (baseline, Ok(target))
            }
            Err(e) => {
                // A zero-length file is our unused reservation, not the original PDF.
                if fs::metadata(&backup).is_ok_and(|m| m.len() == 0) {
                    let _ = fs::remove_file(&backup);
                }
                // A concurrent writer may have replaced `target`, and an in-place
                // rewrite preserves its inode, so path/inode checks cannot prove
                // it still holds the original. Do not move it back over `source`;
                // keep the recovery copy and report where it is.
                #[cfg(not(windows))]
                if backup.exists() && target.exists() {
                    return (
                        baseline,
                        Err(CommitFailure {
                            path: target.clone(),
                            message: format!(
                                "Saving failed ({e}). Original recovery copy is at {}. Draft annotations remain available; use Open to recover.",
                                backup.display()
                            ),
                        }),
                    );
                }
                // ReplaceFile can leave the original at its backup name on rare failures.
                // Never delete or overwrite that recovery copy when recovery is uncertain.
                if backup.exists() {
                    if !target.exists() && move_no_replace(&backup, &target).is_ok() {
                        return (
                            baseline,
                            rollback_rename(
                                source,
                                target,
                                moved,
                                format!("Saving annotations failed: {e}"),
                            ),
                        );
                    }
                    return (
                        baseline,
                        Err(CommitFailure {
                            path: if target.exists() {
                                target.clone()
                            } else {
                                backup.clone()
                            },
                            message: format!(
                                "Saving failed ({e}). Original recovery copy is at {}. Draft annotations remain available; use Open to recover.",
                                backup.display()
                            ),
                        }),
                    );
                }
                (
                    baseline,
                    rollback_rename(
                        source,
                        target,
                        moved,
                        format!("Saving annotations failed: {e}"),
                    ),
                )
            }
        }
    }
}
fn rollback_rename(
    source: &Path,
    target: PathBuf,
    moved: bool,
    message: String,
) -> Result<PathBuf, CommitFailure> {
    if moved && let Err(e) = move_no_replace(&target, source) {
        return Err(CommitFailure {
            path: target.clone(),
            message: format!(
                "{message}. Rename rollback failed ({e}); file is at {}. Draft annotations remain available.",
                target.display()
            ),
        });
    }
    Err(CommitFailure {
        path: source.into(),
        message: format!("{message}. Original and draft annotations are unchanged."),
    })
}
#[cfg(windows)]
fn replace_file(
    target: &Path,
    replacement: &Path,
    backup: &Path,
    backup_file: File,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let target = wide(target);
    let replacement = wide(replacement);
    let backup = wide(backup);
    // ReplaceFileW needs to replace the reserved path, so close its handle first.
    drop(backup_file);
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::ReplaceFileW(
            target.as_ptr(),
            replacement.as_ptr(),
            backup.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    } == 0
    {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
fn replace_file(
    target: &Path,
    replacement: &Path,
    backup: &Path,
    backup_file: File,
) -> std::io::Result<()> {
    let original = fs::metadata(target)?;
    let backup_file = copy_recovery_file(target, backup, backup_file, &original)?;
    let replacement_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(replacement)?;
    replacement_file.sync_all()?;
    // Match the original owner/group and access controls before installing the
    // replacement, so the saved PDF cannot grant a different group or lose ACL
    // restrictions.
    #[cfg(target_os = "linux")]
    {
        match_original_ownership(&replacement_file, &original)?;
        apply_original_access(target, &replacement_file, &original)?;
    }
    #[cfg(not(target_os = "linux"))]
    replacement_file.set_permissions(original.permissions())?;
    replacement_file.sync_all()?;
    fs::rename(replacement, target)?;
    sync_parent(target);
    drop(backup_file);
    Ok(())
}

/// Match a new file's owner and group to the original before copying its mode.
/// A fresh inode would otherwise take the process's effective group, so copying
/// a group-readable mode could expose the new file to a group that could not
/// read the original. Fails rather than widening access when the original group
/// cannot be reproduced.
#[cfg(target_os = "linux")]
fn match_original_ownership(file: &File, original: &std::fs::Metadata) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::AsRawFd;

    let fd = file.as_raw_fd();
    let uid = original.uid();
    let gid = original.gid();
    if unsafe { libc::fchown(fd, uid, gid) } == 0 {
        return Ok(());
    }
    // Changing the owner may be unprivileged; matching the group alone is
    // enough to keep group permissions scoped to the original's group.
    if unsafe { libc::fchown(fd, libc::uid_t::MAX, gid) } == 0 {
        return Ok(());
    }
    // If the group cannot be reproduced, changing it moves users between the
    // group and other classes. Fail closed unless both classes grant the same
    // access, so no member of either group gains permissions.
    let mode = original.mode();
    let group_equivalent = (mode & 0o070) == ((mode & 0o007) << 3);
    if !group_equivalent {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "cannot preserve the original file group for the recovery copy",
        ));
    }
    Ok(())
}

/// Apply the original's access controls to a destination that is still private.
/// An extended ACL is installed first, while the file is unreadable by group and
/// other, and it sets the final mode itself. A mode-only source has any ACL
/// inherited from the destination's directory removed before its mode is
/// applied, so inherited entries cannot widen access. Returns an error when an
/// ACL exists but cannot be reproduced.
#[cfg(target_os = "linux")]
fn apply_original_access(
    from: &Path,
    to: &File,
    original: &std::fs::Metadata,
) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;

    const ACL_NAME: &[u8] = b"system.posix_acl_access\0";
    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let fd = to.as_raw_fd();
    let size = unsafe {
        libc::getxattr(
            from.as_ptr(),
            ACL_NAME.as_ptr().cast(),
            std::ptr::null_mut(),
            0,
        )
    };
    if size > 0 {
        let mut buffer = vec![0_u8; size as usize];
        let read = unsafe {
            libc::getxattr(
                from.as_ptr(),
                ACL_NAME.as_ptr().cast(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
            )
        };
        if read < 0 {
            return Err(std::io::Error::last_os_error());
        }
        buffer.truncate(read as usize);
        let written = unsafe {
            libc::fsetxattr(
                fd,
                ACL_NAME.as_ptr().cast(),
                buffer.as_ptr().cast(),
                buffer.len(),
                0,
            )
        };
        if written < 0 {
            return Err(std::io::Error::last_os_error());
        }
        return Ok(());
    }
    if size < 0 {
        let error = std::io::Error::last_os_error();
        if !matches!(
            error.raw_os_error(),
            Some(libc::ENODATA) | Some(libc::ENOTSUP)
        ) {
            return Err(error);
        }
    }
    // Mode-only source (or an empty ACL): drop any ACL inherited from the
    // destination's directory before applying the plain mode.
    if unsafe { libc::fremovexattr(fd, ACL_NAME.as_ptr().cast()) } < 0 {
        let error = std::io::Error::last_os_error();
        if !matches!(
            error.raw_os_error(),
            Some(libc::ENODATA) | Some(libc::ENOTSUP)
        ) {
            return Err(error);
        }
    }
    to.set_permissions(original.permissions())
}

#[cfg(not(windows))]
fn copy_recovery_file(
    target: &Path,
    backup: &Path,
    mut recovery: File,
    original: &std::fs::Metadata,
) -> std::io::Result<File> {
    use std::io;
    use std::io::{Seek, SeekFrom};

    let result = (|| {
        let mut source = fs::File::open(target)?;
        recovery.set_len(0)?;
        recovery.seek(SeekFrom::Start(0))?;
        io::copy(&mut source, &mut recovery)?;
        #[cfg(target_os = "linux")]
        {
            match_original_ownership(&recovery, original)?;
            apply_original_access(target, &recovery, original)?;
        }
        #[cfg(not(target_os = "linux"))]
        recovery.set_permissions(original.permissions())?;
        recovery.sync_all()
    })();
    if let Err(error) = result {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(reserved), Ok(path_entry)) =
                (recovery.metadata(), fs::symlink_metadata(backup))
                && reserved.dev() == path_entry.dev()
                && reserved.ino() == path_entry.ino()
            {
                let _ = fs::remove_file(backup);
            }
        }
        return Err(error);
    }
    Ok(recovery)
}

pub(crate) fn save(
    doc: &PdfDocument,
    source: &Path,
    password: Option<&str>,
    target: &Path,
    annotations: &[Annotation],
    current: impl Fn() -> bool,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    crate::forms::ensure_writable(doc)?;
    if annotations.len() > crate::constants::MAX_CREATE_FIELDS {
        return Err("Too many annotations (maximum 2,000)".into());
    }
    for annotation in annotations {
        annotation.validate()?;
    }
    if !annotations.is_empty() && !crate::forms::permissions(doc).contains(Permission::ANNOTATE) {
        return Err("This PDF does not permit annotations".into());
    }
    let mut baseline = Vec::new();
    doc.write_to_with_options(&mut baseline, options())
        .map_err(|e| e.to_string())?;
    let mut copy = PdfDocument::from_bytes(&baseline).map_err(|e| e.to_string())?;
    if copy.needs_password().map_err(|e| e.to_string())?
        && !copy
            .authenticate(password.unwrap_or(""))
            .map_err(|e| e.to_string())?
    {
        return Err("Could not authenticate PDF copy".into());
    }
    apply(&copy, annotations)?;
    publish(doc, &mut copy, source, password, target, current, cancel)
}

/// Publish an already-built copy to `target`. Printing and exporting reuse
/// this without the source writability and annotation gates so read-only
/// documents can still be printed or exported.
pub(crate) fn publish(
    doc: &PdfDocument,
    copy: &mut PdfDocument,
    source: &Path,
    password: Option<&str>,
    target: &Path,
    current: impl Fn() -> bool,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    publish_with_options(
        doc,
        copy,
        source,
        password,
        target,
        PublishGuards {
            current: &current,
            cancel,
        },
        options(),
    )
}

/// Publish an unencrypted print-only copy after the caller has checked print
/// permission. Encrypted source PDFs can otherwise be rejected by CUPS filters.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn publish_unencrypted(
    doc: &PdfDocument,
    copy: &mut PdfDocument,
    source: &Path,
    target: &Path,
    current: impl Fn() -> bool,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let mut write_options = PdfWriteOptions::default();
    write_options.set_encryption(Encryption::None);
    publish_with_options(
        doc,
        copy,
        source,
        None,
        target,
        PublishGuards {
            current: &current,
            cancel,
        },
        write_options,
    )
}

/// Validity guards consulted while output is staged and again at the
/// publication gate. The current predicate confirms the in-memory document is
/// still the one being written; cancel is the one-shot flag checked
/// immediately before the atomic publish.
struct PublishGuards<'a> {
    current: &'a dyn Fn() -> bool,
    cancel: &'a AtomicBool,
}

fn publish_with_options(
    doc: &PdfDocument,
    copy: &mut PdfDocument,
    source: &Path,
    password: Option<&str>,
    target: &Path,
    guards: PublishGuards<'_>,
    write_options: PdfWriteOptions,
) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Choose a PDF filename")?;
    if validate_pdf_name(name)? != name {
        return Err("Save As filename must end in .pdf".into());
    }
    let parent = fs::canonicalize(target.parent().ok_or("Choose an output folder")?)
        .map_err(|e| e.to_string())?;
    let target = parent.join(name);
    if target.exists() || fs::symlink_metadata(&target).is_ok() {
        return Err("That filename already exists. Choose a new name.".into());
    }
    if fs::canonicalize(source).map_err(|e| e.to_string())? == target {
        return Err("Save As must use a different filename".into());
    }
    let (temporary, mut file) = loop {
        let path = parent.join(format!(
            ".pdfree-{}-{}.tmp",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        match create_private_file(&path) {
            Ok(file) => break (Temporary(path), file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    copy.write_to_with_options(&mut file, write_options)
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    let verified = open(&temporary.0, password)?;
    crate::forms::verify(doc, &verified)?;
    if verified.page_count().map_err(|e| e.to_string())?
        != doc.page_count().map_err(|e| e.to_string())?
    {
        return Err("Saved copy failed page-count verification".into());
    }
    for page in 0..verified.page_count().map_err(|e| e.to_string())? {
        if !(guards.current)() {
            return Err("Document changed before Save As completed".into());
        }
        verified.load_pdf_page(page).map_err(|e| e.to_string())?;
    }
    drop(verified);
    if !(guards.current)() {
        return Err("Document changed before Save As completed".into());
    }
    // The publication gate: cancellation observed before the atomic move wins
    // and nothing is published. Once the move begins the operation is
    // committed and its outcome must be reported, never retracted.
    if guards.cancel.load(Ordering::Acquire) {
        return Err("File operation cancelled; no output was published.".into());
    }
    move_no_replace(&temporary.0, &target).map_err(|e| {
        // Another program took the name after the check above.
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "That filename already exists. Choose a new name.".into()
        } else {
            format!("Could not publish saved copy: {e}")
        }
    })?;
    sync_parent(&target);
    Ok(target)
}

pub(crate) fn renamed_path(source: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(source.with_file_name(validate_pdf_name(name)?))
}
#[cfg(windows)]
pub(crate) fn move_no_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let source: Vec<_> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let target: Vec<_> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // No REPLACE_EXISTING flag: the kernel atomically rejects destination races.
    // Antivirus or search indexer can briefly hold a freshly created file, so
    // retry the atomic move while a transient sharing lock is expected to clear.
    let mut attempts = 0;
    loop {
        if unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                source.as_ptr(),
                target.as_ptr(),
                0,
            )
        } != 0
        {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(32) || attempts == 9 {
            return Err(error);
        }
        attempts += 1;
        std::thread::sleep(std::time::Duration::from_millis(10 * attempts as u64));
    }
}
#[cfg(target_os = "linux")]
pub(crate) fn move_no_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    const AT_FDCWD: i32 = -100;
    const RENAME_NOREPLACE: u32 = 1;

    #[link(name = "c")]
    unsafe extern "C" {
        fn renameat2(
            olddirfd: i32,
            oldpath: *const std::ffi::c_char,
            newdirfd: i32,
            newpath: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }

    let source_c = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Path contains NUL"))?;
    let target_c = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Path contains NUL"))?;
    let result = unsafe {
        renameat2(
            AT_FDCWD,
            source_c.as_ptr(),
            AT_FDCWD,
            target_c.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if matches!(
            error.raw_os_error(),
            Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::EOPNOTSUPP)
        ) {
            // Some filesystems (including WSL DrvFs) reject RENAME_NOREPLACE.
            // Linking creates the destination exclusively; unlinking the source
            // afterward preserves the no-overwrite guarantee on those filesystems.
            move_no_replace_with_links(source, target)?;
        } else {
            return Err(error);
        }
    }
    sync_parent(target);
    Ok(())
}

#[cfg(unix)]
fn move_no_replace_with_links(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::hard_link(source, target)?;
    if let Err(unlink_error) = fs::remove_file(source) {
        if let Err(cleanup_error) = fs::remove_file(target) {
            return Err(std::io::Error::other(format!(
                "could not remove the original after linking ({unlink_error}); the destination link remains at {} ({cleanup_error})",
                target.display()
            )));
        }
        return Err(unlink_error);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn move_no_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    const RENAME_EXCL: u32 = 0x0000_0004;

    unsafe extern "C" {
        fn renamex_np(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }

    let source_c = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Path contains NUL"))?;
    let target_c = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Path contains NUL"))?;
    let result = unsafe { renamex_np(source_c.as_ptr(), target_c.as_ptr(), RENAME_EXCL) };
    if result != 0 {
        let error = std::io::Error::last_os_error();
        if matches!(
            error.raw_os_error(),
            Some(libc::EINVAL) | Some(libc::ENOTSUP) | Some(libc::EOPNOTSUPP)
        ) {
            // Some volumes reject RENAME_EXCL. Linking creates the destination
            // exclusively; unlinking the source afterward preserves no-overwrite.
            move_no_replace_with_links(source, target)?;
        } else {
            return Err(error);
        }
    }
    sync_parent(target);
    Ok(())
}

#[cfg(all(not(windows), not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn move_no_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    // The same partial-failure discipline as the Linux fallback: when the
    // unlink fails the destination is cleaned up, or the error says exactly
    // what remains — a bare unlink error would report a clean failure while
    // the output file exists. The outcome-unknown classification in
    // pdfree-automation keys on that message; keep them in step.
    move_no_replace_with_links(source, target)?;
    sync_parent(target);
    Ok(())
}

#[cfg(unix)]
fn sync_parent(path: &Path) {
    let Some(parent) = path.parent() else {
        return;
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if let Ok(directory) = fs::File::open(parent) {
        let _ = directory.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) {}

pub(crate) fn notes(doc: &PdfDocument, page: usize) -> Result<(Vec<Annotation>, bool), String> {
    let native = doc.load_pdf_page(page as i32).map_err(|e| e.to_string())?;
    let bounds = native.bounds().map_err(|e| e.to_string())?;
    let mut notes = Vec::new();
    let mut bytes = 0;
    let mut truncated = false;
    for (index, a) in native.annotations().enumerate() {
        if index >= 10_000 {
            truncated = true;
            break;
        }
        if a.r#type().map_err(|e| e.to_string())? != PdfAnnotationType::Text {
            continue;
        }
        if notes.len() >= 256 || bytes >= 256 * 1024 {
            truncated = true;
            break;
        }
        let r = a.rect().map_err(|e| e.to_string())?;
        let text = a.contents().map_err(|e| e.to_string())?.unwrap_or("");
        let mut end = text.len().min(16_384).min(256 * 1024 - bytes);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        truncated |= end < text.len();
        bytes += end;
        notes.push(Annotation::Note {
            page,
            x: r.x0 - bounds.x0,
            y: r.y0 - bounds.y0,
            text: text[..end].into(),
        });
    }
    Ok((notes, truncated))
}

#[cfg(test)]
mod transaction_tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "pdfree-file-transactions-{}-{}",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn staging_files_are_private_at_creation() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir();
        let path = dir.join("private.pdf");
        let file = create_private_file(&path).unwrap();

        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
        drop(file);
        fs::remove_dir_all(dir).unwrap();
    }

    /// The positive half of the publication-gate pair (the negative half is
    /// editing::tests::cancelled_publication_gate_leaves_no_output). Both
    /// orders are driven deterministically because the cancellation flag is
    /// injected into `save`/`publish` as a parameter — no thread racing.
    #[test]
    fn uncancelled_control_publishes_normally() {
        let dir = temp_dir();
        let source = dir.join("source.pdf");
        fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/blank.pdf"),
            &source,
        )
        .unwrap();
        let doc = open(&source, None).unwrap();
        let target = dir.join("published.pdf");
        let cancel = AtomicBool::new(false);

        let published = save(&doc, &source, None, &target, &[], || true, &cancel).unwrap();

        assert!(
            published.ends_with(target.file_name().unwrap()),
            "the committed path is the requested target"
        );
        let verified = open(&target, None).unwrap();
        assert_eq!(
            verified.page_count().unwrap(),
            doc.page_count().unwrap(),
            "the committed output is a complete copy"
        );
        // The open document handles must close before the directory can go
        // (Windows locks read-open files).
        drop(verified);
        drop(doc);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replacement_keeps_a_recovery_copy_of_the_original() {
        let dir = temp_dir();
        let target = dir.join("document.pdf");
        let replacement = dir.join("replacement.pdf");
        let backup = dir.join("backup.pdf");
        fs::write(&target, b"original PDF").unwrap();
        fs::write(&replacement, b"updated PDF").unwrap();
        let backup_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
            .unwrap();

        replace_file(&target, &replacement, &backup, backup_file).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"updated PDF");
        assert_eq!(fs::read(&backup).unwrap(), b"original PDF");
        assert!(!replacement.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn replacement_failure_keeps_original_and_usable_recovery_copy() {
        let dir = temp_dir();
        let target = dir.join("document.pdf");
        let replacement = dir.join("missing-replacement.pdf");
        let backup = dir.join("backup.pdf");
        fs::write(&target, b"original PDF").unwrap();
        let backup_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
            .unwrap();

        assert!(replace_file(&target, &replacement, &backup, backup_file).is_err());

        assert_eq!(fs::read(&target).unwrap(), b"original PDF");
        assert_eq!(fs::read(&backup).unwrap(), b"original PDF");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replacement_preserves_the_original_permissions() {
        use std::{fs::Permissions, os::unix::fs::PermissionsExt};

        let dir = temp_dir();
        let target = dir.join("document.pdf");
        let replacement = dir.join("replacement.pdf");
        let backup = dir.join("backup.pdf");
        fs::write(&target, b"original PDF").unwrap();
        fs::set_permissions(&target, Permissions::from_mode(0o640)).unwrap();
        fs::write(&replacement, b"updated PDF").unwrap();
        let backup_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
            .unwrap();

        replace_file(&target, &replacement, &backup, backup_file).unwrap();

        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
            0o640
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn no_replace_move_keeps_both_files_when_destination_exists() {
        let dir = temp_dir();
        let source = dir.join("source.pdf");
        let target = dir.join("target.pdf");
        fs::write(&source, b"source").unwrap();
        fs::write(&target, b"existing target").unwrap();

        let error = move_no_replace(&source, &target).unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&source).unwrap(), b"source");
        assert_eq!(fs::read(&target).unwrap(), b"existing target");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn hard_link_move_fallback_preserves_no_overwrite_and_source_data() {
        let dir = temp_dir();
        let source = dir.join("source.pdf");
        let target = dir.join("target.pdf");
        let occupied = dir.join("occupied.pdf");
        fs::write(&source, b"original").unwrap();
        fs::write(&occupied, b"keep").unwrap();

        assert!(move_no_replace_with_links(&source, &occupied).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"original");
        assert_eq!(fs::read(&occupied).unwrap(), b"keep");

        move_no_replace_with_links(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(target).unwrap(), b"original");
        fs::remove_dir_all(dir).unwrap();
    }
}
