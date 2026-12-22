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
    /// Wait for other PDFree processes to finish saving `document`. Where the
    /// system offers no lock, saving goes on with the file check alone.
    pub fn acquire(
        document: &Path,
        deadline: Instant,
        cancelled: &AtomicBool,
    ) -> Result<Self, AutoError> {
        loop {
            match try_lock(document) {
                Ok(Some(file)) => return Ok(Self { _file: Some(file) }),
                Ok(None) => {}
                Err(_) => return Ok(Self { _file: None }),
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

/// `Ok(None)` means another process holds the lock.
#[cfg(not(windows))]
fn try_lock(document: &Path) -> std::io::Result<Option<File>> {
    use std::hash::{DefaultHasher, Hash, Hasher};

    // Saving replaces the document, so a lock on the file itself would stay
    // with the old copy, and locking its folder would also serialize saves of
    // unrelated documents beside it. A zero-length file in the temporary
    // directory keyed by the document path contends per document instead.
    // It is never unlinked: removing it while another process holds it open
    // would let a third create a replacement and lock that instead, and the
    // empty artifacts are reclaimed with the temporary directory.
    let mut hasher = DefaultHasher::new();
    document.to_string_lossy().hash(&mut hasher);
    let lock = std::env::temp_dir().join(format!("pdfree-save-{:016x}.lock", hasher.finish()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// `Ok(None)` means another process holds the lock.
#[cfg(windows)]
fn try_lock(document: &Path) -> std::io::Result<Option<File>> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    // Windows cannot lock a folder. An unshared file that disappears when it is
    // closed does the same job; the hash keeps the document's name out of it.
    let mut hasher = DefaultHasher::new();
    document.to_string_lossy().to_lowercase().hash(&mut hasher);
    let lock = std::env::temp_dir().join(format!("pdfree-save-{:016x}.lock", hasher.finish()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(lock)
    {
        Ok(file) => Ok(Some(file)),
        // Access is denied for a moment while the previous holder's file goes.
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION | ERROR_ACCESS_DENIED)
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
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
        assert!(try_lock(&document).unwrap().is_some());
        std::fs::remove_dir_all(document.parent().unwrap()).unwrap();
    }
}
