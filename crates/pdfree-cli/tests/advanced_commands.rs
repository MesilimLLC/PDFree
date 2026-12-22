//! Detection, signing, verification, printing and cache maintenance.

mod common;

use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const CERTIFICATE_VARIABLE: &str = "PDFREE_CLI_TEST_CERTIFICATE_PASSWORD";
const CERTIFICATE_PASSWORD: &str = "sentinel-cert-password";

fn ocr_available() -> bool {
    std::env::var_os("PDFREE_OCR_DIR").is_some()
}

#[test]
fn detection_needs_exactly_one_scope_and_a_packaged_language() {
    let directory = TempDir::new();
    let output = directory.join("detected.pdf");
    let base = [
        "detect-forms",
        "tests/corpus/flat-form.pdf",
        "--output",
        text(&output),
    ];
    for extra in [
        vec![],
        vec!["--pages", "1", "--document"],
        vec!["--document", "--language", "klingon"],
        vec!["--pages", "9999"],
    ] {
        let arguments: Vec<_> = base.iter().copied().chain(extra).collect();
        let report = cli(&arguments).report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{arguments:?}");
    }
    assert!(directory.names().is_empty());
}

#[test]
fn detection_only_installs_fields_when_confirmed() {
    if !ocr_available() {
        eprintln!("PDFREE_OCR_DIR unset; skipping detection test");
        return;
    }
    let directory = TempDir::new();
    let detect = |name: &str, confirm: bool| -> (Value, PathBuf) {
        let output = directory.join(name);
        let mut arguments = vec![
            "detect-forms",
            "tests/corpus/flat-form.pdf",
            "--pages",
            "1",
            "--output",
            text(&output),
        ];
        if confirm {
            arguments.push("--confirm");
        }
        (cli(&arguments).report(0), output)
    };
    let field_count = |path: &Path| {
        cli(&["forms", text(path)]).report(0)["result"]["fields"]
            .as_array()
            .unwrap()
            .len()
    };

    let (preview, output) = detect("preview.pdf", false);
    let result = &preview["result"];
    assert_eq!(result["installed"], false);
    assert_eq!(result["revision"], 0);
    assert_eq!(result["language"], "eng");
    assert_eq!(result["cached_pages"], 0);
    assert_eq!(result["processed_pages"], json!([1]));
    let candidates = result["candidates"].as_array().unwrap().len();
    assert!(candidates > 0);
    assert_eq!(field_count(&output), 0);

    let (installed, output) = detect("installed.pdf", true);
    assert_eq!(installed["result"]["installed"], true);
    assert_eq!(field_count(&output), candidates);
}

#[test]
fn signing_arguments_are_checked_before_the_document_is_opened() {
    let directory = TempDir::new();
    let certificate = directory.join("certificate.p12");
    std::fs::write(&certificate, b"not a certificate").unwrap();
    let output = directory.join("signed.pdf");
    let missing = directory.join("missing.p12");
    let wrong_type = directory.join("certificate.pem");
    std::fs::write(&wrong_type, b"not a certificate").unwrap();
    // The document does not exist, so reaching it would change the message.
    for (field, certificate, expected) in [
        ("not-a-field", &certificate, "field_id"),
        ("1:5:6", &missing, "certificate"),
        ("1:5:6", &wrong_type, "PKCS#12"),
    ] {
        let run = cli(&[
            "sign",
            "tests/corpus/no-such-file.pdf",
            "--field-id",
            field,
            "--certificate",
            text(certificate),
            "--certificate-password-env",
            CERTIFICATE_VARIABLE,
            "--output",
            text(&output),
        ])
        .env(CERTIFICATE_VARIABLE, CERTIFICATE_PASSWORD)
        .output();
        assert_eq!(run.status.code(), Some(2));
        let report = envelope(&run);
        assert_eq!(report["error"]["code"], "invalid_input");
        let message = report["error"]["message"].as_str().unwrap();
        assert!(message.contains(expected), "{message}");
        assert_absent(&run, CERTIFICATE_PASSWORD);
    }

    let report = cli(&[
        "sign",
        "tests/corpus/blank.pdf",
        "--field-id",
        "1:5:6",
        "--certificate",
        text(&certificate),
        "--certificate-password-env",
        CERTIFICATE_VARIABLE,
        "--output",
        text(&output),
    ])
    .env_remove(CERTIFICATE_VARIABLE)
    .report(2);
    let error = report["error"].to_string();
    assert!(error.contains("is not set"), "{error}");
    assert!(!error.contains(CERTIFICATE_VARIABLE), "{error}");
    assert!(!output.exists());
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

/// A throwaway self-signed certificate that never leaves the temporary folder.
fn certificate(directory: &TempDir) -> PathBuf {
    let key = directory.join("key.pem");
    let certificate = directory.join("cert.pem");
    let bundle = directory.join("test.pfx");
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-keyout",
        text(&key),
        "-out",
        text(&certificate),
        "-days",
        "2",
        "-nodes",
        "-subj",
        "/CN=PDFree CLI Test Signer",
    ]);
    openssl(&[
        "pkcs12",
        "-export",
        "-inkey",
        text(&key),
        "-in",
        text(&certificate),
        "-out",
        text(&bundle),
        "-passout",
        &format!("pass:{CERTIFICATE_PASSWORD}"),
        "-keypbe",
        "AES-256-CBC",
        "-certpbe",
        "AES-256-CBC",
        "-macalg",
        "sha256",
    ]);
    bundle
}

