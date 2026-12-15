//! Blocking transactional automation facade over pdf-engine.
//!
//! All public page arguments and returned page numbers are 1-based. Conversion
//! to pdf-engine's 0-based pages happens only inside this crate.

mod error;
pub mod mutation;
mod query;
mod session;
mod types;

pub use error::*;
pub use mutation::validate_new_output;
pub use session::{AutomationSession, OpenOptions};
pub use types::*;
pub(crate) use session::{SessionState, document_info_result, external_page, external_pages, file_size};
