//! Versioned wire protocol shared by PDFree's agent-facing surfaces.
//!
//! This crate intentionally contains only data contracts, validation that does
//! not require an open document, stable identity parsing, conversions to and
//! from viewer-core values, and JSON Schema generation.

mod ids;
mod ops;
mod report;
mod schema;

pub use ids::*;
pub use ops::*;
pub use report::*;
pub use schema::*;

pub const PROTOCOL_VERSION: &str = "1";
pub const OP_SCHEMA_VERSION: u32 = 1;

pub const ERR_INVALID_INPUT: &str = "invalid_input";
pub const ERR_PASSWORD_REQUIRED: &str = "password_required";
pub const ERR_PASSWORD_REJECTED: &str = "password_rejected";
pub const ERR_PERMISSION_DENIED: &str = "permission_denied";
pub const ERR_NOT_FOUND: &str = "not_found";
pub const ERR_BUSY: &str = "busy";
pub const ERR_STALE_REVISION: &str = "stale_revision";
pub const ERR_OUTPUT_EXISTS: &str = "output_exists";
pub const ERR_CANCELLED: &str = "cancelled";
pub const ERR_ENGINE_ERROR: &str = "engine_error";
pub const ERR_TIMEOUT: &str = "timeout";
pub const ERR_LIMIT_EXCEEDED: &str = "limit_exceeded";
pub const ERR_PLATFORM_UNAVAILABLE: &str = "platform_unavailable";
