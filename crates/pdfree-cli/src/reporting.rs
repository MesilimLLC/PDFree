//! The machine envelope: one JSON report per invocation and the exit code that
//! goes with it.

use pdfree_automation::AutoError;
use pdfree_protocol::{
    Diagnostic, ERR_CANCELLED, ERR_INVALID_INPUT, ERR_OUTPUT_EXISTS, ERR_PASSWORD_REJECTED,
    ERR_PASSWORD_REQUIRED, Report, failure, success,
};
use serde::Serialize;
use serde_json::Value;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub enum Body {
    /// A single JSON document: the report envelope, or a raw schema.
    Json(Value),
    /// Plain text for the guide, help and version output.
    Text(String),
    /// Nothing: the MCP server owned stdout, and only protocol frames may
    /// appear there.
    Silent,
}

pub struct Outcome {
    pub body: Body,
    pub exit_code: i32,
}

impl Outcome {
    pub fn json(value: Value) -> Self {
        Self {
            body: Body::Json(value),
            exit_code: 0,
        }
    }

    pub fn silent(exit_code: i32) -> Self {
        Self {
            body: Body::Silent,
            exit_code,
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self {
            body: Body::Text(text.into()),
            exit_code: 0,
        }
    }
}

/// A finished command: its result and the output it published, if any.
pub struct Done<T> {
    pub result: T,
    pub output: Option<PathBuf>,
}

impl<T> Done<T> {
    pub fn read(result: T) -> Self {
        Self {
            result,
            output: None,
        }
    }
}

/// A failed command. `result` is normally absent; it is present when part of
/// the work took effect and the caller needs to know.
pub struct Failure {
    pub error: Box<AutoError>,
    pub result: Option<Value>,
    pub diagnostics: Vec<Diagnostic>,
}

impl From<AutoError> for Failure {
    fn from(error: AutoError) -> Self {
        Self {
            error: Box::new(error),
            result: None,
            diagnostics: Vec::new(),
        }
    }
}

/// Run one command and wrap whatever it returns in the envelope.
pub fn respond<T: Serialize>(
    command: &str,
    input: Option<&Path>,
    work: impl FnOnce() -> Result<Done<T>, Failure>,
) -> Outcome {
    let input = input.map(displayable);
    let done = work().and_then(|done| {
        let result = serde_json::to_value(done.result).map_err(|_| {
            AutoError::engine("the command result could not be represented as JSON")
        })?;
        Ok((result, done.output))
    });
    match done {
        Ok((mut result, output)) => {
            let diagnostics = take_diagnostics(&mut result);
            finish(
                success(
                    command,
                    input,
                    output.as_deref().map(displayable),
                    result,
                    diagnostics,
                ),
                0,
            )
        }
        Err(problem) => {
            let exit_code = exit_code(&problem.error.code);
            let mut report = failure(
                command,
                input,
                None,
                (*problem.error).into(),
                problem.diagnostics,
            );
            report.result = problem.result;
            finish(report, exit_code)
        }
    }
}

/// A command line that never reached a command.
pub fn usage_error(command: &str, message: impl Into<String>) -> Outcome {
    let message = message.into();
    respond::<Value>(command, None, || {
        Err(AutoError::invalid_input(message).into())
    })
}

pub fn internal_error(command: &str) -> Outcome {
    respond::<Value>(command, None, || {
        Err(AutoError::engine("pdfree-cli failed unexpectedly").into())
    })
}

pub fn write_outcome(outcome: &Outcome, stdout: &mut impl Write) -> io::Result<()> {
    let mut text = match &outcome.body {
        Body::Json(value) => value.to_string(),
        Body::Text(text) => text.clone(),
        Body::Silent => return Ok(()),
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

fn finish(report: Report<Value>, exit_code: i32) -> Outcome {
    Outcome {
        body: Body::Json(
            serde_json::to_value(report).expect("a report of JSON values always serializes"),
        ),
        exit_code,
    }
}

fn exit_code(error_code: &str) -> i32 {
    match error_code {
        ERR_INVALID_INPUT | ERR_OUTPUT_EXISTS => 2,
        ERR_PASSWORD_REQUIRED | ERR_PASSWORD_REJECTED => 3,
        ERR_CANCELLED => 4,
        _ => 1,
    }
}

/// Diagnostics have one home in the envelope, so they move out of the results
/// that carry their own.
fn take_diagnostics(result: &mut Value) -> Vec<Diagnostic> {
    result
        .as_object_mut()
        .and_then(|result| result.remove("diagnostics"))
        .and_then(|diagnostics| serde_json::from_value(diagnostics).ok())
        .unwrap_or_default()
}

/// JSON cannot carry a path that is not Unicode. Commands reject those, and
/// the rejection itself still has to name the input.
fn displayable(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_code_maps_to_its_documented_exit_code() {
        for (code, expected) in [
            ("invalid_input", 2),
            ("output_exists", 2),
            ("password_required", 3),
            ("password_rejected", 3),
            ("cancelled", 4),
            ("permission_denied", 1),
            ("not_found", 1),
            ("busy", 1),
            ("stale_revision", 1),
            ("engine_error", 1),
            ("timeout", 1),
            ("limit_exceeded", 1),
            ("platform_unavailable", 1),
        ] {
            assert_eq!(exit_code(code), expected, "{code}");
        }
    }

    #[test]
    fn result_diagnostics_move_into_the_envelope() {
        let outcome = respond("extract", None, || {
            Ok(Done::read(serde_json::json!({
                "revision": 0,
                "diagnostics": [Diagnostic::warning("not_secure_redaction", "careful")],
            })))
        });
        let Body::Json(report) = outcome.body else {
            panic!("reports are JSON");
        };
        assert_eq!(report["diagnostics"][0]["code"], "not_secure_redaction");
        assert!(report["result"].get("diagnostics").is_none());
    }

    #[test]
    fn output_is_one_newline_terminated_document() {
        let mut bytes = Vec::new();
        write_outcome(&internal_error("info"), &mut bytes).unwrap();
        assert_eq!(bytes.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert_eq!(bytes.last(), Some(&b'\n'));
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report["error"]["code"], "engine_error");
    }
}
