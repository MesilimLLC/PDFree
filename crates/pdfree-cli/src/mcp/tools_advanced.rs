//! Detection, signatures, printing and cache maintenance.

use super::config::Gate;
use super::tools::{Call, Effect, ToolSpec};
use super::tools_read::{optional_pages, require_absolute};
use super::types::{DetectFormsInput, DocumentInput, NoInput, SignInput};
use crate::input::{certificate_file, load_secret_env};
use pdfree_automation::{
    AutoError, AutomationSession, ClearCacheResult, DetectFormsResult, DetectScope, PrintResult,
    SecretPassword, SignResult, VerifyResult, clear_detection_cache,
};
use std::time::Duration;

/// A whole scan is one step, so it gets more time than the other operations.
const DETECTION_TIMEOUT_MS: u64 = 300_000;
/// Keeps every scan well inside the lifetime of the task that runs it.
const MAX_DETECTION_TIMEOUT_MS: u64 = 3_600_000;

pub fn tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "pdfree_verify",
            "Check that signed content is intact. A result is not a pass: every signature needs integrity_verified true and no error. This does not check who the signer is, so never report a signature as trusted.",
            verify,
        ),
        ToolSpec::new(
            "pdfree_detect_forms",
            "Find form fields with offline OCR and write a new PDF. The fields are only listed unless confirm is true. The handle then refers to the new file.",
            detect_forms,
        )
        .gate(Gate::Writes)
        .effect(Effect::Adds)
        .with_task(),
        ToolSpec::new(
            "pdfree_clear_cache",
            "Delete the form detection results that the PDFree desktop app cached for this user. Documents are not affected.",
            clear_cache,
        )
        .gate(Gate::Writes)
        .effect(Effect::Deletes),
        ToolSpec::new(
            "pdfree_sign",
            "Sign an unsigned digital signature field into a new PDF. This makes a legal-looking statement in someone's name, so ask the user first.",
            sign,
        )
        .gate(Gate::Signing)
        .effect(Effect::Adds)
        .with_task(),
        ToolSpec::new(
            "pdfree_print",
            "Send the document, including unsaved edits, to the default printer. Ask the user first. Success means the system accepted the job, not that paper came out.",
            print,
        )
        .gate(Gate::Print)
        .effect(Effect::Adds)
        .with_task(),
    ]
}

fn verify(call: &Call, input: DocumentInput) -> Result<VerifyResult, AutoError> {
    call.session(&input.document)?.verify()
}

fn detect_forms(call: &Call, input: DetectFormsInput) -> Result<DetectFormsResult, AutoError> {
    // The derived default is the server's operation timeout raised to what a
    // scan needs, clamped to the validated range: a server started with a
    // longer --timeout-ms must not make a caller that never asked for a
    // timeout fail validation as if it had.
    let timeout_ms = input.timeout_ms.unwrap_or_else(|| {
        call.shared
            .policy
            .timeout_ms
            .clamp(DETECTION_TIMEOUT_MS, MAX_DETECTION_TIMEOUT_MS)
    });
    if !(1..=MAX_DETECTION_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(AutoError::invalid_input(format!(
            "timeout_ms must be from 1 to {MAX_DETECTION_TIMEOUT_MS}"
        )));
    }
    let session: AutomationSession = call
        .session(&input.document)?
        .with_timeout(Duration::from_millis(timeout_ms))?;
    let scope = match optional_pages(&session, input.pages.as_deref())? {
        Some(pages) => DetectScope::Pages(pages),
        None => DetectScope::Document,
    };
    session.detect_forms(scope, input.confirm, &input.language, &input.output)
}

fn clear_cache(_: &Call, _: NoInput) -> Result<ClearCacheResult, AutoError> {
    let result = clear_detection_cache()?;
    match &result.error {
        None => Ok(result),
        // Cached document details may remain, so this is not a success.
        Some(message) => Err(AutoError::with_details(
            pdfree_protocol::ERR_ENGINE_ERROR,
            message.clone(),
            false,
            serde_json::json!({ "files": result.files, "bytes": result.bytes }),
        )),
    }
}

fn sign(call: &Call, input: SignInput) -> Result<SignResult, AutoError> {
    let password = SecretPassword::new(load_secret_env(&input.certificate_password_env)?);
    require_absolute(&input.certificate)?;
    let certificate = certificate_file(&input.certificate)?;
    call.session(&input.document)?
        .sign(&input.field_id, &certificate, password, &input.output)
}

fn print(call: &Call, input: DocumentInput) -> Result<PrintResult, AutoError> {
    call.session(&input.document)?.print()
}
