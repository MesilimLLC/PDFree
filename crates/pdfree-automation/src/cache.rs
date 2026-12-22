//! The user's detection cache folder, shared with the desktop app.
//!
//! Automation sessions never read or write this cache, so the same input
//! always gets a fresh scan. It is only cleared from here, because it holds
//! field names and labels from documents the user scanned in the app.

use crate::session::deadline_after;
use crate::{AutoError, ClearCacheResult};
use pdf_engine::{Engine, Event};
use std::path::PathBuf;
use std::time::Duration;

/// Clearing lists and deletes a small, size-capped folder.
const TIMEOUT: Duration = Duration::from_secs(60);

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

/// Delete the detection results cached for this user. The engine does the
/// deleting: it only removes files it wrote, and it stops a scan that is
/// already running elsewhere from putting old results back. A partial failure
/// is reported in `error` beside the counts.
pub fn clear_detection_cache() -> Result<ClearCacheResult, AutoError> {
    let directory = detection_cache_dir().ok_or_else(|| {
        AutoError::platform_unavailable("This user has no cache folder, so nothing is cached.")
    })?;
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
                    error,
                });
            }
            Ok(_) => {}
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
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
