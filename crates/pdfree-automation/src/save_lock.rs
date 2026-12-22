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
fn lock_path(document: &Path) -> std::path::PathBuf {
    let name = document
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    document.with_file_name(format!(".pdfree-savelock-{name}"))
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
}
