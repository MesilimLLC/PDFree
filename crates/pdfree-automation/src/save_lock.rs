//! Keeps in-place saves of one document from overlapping between processes.
//!
//! A save first checks that the file is still the one the session read. Without
//! a lock two processes could both pass that check, and the second write would
//! silently erase the first.

use crate::AutoError;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_millis(20);

/// Held while a document is checked and replaced. The operating system releases
/// it when the process ends, so a crash cannot leave a document locked.
pub(crate) struct SaveLock {
    _file: Option<File>,
}

impl SaveLock {
    /// Wait for other PDFree processes to finish saving `document`. A lock
    /// that cannot be taken at all — unreadable, unwritable — fails the save
    /// rather than letting it proceed without serialization, because two
    /// writers passing the file check together is exactly what the lock
    /// exists to prevent.
    pub fn acquire(
        document: &Path,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<Self, AutoError> {
        loop {
            match try_lock(document) {
                Ok(file) => return Ok(Self { _file: Some(file) }),
                Err(LockOutcome::Busy) => {}
                Err(LockOutcome::Failed(error)) => {
                    return Err(AutoError::engine(format!(
                        "The document's save lock could not be taken ({error}), so nothing was saved. Saving without it could erase another writer's work."
                    )));
                }
            }
            if cancelled.load(Ordering::Acquire) {
                return Err(AutoError::cancelled());
            }
            if Instant::now() >= deadline {
                return Err(AutoError::busy(
                    "Another PDFree process is saving this document, so nothing was saved.",
                ));
            }
            std::thread::sleep(RETRY);
        }
    }
}

/// How one lock attempt ended. `Busy` is the only outcome worth retrying.
enum LockOutcome {
    Busy,
    Failed(std::io::Error),
}

/// The lock lives beside the document because that is the one place every
/// writer of it must agree on: a temporary-directory key depends on TMPDIR,
/// which differs between users, sandboxes and mount namespaces, and a lock
/// only some writers can even see serializes nothing. Saving replaces the
/// document, so locking the file itself would stay with the old copy, and
/// locking its folder would serialize saves of unrelated documents beside
/// it. The sidecar is never unlinked — removing it while another process
/// holds it open would let a third create a replacement and lock that
/// instead — so it stays, one empty file per document, next to it.
// Filesystems cap one name component at 255 bytes, and PDFree's own rename
// accepts names that long. The sidecar adds its own prefix, so a long
// document name must shrink rather than fail acquisition — a lock that
// cannot be created is fatal to the save now. The hashed form keeps the
// same per-document identity in the same shared location; the `-h-` marker
// keeps it disjoint from any literal document name.
const MAX_LOCK_NAME: usize = 200;

fn lock_path(document: &Path) -> std::path::PathBuf {
    let name = document
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let plain = format!(".pdfree-savelock-{name}");
    let sidecar = if plain.len() <= MAX_LOCK_NAME {
        plain
    } else {
        // FNV-1a, twice with different seeds: stable across versions, which
        // matters because the writers sharing this lock may run different
        // PDFree builds. A collision only means two documents share a lock —
        // needless serialization, never lost exclusion.
        let hash = |seed: u64| {
            name.bytes().fold(seed, |h, byte| {
                (h ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            })
        };
        format!(
            ".pdfree-savelock-h-{:016x}{:016x}",
            hash(0xcbf29ce484222325),
            hash(0x84222325cbf29ce4)
        )
    };
    document.with_file_name(sidecar)
}

#[cfg(not(windows))]
fn try_lock(document: &Path) -> Result<File, LockOutcome> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        // Shared documents can have writers in different accounts; liberal
        // creation permissions are what lets the next one take the lock at
        // all. The umask may still narrow them, and then acquisition fails
        // loudly rather than saving without serialization.
        .mode(0o666)
        .open(lock_path(document))
        .map_err(LockOutcome::Failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(LockOutcome::Busy),
        Err(std::fs::TryLockError::Error(error)) => Err(LockOutcome::Failed(error)),
    }
}

#[cfg(windows)]
fn try_lock(document: &Path) -> Result<File, LockOutcome> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    // Windows cannot lock a folder, so an unshared open is the lock, and the
    // delete-on-close flag removes the sidecar when the last holder lets go.
    match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(lock_path(document))
    {
        Ok(file) => Ok(file),
        // Access is denied for a moment while the previous holder's file goes.
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION | ERROR_ACCESS_DENIED)
            ) =>
        {
            Err(LockOutcome::Busy)
        }
        Err(error) => Err(LockOutcome::Failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_save_waits_until_the_first_is_done() {
        let document = std::env::temp_dir()
            .join(format!("pdfree-save-lock-{}", std::process::id()))
            .join("a.pdf");
        std::fs::create_dir_all(document.parent().unwrap()).unwrap();
        let go_on = AtomicBool::new(false);
        let first = SaveLock::acquire(&document, Instant::now(), &go_on).unwrap();
        // A deadline that has already passed gives exactly one attempt.
        let busy = SaveLock::acquire(&document, Instant::now(), &go_on)
            .err()
            .unwrap();
        assert_eq!(busy.code(), "busy");
        let cancelled = SaveLock::acquire(&document, Instant::now(), &AtomicBool::new(true))
            .err()
            .unwrap();
        assert_eq!(cancelled.code(), "cancelled");
        drop(first);
        assert!(try_lock(&document).is_ok());
        std::fs::remove_dir_all(document.parent().unwrap()).unwrap();
    }

    #[test]
    fn lock_names_stay_within_the_component_limit_for_long_document_names() {
        // A document near the 255-byte component limit must still be
        // saveable: the sidecar falls back to a bounded hashed name in the
        // same directory, and the fallback is stable because writers sharing
        // the lock can run different builds.
        let long = format!("{}.pdf", "x".repeat(250));
        let path = lock_path(std::path::Path::new("/tmp").join(&long).as_path());
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(name.len() <= 200, "{name} is {} bytes", name.len());
        assert!(name.starts_with(".pdfree-savelock-h-"));
        assert_eq!(
            path,
            lock_path(std::path::Path::new("/tmp").join(&long).as_path())
        );
        // Short names keep the readable form, and the two forms differ.
        let short = lock_path(std::path::Path::new("/tmp/a.pdf"));
        assert_eq!(
            short.file_name().unwrap().to_string_lossy(),
            ".pdfree-savelock-a.pdf"
        );
    }
}
