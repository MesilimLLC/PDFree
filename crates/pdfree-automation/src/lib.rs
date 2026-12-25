//! Blocking transactional automation facade over pdf-engine.
//!
//! All public page arguments and returned page numbers are 1-based. Conversion
//! to pdf-engine's 0-based pages happens only inside this crate.

mod cache;
mod error;
mod forms_detect;
pub mod mutation;
pub mod print;
mod query;
mod save_lock;
mod session;
mod signing;
mod types;

pub use cache::{clear_detection_cache, detection_cache_dir, remove_legacy_detection_cache};
pub use error::*;
pub use forms_detect::{DetectScope, PACKAGED_OCR_LANGUAGES, validate_ocr_language};
pub use mutation::validate_new_output;
pub use pdf_engine::SecretPassword;
pub use pdf_engine::{write_searchable_copy, write_searchable_copy_with_cancel};
pub use print::{PrintCopyTarget, cleanup_print_target, create_print_target, invoke_system_print};
pub use session::{AutomationSession, OpenOptions};
pub(crate) use session::{SessionState, external_page, external_pages, file_size};
pub use types::*;
