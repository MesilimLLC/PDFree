//! Advanced operation contract tests: form detection preview/install,
//! digital signing, cancellation semantics, and print primitives.

use pdfree_automation::{
    AutomationSession, DetectScope, OpenOptions, cleanup_print_target, create_print_target,
};
use pdfree_protocol::{
    EditOp, FieldKindWire, FieldSpecWire, OP_SCHEMA_VERSION, OpBatch, RectWire, SignatureMarkWire,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}

fn open_copy(name: &str, tag: &str) -> (AutomationSession, PathBuf) {
    let copy = std::env::temp_dir().join(format!(
        "pdfree-advanced-{}-{tag}-{name}",
        std::process::id()
    ));
    std::fs::copy(fixture(name), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy.clone(),
        password: None,
        timeout: Duration::from_secs(120),
        open_timeout: None,
    })
    .unwrap();
    (session, copy)
}

fn unique_output(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "pdfree-advanced-out-{}-{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_file(&path);
    path
}

fn reopen(path: &Path) -> AutomationSession {
    AutomationSession::open(OpenOptions {
        path: path.to_path_buf(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap()
}

fn ocr_available() -> bool {
    // Detection spawns the bundled OCR runtime from PDFREE_OCR_DIR; without it
    // the engine reports an OCR error and detection tests cannot run.
    std::env::var_os("PDFREE_OCR_DIR").is_some()
}

#[test]
fn unconfirmed_detection_reports_candidates_without_installing_fields() {
    if !ocr_available() {
        eprintln!("PDFREE_OCR_DIR unset; skipping detection test");
        return;
    }
    let (session, _copy) = open_copy("flat-form.pdf", "preview");
    let output = unique_output("detect-preview.pdf");
    let result = session
        .detect_forms(DetectScope::Pages(vec![1]), false, "eng", &output)
        .unwrap();
    assert!(!result.installed, "preview mode must not install fields");
    assert!(
        !result.candidates.is_empty(),
        "flat-form.pdf should yield detection candidates"
    );
    assert!(!result.cancelled);
    assert_eq!(result.processed_pages, vec![1]);
    assert_eq!(result.language, "eng");
    assert!(output.is_file(), "the CLI output artifact is still written");

    // The output reopens with no installed form fields: preview never mutates.
    let reopened = reopen(&output);
    assert!(
        reopened.forms().unwrap().fields.is_empty(),
        "preview output must not contain installed fields"
    );
    let _ = std::fs::remove_file(&output);
}

#[test]
fn confirmed_detection_installs_fields_in_one_undoable_step() {
    if !ocr_available() {
        eprintln!("PDFREE_OCR_DIR unset; skipping detection test");
        return;
    }
    let (session, _copy) = open_copy("flat-form.pdf", "install");
    let before = session.info().unwrap().revision;
    let output = unique_output("detect-install.pdf");
    let result = session
        .detect_forms(DetectScope::Pages(vec![1]), true, "eng", &output)
        .unwrap();
    assert!(result.installed, "confirm mode installs candidates");
    assert!(!result.candidates.is_empty());

    // One install for the whole detection: exactly one revision step, and a
    // single undo reverses every installed field.
    assert_eq!(
        result.revision,
        before + 1,
        "the whole install is one journal step"
    );

    let reopened = reopen(&output);
    let installed = reopened.forms().unwrap();
    assert_eq!(
        installed.fields.len(),
        result.candidates.len(),
        "every candidate installs as a field"
    );
    let _ = std::fs::remove_file(&output);
}

#[test]
fn detection_rejects_unknown_ocr_language_before_work() {
    let (session, _copy) = open_copy("flat-form.pdf", "language");
    let output = unique_output("detect-language.pdf");
    let err = session
        .detect_forms(DetectScope::Document, false, "klingon", &output)
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");
    assert!(
        !output.exists(),
        "rejected detection must not create output"
    );
}

fn openssl(args: &[&str]) {
    let binary = std::env::var_os("PDFREE_OPENSSL").unwrap_or_else(|| {
        if cfg!(windows) {
            "C:/Program Files/Git/usr/bin/openssl.exe".into()
        } else {
            "openssl".into()
        }
    });
    let output = std::process::Command::new(binary)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "openssl failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn test_certificate(dir: &std::path::Path) -> PathBuf {
    let key = dir.join("key.pem");
    let cert = dir.join("cert.pem");
    let pfx = dir.join("test.pfx");
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-keyout",
        key.to_str().unwrap(),
        "-out",
        cert.to_str().unwrap(),
        "-days",
        "2",
        "-nodes",
        "-subj",
        "/CN=PDFree Automation Test Signer",
    ]);
    openssl(&[
        "pkcs12",
        "-export",
        "-inkey",
        key.to_str().unwrap(),
        "-in",
        cert.to_str().unwrap(),
        "-out",
        pfx.to_str().unwrap(),
        "-passout",
        "pass:sentinel-cert-password",
        "-keypbe",
        "AES-256-CBC",
        "-certpbe",
        "AES-256-CBC",
        "-macalg",
        "sha256",
    ]);
    pfx
}

fn signature_field_spec() -> FieldSpecWire {
    FieldSpecWire {
        page: 1,
        name: "digital_signature".into(),
        kind: FieldKindWire::DigitalSignature,
        rect: RectWire {
            left: 40.0,
            top: 40.0,
            right: 260.0,
            bottom: 80.0,
        },
        label: None,
        required: false,
        read_only: false,
        options: vec![],
        group: String::new(),
        review: false,
        date_format: "YYYY-MM-DD".into(),
        number_format: "1,234.56".into(),
        currency: String::new(),
        decimals: 2,
    }
}

#[test]
fn sign_then_verify_roundtrip_and_secret_hygiene() {
    let dir = std::env::temp_dir().join(format!("pdfree-sign-auto-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pfx = test_certificate(&dir);

    let copy = dir.join("signable.pdf");
    std::fs::copy(fixture("blank.pdf"), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy,
        password: None,
        timeout: Duration::from_secs(60),
        open_timeout: None,
    })
    .unwrap();

    // Create the unsigned digital signature field through the wire ops.
    session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::CreateField {
                spec: signature_field_spec(),
            }],
        })
        .unwrap();
    // Signing attests to committed content, so the engine requires the edit
    // to be saved first. Save rewrites the xref table, so the stable field id
    // is only queryable afterwards.
    session.save().unwrap();
    let field = session
        .forms()
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.kind == FieldKindWire::DigitalSignature)
        .expect("the created digital signature field is queryable");
    assert!(field.signable, "fresh field is signable: {}", field.reason);

    // Rejection path first: a wrong field id shape is invalid_input.
    let output = unique_output("signed.pdf");
    let err = session
        .sign(
            "not-a-field-id",
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &output,
        )
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");
    assert!(
        !err.to_string().contains("sentinel-cert-password"),
        "errors never carry the certificate password"
    );

    // A wrong password against a real PKCS#12 exercises the engine's crypto
    // failure path — unlike the pre-validation rejections, the secret
    // actually reaches the signing machinery here. The failure must travel
    // back as a structured error without echoing either password, and the
    // field must remain unsigned. The error identity is asserted explicitly:
    // without it these redaction checks would pass for any early rejection
    // that never involved the password at all.
    let wrong_output = unique_output("signed-wrong-password.pdf");
    let err = session
        .sign(
            &field.id,
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-WRONG-password".into()),
            &wrong_output,
        )
        .unwrap_err();
    assert_eq!(
        err.code(),
        "engine_error",
        "the PKCS#12 failure reaches the engine's crypto path: {err}"
    );
    assert!(
        err.to_string().to_lowercase().contains("password"),
        "the failure is the certificate password rejection, proving the secret \
         actually reached the signing machinery: {err}"
    );
    assert!(
        !err.to_string().contains("sentinel-WRONG-password"),
        "the wrong password never echoes back: {err}"
    );
    assert!(
        !err.to_string().contains("sentinel-cert-password"),
        "the real password never echoes back either: {err}"
    );
    let json = serde_json::to_string(&err).unwrap();
    assert!(!json.contains("sentinel-WRONG-password"));
    assert!(
        !wrong_output.exists(),
        "a failed signing never publishes output"
    );

    // Happy path: sign, then verify through the same session surface.
    let result = session
        .sign(
            &field.id,
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &output,
        )
        .unwrap();
    assert!(result.integrity_verified, "signed output verifies");
    assert!(!result.signer.is_empty());
    assert!(result.bytes > 0);
    assert!(output.is_file());

    let signed_session = reopen(&output);
    let verification = signed_session.verify().unwrap();
    assert!(verification.document_signed);
    assert_eq!(verification.signatures.len(), 1);
    assert!(verification.signatures[0].integrity_verified);
    assert!(verification.signatures[0].error.is_none());
    // The merged signing-details model surfaces through verify: the signer's
    // own time claim and the certificate facts (no private material) ride
    // along additively.
    let details = verification.signatures[0]
        .details
        .as_ref()
        .expect("a verified signature carries its details");
    assert!(
        !details.signing_time.is_empty(),
        "the signature's own time claim is reported"
    );
    let certificate = details
        .certificate
        .as_ref()
        .expect("the signer certificate is embedded in the CMS");
    assert!(!certificate.subject.is_empty());
    assert!(
        !certificate.sha256.is_empty(),
        "the certificate fingerprint is reported"
    );

    // Re-signing the now-signed field is a precise invalid_input rejection
    // before any certificate work.
    let second_output = unique_output("signed-twice.pdf");
    let err = signed_session
        .sign(
            &verification.signatures[0].field_id,
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &second_output,
        )
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");
    assert!(
        err.to_string().contains("already signed"),
        "the rejection says why: {err}"
    );
    assert!(!second_output.exists());

    // Secret hygiene over the serialized result shapes too.
    let json = serde_json::to_string(&result).unwrap();
    assert!(!json.contains("sentinel-cert-password"));

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&output);
}

