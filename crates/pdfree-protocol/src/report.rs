use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::PROTOCOL_VERSION;

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    pub page: Option<u32>,
    pub details: serde_json::Value,
}

impl Diagnostic {
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Info,
            message: message.into(),
            page: None,
            details: serde_json::Value::Null,
        }
    }

    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            message: message.into(),
            page: None,
            details: serde_json::Value::Null,
        }
    }

    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            message: message.into(),
            page: None,
            details: serde_json::Value::Null,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub details: serde_json::Value,
}

impl ErrorBody {
    pub fn new(code: impl Into<String>, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable,
            details: serde_json::Value::Null,
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct Report<T> {
    pub protocol_version: String,
    pub command: String,
    pub input: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub ok: bool,
    pub cancelled: bool,
    pub result: Option<T>,
    pub diagnostics: Vec<Diagnostic>,
    pub error: Option<ErrorBody>,
}

pub fn success<T>(
    command: &str,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    result: T,
    diagnostics: Vec<Diagnostic>,
) -> Report<T> {
    Report {
        protocol_version: PROTOCOL_VERSION.to_owned(),
        command: command.to_owned(),
        input,
        output,
        ok: true,
        cancelled: false,
        result: Some(result),
        diagnostics,
        error: None,
    }
}

pub fn failure<T>(
    command: &str,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    error: ErrorBody,
    diagnostics: Vec<Diagnostic>,
) -> Report<T> {
    let cancelled = error.code == crate::ERR_CANCELLED;
    Report {
        protocol_version: PROTOCOL_VERSION.to_owned(),
        command: command.to_owned(),
        input,
        output,
        ok: false,
        cancelled,
        result: None,
        diagnostics,
        error: Some(error),
    }
}
