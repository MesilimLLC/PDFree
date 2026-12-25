//! The user's detection cache folder, shared with the desktop app.
//!
//! Automation sessions never read or write this cache, so the same input
//! always gets a fresh scan. It is only cleared from here, because it holds
//! field names and labels from documents the user scanned in the app.

use crate::session::{deadline_after, dispose_engine_async};
use crate::{AutoError, ClearCacheResult};
use pdf_engine::{Engine, Event};
use std::path::PathBuf;
use std::time::Duration;

/// Clearing lists and deletes a small, size-capped folder.
const TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(any(test, not(target_os = "macos")))]
fn detection_cache_dir_from(
    local_app_data: Option<PathBuf>,
    xdg_cache_home: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    let app = if cfg!(windows) { "PDFree" } else { "pdfree" };
    local_app_data
        .filter(|path| path.is_absolute())
        .or_else(|| xdg_cache_home.filter(|path| path.is_absolute()))
        .or_else(|| {
            home.map(|path| path.join(".cache"))
                .filter(|path| path.is_absolute())
        })
        .map(|base| base.join(app).join("detection-cache"))
}

/// Folder for cached detection page results, or `None` when the platform names
/// no private cache location. No page pixels or full-page OCR text are stored;
/// field names, labels, options and boxes are. It is separate from settings so
/// the whole cache can go without touching preferences.
pub fn detection_cache_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        // Tests and unusual environments can still redirect the cache with
        // XDG_CACHE_HOME. A normal Mac account uses Library/Caches.
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return Some(xdg.join("pdfree").join("detection-cache"));
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|home| {
                home.join("Library")
                    .join("Caches")
                    .join("pdfree")
                    .join("detection-cache")
            })
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(windows)]
        let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let local_app_data = None;
        detection_cache_dir_from(
            local_app_data,
            std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
        )
    }
}

/// Delete detection results written by builds that used the `PDFree` folder
/// name on every platform. Off Windows the folder is now lowercase `pdfree`, so
/// clearing the active cache alone would leave the old files behind.
pub fn remove_legacy_detection_cache() -> std::io::Result<()> {
    #[cfg(not(windows))]
    if let Some(active) = detection_cache_dir()
        && let Some(base) = active.parent().and_then(std::path::Path::parent)
    {
        let legacy = base.join("PDFree").join("detection-cache");
        // Case-insensitive filesystems resolve both spellings to the active
        // cache, so only a distinct legacy folder may go.
        if !same_directory(&legacy, &active) {
            match std::fs::remove_dir_all(legacy) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Whether two paths name the same directory. On Unix the device and inode
/// decide; elsewhere the canonical paths are compared.
#[cfg(not(windows))]
fn same_directory(a: &std::path::Path, b: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

/// Delete the detection results cached for this user. The engine does the
/// deleting: it only removes files it wrote, and it stops a scan that is
/// already running elsewhere from putting old results back. A partial failure
/// is reported in `error` beside the counts.
pub fn clear_detection_cache() -> Result<ClearCacheResult, AutoError> {
    let directory = detection_cache_dir().ok_or_else(|| {
        AutoError::platform_unavailable("This user has no cache folder, so nothing is cached.")
    })?;
    let legacy = remove_legacy_detection_cache();
    let engine = Engine::spawn_with_detection_cache(1, Some(directory.clone()));
    engine.clear_detection_cache();
    let deadline = deadline_after(TIMEOUT)?;
    loop {
        match engine.events.recv_deadline(deadline) {
            Ok(Event::DetectionCacheCleared {
                files,
                bytes,
                error,
            }) => {
                return Ok(ClearCacheResult {
                    directory,
                    files: files as u64,
                    bytes,
                    error: error.or_else(|| {
                        legacy.err().map(|error| {
                            format!("An older cache folder could not be deleted: {error}")
                        })
                    }),
                });
            }
            Ok(_) => {}
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                // Dropping the engine here would wait for the work that timed out.
                dispose_engine_async(engine);
                return Err(AutoError::timeout("clearing the detection cache timed out"));
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                return Err(AutoError::engine("PDF engine stopped unexpectedly"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_cache_requires_a_private_root() {
        let root = std::env::current_dir().unwrap();
        let xdg = root.join("xdg-cache");
        let home = root.join("home");
        let folder = if cfg!(windows) { "PDFree" } else { "pdfree" };
        assert_eq!(detection_cache_dir_from(None, None, None), None);
        assert_eq!(
            detection_cache_dir_from(
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("relative")),
            ),
            None
        );
        assert_eq!(
            detection_cache_dir_from(None, Some(xdg.clone()), Some(home.clone())),
            Some(xdg.join(folder).join("detection-cache"))
        );
        assert_eq!(
            detection_cache_dir_from(None, None, Some(home.clone())),
            Some(home.join(".cache").join(folder).join("detection-cache"))
        );
        let local = root.join("local");
        assert_eq!(
            detection_cache_dir_from(Some(local.clone()), Some(xdg), Some(home.clone())),
            Some(local.join(folder).join("detection-cache"))
        );
        assert_eq!(
            detection_cache_dir_from(Some(PathBuf::from("relative")), None, Some(home.clone())),
            Some(home.join(".cache").join(folder).join("detection-cache"))
        );
    }
}
