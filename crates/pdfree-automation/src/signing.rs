//! Digital signing and signature verification. Signing is an engine file
//! operation with its own cancellation flag; verification rides the engine's
//! password-aware inspection path over a coherent snapshot of the document.

use crate::{
    AutoError, AutomationSession, SignResult, SignatureCertificateResult,
    SignatureVerificationDetails, SignatureVerificationResult, VerifyResult, file_size,
};
use pdf_engine::{Event, SecretPassword, SigningRequest};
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
        // The state guard must not live across the blocking event loops that
        // follow; read-only queries on a cloned session would otherwise wait
        // for the whole signing operation.
        drop(state);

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
            .engine()
            .sign(document, revision, operation, request)
        {
            return Err(AutoError::busy("PDF engine is busy"));
        }
        // The engine clears its signing cancel flag when accepting the
        // command, which swallows any cancel() that landed before dispatch;
        // without re-assertion the publication gate would read the cleared
        // flag and publish output the caller already cancelled. Because
        // cancel() raises the session flag first, re-asserting here closes
        // that window; a cancel landing afterwards sets the engine flag
        // directly and nothing clears it mid-operation.
        if self.is_cancelled() {
            self.inner.engine().cancel_signing();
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
                    // engine_message exact-matches the genuine cancellation
                    // messages; substring matching would misclassify
                    // execution failures that merely mention cancellation.
                    return Err(AutoError::engine_message(message));
                }
                _ => {}
            }
        }
    }

    /// Verify every digital signature field in the document. Verification
    /// rides the engine's inspection path: the worker holds the document
    /// password, so encrypted PDFs verify too, and the bytes checked are a
    /// coherent snapshot of what the session opened or last saved rather
    /// than whatever a third party may have written to the path since.
    /// Fields that cannot be verified report their error inline rather than
    /// failing the whole operation.
    ///
    /// Signatures attest to committed bytes, so the document must not carry
    /// unsaved edits: save or undo them first. The rejection is retryable.
    pub fn verify(&self) -> Result<VerifyResult, AutoError> {
        // The request mutex is held across the whole operation so the forms
        // snapshot, the revision, and every inspection stay consistent with
        // each other; a mutation interleaving midway could otherwise retire
        // the xrefs being verified.
        let _request = self.lock_request()?;
        self.ensure_active()?;
        let state = self.lock_state()?;
        let revision = state.revision;
        let signed = state.info.signed;
        let pages = state.info.pages;
        if state.dirty {
            return Err(AutoError::engine_message(
                "Save and review your edits before checking a signature.",
            ));
        }
        drop(state);
        let document = self.inner.document;

        // Find every digital signature field, deduplicating shared xrefs the
        // way the engine does when several widgets draw one field.
        let mut fields: Vec<(String, i32)> = Vec::new();
        let mut seen = HashSet::new();
        let all_pages: Vec<usize> = (0..pages).collect();
        for chunk in all_pages.chunks(16) {
            self.inner
                .engine()
                .form_pages(document, revision, chunk.to_vec());
            let mut pending: HashSet<usize> = chunk.iter().copied().collect();
            let deadline = self.deadline()?;
            while !pending.is_empty() {
                // Read-only verification cannot corrupt session state, so
                // receive errors (cancellation, timeout) propagate directly
                // instead of poisoning the session as outcome-unknown.
                match self.recv_event(deadline)? {
                    Event::Forms {
                        document: id,
                        revision: event_revision,
                        page,
                        fields: page_fields,
                    } if id == document && event_revision == revision && pending.remove(&page) => {
                        for field in page_fields {
                            if field.spec.kind != FieldKind::DigitalSignature {
                                continue;
                            }
                            if seen.insert(field.id.field) {
                                let page_external = field.id.page as u32 + 1;
                                fields.push((
                                    format!(
                                        "{page_external}:{}:{}",
                                        field.id.field, field.id.widget
                                    ),
                                    field.id.field,
                                ));
                            }
                        }
                    }
                    Event::ReaderError {
                        document: id,
                        operation: "forms",
                        page: Some(page),
                        message,
                    } if id == document && pending.remove(&page) => {
                        self.drain_form_pages(deadline, pending);
                        return Err(AutoError::engine_message(message));
                    }
                    _ => {}
                }
            }
        }

        let mut signatures = Vec::new();
        for (field_id, xref) in fields {
            let operation = self.next_operation();
            if !self
                .inner
                .engine()
                .inspect_signature(document, revision, operation, xref)
            {
                return Err(AutoError::busy("PDF engine is busy"));
            }
            let deadline = self.deadline()?;
            let outcome = loop {
                match self.recv_event(deadline)? {
                    Event::SignatureInspected {
                        document: id,
                        operation: event_operation,
                        integrity,
                    } if id == document && event_operation == operation => {
                        break Ok(integrity);
                    }
                    Event::FileError {
                        document: id,
                        operation: event_operation,
                        message,
                    } if id == document && event_operation == operation => {
                        break Err(message);
                    }
                    _ => {}
                }
            };
            let (signer, integrity_verified, certificate_trust_evaluated, error, details) =
                match outcome {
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
                    Err(message) => (String::new(), false, false, Some(message), None),
                };
            signatures.push(SignatureVerificationResult {
                field_id,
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
            .engine()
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
                        // The engine reports the generic kind label as the
                        // reason for every digital signature field, which
                        // would make this message circular. When the field is
                        // unsigned (already rejected above) yet unsignable
                        // with that generic label, the cause is a seed-value
                        // or lock policy the signer does not support; other
                        // reasons (permissions, locks) are already specific.
                        let detail = if field.reason == "Digital signature field" {
                            "it carries a seed-value or lock policy PDFree does not support"
                                .to_owned()
                        } else {
                            field.reason.clone()
                        };
                        return Err(AutoError::permission_denied(format!(
                            "digital signature field cannot be signed: {detail}"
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