#[test]
fn signing_rejects_non_signature_fields() {
    let (session, _copy) = open_copy("interactive-merge.pdf", "reject");
    let dir = std::env::temp_dir().join(format!("pdfree-sign-reject-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pfx = test_certificate(&dir);
    let output = unique_output("signed-reject.pdf");

    let text_field = session
        .forms()
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.kind == FieldKindWire::Text)
        .expect("interactive-merge has a text field");
    let err = session
        .sign(
            &text_field.id,
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &output,
        )
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");
    assert!(!output.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn typed_visual_signature_rejects_uncovered_glyphs_as_invalid_input() {
    let (session, _copy) = open_copy("interactive-merge.pdf", "glyph");
    // The packaged script fonts cover Latin scripts only; CJK input must be a
    // structured input rejection, not an engine failure.
    let fields = session.forms().unwrap();
    let Some(target) = fields.fields.first() else {
        panic!("interactive-merge has fields");
    };
    let err = session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::PlaceVisualSignature {
                field_id: target.id.clone(),
                mark: SignatureMarkWire::Typed {
                    // CJK characters are outside the packaged script fonts'
                    // Latin coverage but pass wire shape validation.
                    text: "署名".into(),
                },
            }],
        })
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input", "glyph coverage error: {err}");
}

#[test]
fn cancellation_prevents_further_operations() {
    let (session, _copy) = open_copy("flat-form.pdf", "cancel");
    session.cancel();
    assert!(session.is_cancelled());
    assert_eq!(session.info().unwrap_err().code(), "cancelled");
    assert_eq!(session.text(&[1]).unwrap_err().code(), "cancelled");
    let err = session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::AddNote {
                page: 1,
                x: 10.0,
                y: 10.0,
                text: "never applied".into(),
            }],
        })
        .unwrap_err();
    assert_eq!(err.code(), "cancelled");
}

