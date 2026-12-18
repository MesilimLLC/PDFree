//! Digital signing and signature verification. Signing is an engine file
//! operation with its own cancellation flag; verification reopens the file
//! read-only through the engine's `verify_signature` utility.

use crate::{
    AutoError, AutomationSession, SignResult, SignatureCertificateResult,
    SignatureVerificationDetails, SignatureVerificationResult, VerifyResult, file_size,
};
use pdf_engine::{Event, SecretPassword, SigningRequest, verify_signature};
use std::collections::HashSet;
use std::path::Path;
use viewer_core::FieldKind;

use crate::mutation::field_ref;

impl AutomationSession {
    /// Sign one unsigned digital signature field into a collision-free new
    /// output. The certificate password never appears in errors, diagnostics,
    /// or logs.
    pub fn sign(
        &self,
        field_id: &str,
        certificate: &Path,
        certificate_password: SecretPassword,
        output: &Path,
    ) -> Result<SignResult, AutoError> {
        if !certificate.is_absolute() {
            return Err(AutoError::invalid_input(
                "certificate path must be absolute",
            ));
        }
        if !certificate.is_file() {
            return Err(AutoError::invalid_input(format!(
                "certificate {} is unavailable",
                certificate.display()
            )));
        }
        crate::validate_new_output(output, "pdf")?;
        let reference = field_ref(field_id)?;
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        if reference.page >= state.info.pages {
            return Err(AutoError::invalid_input(
                "field page is outside the document",
            ));
        }
        let document = self.inner.document;
        let revision = state.revision;

        // Validate the target is an unsigned digital signature field before
        // touching the certificate, so rejection never involves secret use.
        self.validate_signature_field(document, revision, &reference)?;

        let operation = self.next_operation();
        let request = SigningRequest {
            field: reference,
            certificate: certificate.to_path_buf(),
            target: output.to_path_buf(),
            password: certificate_password,
            // The v1 wire surface does not expose signer-attached text; the
            // CLI/MCP plans can add it additively when they design their
            // signing options.
            details: pdf_engine::SigningDetails::default(),
        };
        if !self
            .inner
            .engine
            .sign(document, revision, operation, request)
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        let deadline = self.deadline()?;
        // Signing resolves at the engine's publication gate: cancellation
        // either wins before the staged output moves into place (nothing is
        // published) or publication wins (the output exists and verifies).
        // A terminal event always arrives, so drain it even after the session
        // cancel flag rises instead of preempting into outcome-unknown.
        let never_cancelled = std::sync::atomic::AtomicBool::new(false);
        loop {
            let event = match crate::session::receive_event(
                &self.inner.events,
                self.inner.document,
                deadline,
                &never_cancelled,
            ) {
                Ok(event) => event,
                Err(error) => {
                    return Err(self.outcome_unknown_error(error, "signing"));
                }
            };
            match event {
                Event::Signed {
                    document: id,
                    operation: event_operation,
                    path,
                    integrity,
                } if id == document && event_operation == operation => {
                    return Ok(SignResult {
                        bytes: file_size(&path),
                        output: path,
                        field_id: field_id.to_owned(),
                        signer: integrity.signer,
                        integrity_verified: integrity.integrity_verified,
                        certificate_trust_evaluated: integrity.certificate_trust_evaluated,
                        revision,
                    });
                }
                Event::FileError {
                    document: id,
                    operation: event_operation,
                    message,
                } if id == document && event_operation == operation => {
                    if message.to_ascii_lowercase().contains("cancelled") {
                        return Err(AutoError::cancelled());
                    }
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }

    /// Verify every digital signature field in the document at its current
    /// path. Fields that cannot be verified report their error inline rather
    /// than failing the whole operation.
    pub fn verify(&self) -> Result<VerifyResult, AutoError> {
        // verify performs no engine mutation and the per-field check reopens
        // the file independently, so it may reuse the forms query directly.
        let forms = self.forms()?;
        let state = self.lock_state()?;
        let path = state.path.clone();
        let signed = state.info.signed;
        drop(state);
        let mut signatures = Vec::new();
        let mut seen = HashSet::new();
        for field in &forms.fields {
            if field.kind != pdfree_protocol::FieldKindWire::DigitalSignature {
                continue;
            }
            if !seen.insert(field.field_xref) {
                continue;
            }
            let (signer, integrity_verified, certificate_trust_evaluated, error, details) =
                match verify_signature(&path, field.field_xref, None) {
                    Ok(integrity) => {
                        let details = SignatureVerificationDetails {
                            reason: integrity.details.reason,
                            location: integrity.details.location,
                            contact: integrity.details.contact,
                            signing_time: integrity.details.signing_time,
                            certificate: integrity.details.certificate.map(|certificate| {
                                SignatureCertificateResult {
                                    subject: certificate.subject,
                                    issuer: certificate.issuer,
                                    serial: certificate.serial,
                                    not_before: certificate.not_before,
                                    not_after: certificate.not_after,
                                    sha256: certificate.sha256,
                                }
                            }),
                        };
                        (
                            integrity.signer,
                            integrity.integrity_verified,
                            integrity.certificate_trust_evaluated,
                            None,
                            Some(details),
                        )
                    }
                    Err(message) => (String::new(), false, false, Some(message.to_string()), None),
                };
            signatures.push(SignatureVerificationResult {
                field_id: field.id.clone(),
                signer,
                integrity_verified,
                certificate_trust_evaluated,
                error,
                details,
            });
        }
        Ok(VerifyResult {
            document_signed: signed,
            signatures,
        })
    }

    /// Confirm `reference` names an unsigned digital signature field by
    /// querying the live form state for its page. Rejects before any
    /// certificate or output work when the field is missing, the wrong kind,
    /// already signed, or locked.
    fn validate_signature_field(
        &self,
        document: u64,
        revision: u64,
        reference: &viewer_core::FieldRef,
    ) -> Result<(), AutoError> {
        self.inner
            .engine
            .form_pages(document, revision, vec![reference.page]);
        let deadline = self.deadline()?;
        loop {
            // Read-only validation cannot corrupt session state, so receive
            // errors (cancellation, timeout) propagate directly instead of
            // poisoning the session as outcome-unknown.
            let event = self.recv_event(deadline)?;
            match event {
                Event::Forms {
                    document: id,
                    revision: event_revision,
                    page,
                    fields,
                } if id == document && event_revision == revision && page == reference.page => {
                    let field = fields.iter().find(|field| {
                        field.id.field == reference.field && field.id.widget == reference.widget
                    });
                    let Some(field) = field else {
                        return Err(AutoError::invalid_input(
                            "field_id does not name a form field in the document",
                        ));
                    };
                    if field.spec.kind != FieldKind::DigitalSignature {
                        return Err(AutoError::invalid_input(
                            "field_id does not name a digital signature field",
                        ));
                    }
                    if field.signed {
                        return Err(AutoError::invalid_input(
                            "field_id names a digital signature field that is already signed",
                        ));
                    }
                    if !field.signable {
                        return Err(AutoError::permission_denied(format!(
                            "digital signature field cannot be signed: {}",
                            field.reason
                        )));
                    }
                    return Ok(());
                }
                Event::ReaderError {
                    document: id,
                    operation: "forms",
                    page: Some(page),
                    message,
                } if id == document && page == reference.page => {
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }
}
