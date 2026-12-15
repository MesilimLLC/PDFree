use pdfree_protocol::{
    ERR_BUSY, ERR_CANCELLED, ERR_ENGINE_ERROR, ERR_INVALID_INPUT, ERR_NOT_FOUND,
    ERR_OUTPUT_EXISTS, ERR_PASSWORD_REJECTED, ERR_PASSWORD_REQUIRED, ERR_PERMISSION_DENIED,
    ERR_PLATFORM_UNAVAILABLE, ERR_STALE_REVISION, ERR_TIMEOUT,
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
        Self::new(ERR_PASSWORD_REJECTED, "The password was not accepted", false)
    }

    pub fn platform_unavailable(message: impl Into<String>) -> Self {
        Self::new(ERR_PLATFORM_UNAVAILABLE, message, false)
    }

    pub fn engine_message(message: impl Into<String>) -> Self {
        let message = message.into();
        let lower = message.to_ascii_lowercase();
        if lower.contains("does not permit") || lower.contains("permission") {
            Self::permission_denied(message)
        } else if lower.contains("already exists") {
            Self::output_exists(message)
        } else if lower.contains("revision changed") || lower.contains("document changed") {
            Self::stale_revision(message)
        } else if lower.contains("cancelled") || lower.contains("canceled") {
            Self::new(ERR_CANCELLED, message, true)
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