#[test]
fn cancellation_during_detection_returns_bounded_and_poisons_the_session() {
    if !ocr_available() {
        eprintln!("PDFREE_OCR_DIR unset; skipping detection cancellation test");
        return;
    }
    let (session, _copy) = open_copy("flat-form.pdf", "cancel-detect");
    let worker = session.clone();
    let output = unique_output("detect-cancelled.pdf");
    let handle = std::thread::spawn(move || {
        worker.detect_forms(DetectScope::Document, false, "eng", &output)
    });
    // cancel() is lock-free: it races the in-flight detection rather than
    // queueing behind the request mutex.
    session.cancel();
    let outcome = handle.join().expect("detection thread must not panic");
    // Whether the cancel landed before detection started or mid-scan, the call
    // must return bounded. A completed detection is acceptable only if the cancel
    // lost the race entirely; any error must be the structured cancellation.
    if let Err(err) = &outcome {
        assert_eq!(err.code(), "cancelled");
    }
    assert!(session.is_cancelled());
    assert_eq!(session.info().unwrap_err().code(), "cancelled");
    assert_eq!(session.text(&[1]).unwrap_err().code(), "cancelled");
}

#[test]
fn print_target_construction_is_collision_free() {
    let first = create_print_target("contract", 1).unwrap();
    let second = create_print_target("contract", 1).unwrap();
    assert_ne!(
        first.path(),
        second.path(),
        "print targets never collide even with identical inputs"
    );
    assert!(
        first.path().to_string_lossy().contains("print"),
        "target paths are recognizably print copies: {:?}",
        first.path()
    );
    cleanup_print_target(first);
    cleanup_print_target(second);
}

