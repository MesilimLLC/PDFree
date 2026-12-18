use pdfree_protocol::{
    ERR_BUSY, ERR_CANCELLED, ERR_ENGINE_ERROR, ERR_INVALID_INPUT, ERR_NOT_FOUND, ERR_OUTPUT_EXISTS,
    ERR_PASSWORD_REJECTED, ERR_PASSWORD_REQUIRED, ERR_PERMISSION_DENIED, ERR_PLATFORM_UNAVAILABLE,
    ERR_STALE_REVISION, ERR_TIMEOUT,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct AutoError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub details: serde_json::Value,
}

impl AutoError {
    pub fn new(code: impl Into<String>, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable,
            details: serde_json::Value::Null,
        }
    }

    pub fn with_details(
        code: impl Into<String>,
        message: impl Into<String>,
        retryable: bool,
        details: serde_json::Value,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable,
            details,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(ERR_INVALID_INPUT, message, false)
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(ERR_PERMISSION_DENIED, message, false)
    }

    pub fn output_exists(message: impl Into<String>) -> Self {
        Self::new(ERR_OUTPUT_EXISTS, message, false)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ERR_NOT_FOUND, message, false)
    }

    pub fn busy(message: impl Into<String>) -> Self {
        Self::new(ERR_BUSY, message, true)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new(ERR_TIMEOUT, message, true)
    }

    pub fn cancelled() -> Self {
        Self::new(ERR_CANCELLED, "The automation session was cancelled", true)
    }

    pub fn engine(message: impl Into<String>) -> Self {
        Self::new(ERR_ENGINE_ERROR, message, false)
    }

    pub fn stale_revision(message: impl Into<String>) -> Self {
        Self::new(ERR_STALE_REVISION, message, true)
    }

    pub fn password_required() -> Self {
        Self::new(ERR_PASSWORD_REQUIRED, "This PDF requires a password", false)
    }

    pub fn password_rejected() -> Self {
        Self::new(
            ERR_PASSWORD_REJECTED,
            "The password was not accepted",
            false,
        )
    }

    pub fn platform_unavailable(message: impl Into<String>) -> Self {
        Self::new(ERR_PLATFORM_UNAVAILABLE, message, false)
    }

    pub fn engine_message(message: impl Into<String>) -> Self {
        let message = message.into();
        let lower = message.to_ascii_lowercase();
        if lower.starts_with("this pdf does not permit ")
            || lower.starts_with("an imported pdf does not permit ")
        {
            Self::permission_denied(message)
        } else if lower == "output already exists"
            || lower.starts_with("output already exists:")
            || lower == "that filename already exists. choose a new name."
            || lower == "a split output already exists; no files were created"
        {
            Self::output_exists(message)
        } else if lower.starts_with("document revision changed")
            || lower.starts_with("document changed during ")
            || lower.starts_with("document changed before ")
            || lower.starts_with("the document changed; ")
            || lower.starts_with("the document changed before ")
        {
            Self::stale_revision(message)
        } else if lower == "field detection cancelled."
            || lower == "field detection cancelled; no fields were created."
            || lower == "signing cancelled."
            || lower == "signing cancelled; no output was published."
            || lower == "file operation cancelled; no output was published."
        {
            Self::new(ERR_CANCELLED, message, true)
        } else if lower == "field name already exists."
            || lower == "group name already exists."
            || (lower.starts_with("a field named ") && lower.ends_with(" already exists."))
        {
            Self::invalid_input(message)
        } else if lower == "save and review your edits before signing."
            || lower == "save and review your edits before checking a signature."
        {
            // A transient document-state rejection: saving first and retrying
            // the same signing or verification request succeeds, so agents
            // may retry.
            Self::new(ERR_ENGINE_ERROR, message, true)
        } else if lower.contains("no longer exists") || lower.contains("not found") {
            Self::not_found(message)
        } else {
            Self::engine(message)
        }
    }
}

impl Display for AutoError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl Error for AutoError {}

impl From<AutoError> for pdfree_protocol::ErrorBody {
    fn from(value: AutoError) -> Self {
        Self {
            code: value.code,
            message: value.message,
            retryable: value.retryable,
            details: value.details,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_existing_names_and_merge_cancellation_are_engine_errors() {
        assert_eq!(
            AutoError::engine_message(
                "Imported form resource names conflict with existing forms; merge cancelled"
            )
            .code,
            ERR_ENGINE_ERROR
        );
        assert_eq!(
            AutoError::engine_message("Field name already exists.").code,
            ERR_INVALID_INPUT
        );
    }

    #[test]
    fn permission_denials_keep_their_code_for_document_and_imported_sources() {
        assert_eq!(
            AutoError::engine_message("This PDF does not permit copying").code,
            ERR_PERMISSION_DENIED
        );
        assert_eq!(
            AutoError::engine_message("An imported PDF does not permit copying").code,
            ERR_PERMISSION_DENIED
        );
    }

    #[test]
    fn known_output_conflicts_and_document_cancellation_keep_their_codes() {
        assert_eq!(
            AutoError::engine_message("A split output already exists; no files were created").code,
            ERR_OUTPUT_EXISTS
        );
        assert_eq!(
            AutoError::engine_message("Field detection cancelled.").code,
            ERR_CANCELLED
        );
    }
}