#[test]
fn sign_and_verify_roundtrip_without_leaking_the_certificate_password() {
    let directory = TempDir::new();
    let certificate = certificate(&directory);
    let signable = directory.join("signable.pdf");
    let batch = json!({
        "schema_version": 1,
        "operations": [{"type": "create_field", "spec": {
            "page": 1,
            "name": "approval",
            "kind": "digital_signature",
            "rect": {"left": 40.0, "top": 40.0, "right": 260.0, "bottom": 80.0},
            "label": null,
            "required": false,
            "read_only": false,
            "options": [],
            "group": "",
            "review": false,
            "date_format": "YYYY-MM-DD",
            "number_format": "1,234.56",
            "currency": ""
        }}]
    });
    cli(&[
        "edit",
        "tests/corpus/blank.pdf",
        "--ops",
        "-",
        "--output",
        text(&signable),
    ])
    .stdin(batch.to_string())
    .report(0);
    let forms = cli(&["forms", text(&signable)]).report(0);
    let field = forms["result"]["fields"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let sign = |output: &Path, password: &str| {
        let run = cli(&[
            "sign",
            text(&signable),
            "--field-id",
            &field,
            "--certificate",
            text(&certificate),
            "--certificate-password-env",
            CERTIFICATE_VARIABLE,
            "--output",
            text(output),
        ])
        .env(CERTIFICATE_VARIABLE, password)
        .output();
        assert_absent(&run, password);
        run
    };

    let rejected = directory.join("rejected.pdf");
    let run = sign(&rejected, "sentinel-WRONG-password");
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(envelope(&run)["error"]["code"], "engine_error");
    assert!(!rejected.exists());

    let signed = directory.join("signed.pdf");
    let run = sign(&signed, CERTIFICATE_PASSWORD);
    let report = envelope(&run);
    assert_eq!(run.status.code(), Some(0), "{report:#}");
    assert_eq!(report["result"]["integrity_verified"], true);
    assert_eq!(report["result"]["field_id"], field);

    let verified = cli(&["verify", text(&signed)]).report(0);
    assert_eq!(verified["result"]["document_signed"], true);
    assert_eq!(
        verified["result"]["signatures"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn verify_reports_an_unsigned_document() {
    let report = cli(&["verify", "tests/corpus/office.pdf"]).report(0);
    assert_eq!(report["result"]["document_signed"], false);
    assert_eq!(report["result"]["signatures"], json!([]));
}

/// Only rejected input is tested: a valid document would reach a real printer.
#[test]
fn print_rejects_a_missing_document() {
    let report = cli(&["print", "tests/corpus/no-such-file.pdf"]).report(2);
    assert_eq!(report["command"], "print");
    assert_eq!(report["error"]["code"], "invalid_input");
}

#[test]
fn clear_cache_removes_only_detection_files() {
    let root = TempDir::new();
    let app = if cfg!(windows) { "PDFree" } else { "pdfree" };
    let cache = root.join(app).join("detection-cache");
    let clear = || {
        cli(&["clear-cache"])
            .env("LOCALAPPDATA", root.path())
            .env("XDG_CACHE_HOME", root.path())
            .report(0)
    };

    assert_eq!(clear()["result"]["files"], 0);

    std::fs::create_dir_all(&cache).unwrap();
    let cached = cache.join("pdfree-detection-v1-test.bin");
    let unrelated = cache.join("notes.txt");
    std::fs::write(&cached, b"12345").unwrap();
    std::fs::write(&unrelated, b"keep").unwrap();
    let report = clear();
    assert_eq!(report["result"]["files"], 1);
    assert_eq!(report["result"]["bytes"], 5);
    assert_eq!(report["result"]["directory"], text(&cache));
    assert!(!cached.exists());
    assert!(unrelated.exists());
}
