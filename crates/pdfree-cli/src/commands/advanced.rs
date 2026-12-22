//! Detection, signing, verification, printing and cache maintenance.

use super::mutate::new_output;
use super::read::{query, query_effect};
use crate::cli::{DetectFormsArgs, InputArgs, SignArgs};
use crate::input::{Source, absolute, has_extension, load_secret_env, select_pages};
use crate::reporting::{Done, Failure, Outcome, respond};
use pdfree_automation::{
    AutoError, AutomationSession, DetectScope, SecretPassword, clear_detection_cache,
    validate_ocr_language,
};

pub fn detect_forms(args: DetectFormsArgs) -> Outcome {
    respond("detect-forms", Some(&args.source.input), || {
        let source = Source::new(&args.source, args.timeout_ms)?;
        validate_ocr_language(&args.language)?;
        let output = new_output(&args.output, "pdf")?;
        let session = source.open()?;
        // clap guarantees exactly one of --pages and --document.
        let scope = match &args.pages {
            Some(range) => DetectScope::Pages(select_pages(&session, range)?),
            None => DetectScope::Document,
        };
        let result = session.detect_forms(scope, args.confirm, &args.language, &output)?;
        Ok(Done {
            output: Some(result.output.clone()),
            result,
        })
    })
}

pub fn sign(args: SignArgs) -> Outcome {
    respond("sign", Some(&args.common.source.input), || {
        let certificate_password =
            SecretPassword::new(load_secret_env(&args.certificate_password_env)?);
        let source = Source::try_from(&args.common)?;
        pdfree_protocol::parse_field_id(&args.field_id)
            .map_err(|error| AutoError::invalid_input(error.to_string()))?;
        let certificate = absolute(&args.certificate)?;
        if !has_extension(&certificate, &["p12", "pfx"]) {
            return Err(AutoError::invalid_input(
                "the certificate must be a PKCS#12 file with the .p12 or .pfx extension",
            )
            .into());
        }
        if !certificate.is_file() {
            return Err(AutoError::invalid_input(format!(
                "certificate {} is unavailable",
                certificate.display()
            ))
            .into());
        }
        let output = new_output(&args.output, "pdf")?;
        let result =
            source
                .open()?
                .sign(&args.field_id, &certificate, certificate_password, &output)?;
        Ok(Done {
            output: Some(result.output.clone()),
            result,
        })
    })
}

pub fn verify(args: InputArgs) -> Outcome {
    query("verify", &args, AutomationSession::verify)
}

pub fn print(args: InputArgs) -> Outcome {
    query_effect("print", &args, AutomationSession::print)
}

pub fn clear_cache() -> Outcome {
    respond("clear-cache", None, || {
        let result = clear_detection_cache()?;
        match &result.error {
            None => Ok(Done::read(result)),
            // Cached document details may remain, so this is not a success.
            Some(message) => Err(Failure {
                error: Box::new(AutoError::engine(message.clone())),
                result: serde_json::to_value(&result).ok(),
                diagnostics: Vec::new(),
            }),
        }
    })
}