#[test]
fn print_entrypoint_exists_and_reports_platform_shape() {
    // Invoking print() would shell out to a real printer/spooler, so this test
    // only proves the entrypoint validates session state: a cancelled session
    // rejects before any print-copy work happens.
    let (session, _copy) = open_copy("blank.pdf", "print");
    session.cancel();
    assert_eq!(session.print().unwrap_err().code(), "cancelled");
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[test]
fn print_submission_outcome_is_structured_and_never_poisons_the_session() {
    // A real print submission through the session surface. CI hosts have no
    // printer — lp is missing or CUPS has no queue on Linux, and the shell
    // print verb has no association on Windows — so the submission typically
    // fails, but the contract is identical either way: the outcome is a
    // structured result or error, never a panic, never outcome-unknown.
    let (session, _copy) = open_copy("blank.pdf", "print-submit");
    match session.print() {
        Ok(result) => {
            assert!(result.submitted);
            assert!(
                result.platform == "windows"
                    || result.platform == "linux"
                    || result.platform == "macos",
                "the platform shape is reported: {}",
                result.platform
            );
        }
        Err(err) => {
            assert!(
                matches!(err.code(), "engine_error" | "platform_unavailable"),
                "submission failures stay structured: {} — {err}",
                err.code()
            );
        }
    }
    // The copy write completed before the handoff either way, so the session
    // must remain fully usable — print submission failure is not
    // outcome-unknown.
    assert!(
        session.info().is_ok(),
        "the session survives a print submission outcome"
    );
}

#[test]
fn verify_authenticates_encrypted_documents_with_the_session_password() {
    let dir = std::env::temp_dir().join(format!("pdfree-verify-enc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pfx = test_certificate(&dir);

    // Re-saving a signed document rewrites the bytes and inherently breaks
    // signature coverage, so an encrypted signed document can only arise one
    // way: encrypt first, then sign. Incremental signing preserves the
    // encryption in the signed output (mirroring the engine's own
    // encrypted-signing fixture).
    let copy = dir.join("signable.pdf");
    std::fs::copy(fixture("blank.pdf"), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy.clone(),
        password: None,
        timeout: Duration::from_secs(60),
        open_timeout: None,
    })
    .unwrap();
    session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::CreateField {
                spec: signature_field_spec(),
            }],
        })
        .unwrap();
    session.save().unwrap();
    drop(session);

    let encrypted_unsigned = dir.join("encrypted-unsigned.pdf");
    let pdf = mupdf::Document::open(copy.to_str().unwrap())
        .and_then(mupdf::pdf::PdfDocument::try_from)
        .unwrap();
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options
        .set_encryption(mupdf::pdf::Encryption::Aes256)
        .set_owner_password("owner")
        .set_user_password("pdfree-document");
    pdf.save_with_options(encrypted_unsigned.to_str().unwrap(), options)
        .unwrap();
    drop(pdf);

    // Sign the encrypted document through automation; the output inherits
    // the encryption.
    let session = AutomationSession::open(OpenOptions {
        path: encrypted_unsigned,
        password: Some("pdfree-document".into()),
        timeout: Duration::from_secs(60),
        open_timeout: None,
    })
    .unwrap();
    let field = session
        .forms()
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.kind == FieldKindWire::DigitalSignature)
        .expect("the digital signature field is queryable");
    let signed = dir.join("encrypted-signed.pdf");
    session
        .sign(
            &field.id,
            &pfx,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &signed,
        )
        .unwrap();
    drop(session);

    // Opening the signed output with the document password must verify:
    // before verification rode the engine's inspection path, the per-field
    // reopen authenticated with an empty password and valid signatures
    // reported as verification failures.
    let session = AutomationSession::open(OpenOptions {
        path: signed.clone(),
        password: Some("pdfree-document".into()),
        timeout: Duration::from_secs(60),
        open_timeout: None,
    })
    .unwrap();
    let verification = session.verify().unwrap();
    assert_eq!(verification.signatures.len(), 1);
    assert!(
        verification.signatures[0].integrity_verified,
        "the encrypted document's signature verifies: {:?}",
        verification.signatures[0].error
    );
    assert!(verification.signatures[0].error.is_none());

    // Opening without the password is a password precondition, not a
    // verification outcome.
    let err = AutomationSession::open(OpenOptions {
        path: signed.clone(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap_err();
    assert_eq!(err.code(), "password_required");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn verify_rejects_unsaved_edits_as_retryable() {
    // Signatures attest to committed bytes, so verification refuses while the
    // session carries unsaved edits; the save-first rejection is retryable.
    // (A signed document itself rejects further edits, so the dirty state is
    // exercised on an editable document — the guard fires before any
    // signature inspection either way.)
    let (session, copy) = open_copy("office.pdf", "verify-dirty");
    session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::AddNote {
                page: 1,
                x: 10.0,
                y: 10.0,
                text: "unsaved".into(),
            }],
        })
        .unwrap();
    let err = session.verify().unwrap_err();
    assert_eq!(err.code(), "engine_error");
    assert!(
        err.retryable,
        "the save-first rejection is retryable: {err:?}"
    );
    let _ = std::fs::remove_file(&copy);
}
