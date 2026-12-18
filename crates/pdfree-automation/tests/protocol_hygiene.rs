//! Protocol hygiene tests: secrets never leak into serialized output,
//! timeouts are bounded without panics, and public JSON never exposes
//! internal zero-based page numbering.

use pdfree_automation::{AutomationSession, DetectScope, OpenOptions};
use pdfree_protocol::{EditOp, OP_SCHEMA_VERSION, OpBatch};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}

/// Recursively collect every string value and object key in a JSON tree.
fn collect_strings(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => out.push(text.clone()),
        serde_json::Value::Array(items) => {
            for item in items {
                collect_strings(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                out.push(key.clone());
                collect_strings(item, out);
            }
        }
        _ => {}
    }
}

fn assert_no_sentinel(value: &serde_json::Value, sentinel: &str) {
    let mut strings = Vec::new();
    collect_strings(value, &mut strings);
    for text in &strings {
        assert!(
            !text.contains(sentinel),
            "sentinel {sentinel:?} leaked into serialized output: {text}"
        );
    }
}

#[test]
fn serialized_errors_never_contain_secret_values() {
    // The open password sentinel: a wrong password produces a structured error.
    let err = AutomationSession::open(OpenOptions {
        path: fixture("encrypted.pdf"),
        password: Some("sentinel-open-password".into()),
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap_err();
    let json = serde_json::to_value(&err).unwrap();
    assert_no_sentinel(&json, "sentinel-open-password");
    assert!(
        !err.to_string().contains("sentinel-open-password"),
        "Display output carries no secret"
    );
}

#[test]
fn certificate_password_never_appears_in_signing_rejections() {
    let copy = std::env::temp_dir().join(format!(
        "pdfree-hygiene-{}-interactive-merge.pdf",
        std::process::id()
    ));
    std::fs::copy(fixture("interactive-merge.pdf"), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy.clone(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap();
    let output =
        std::env::temp_dir().join(format!("pdfree-hygiene-out-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&output);

    // A nonexistent certificate fails input validation after the password is
    // already in hand; the error must not carry it.
    let missing_cert = std::env::temp_dir().join("pdfree-no-such-certificate.pfx");
    let err = session
        .sign(
            "1:1:1",
            &missing_cert,
            pdf_engine::SecretPassword::new("sentinel-cert-password".into()),
            &output,
        )
        .unwrap_err();
    assert_no_sentinel(
        &serde_json::to_value(&err).unwrap(),
        "sentinel-cert-password",
    );
    assert!(!err.to_string().contains("sentinel-cert-password"));
    let _ = std::fs::remove_file(&copy);
}

#[test]
fn timeouts_are_bounded_and_do_not_panic() {
    // A nanosecond operation timeout makes the deadline deterministic in the
    // strict sense: it has always already expired when the wait loop first
    // checks it, so the outcome cannot depend on engine speed, scheduling,
    // cache state, or whether a terminal event is already queued. The open
    // handshake gets its own generous timeout so the test never depends on
    // open latency either.
    let session = AutomationSession::open(OpenOptions {
        path: fixture("scan.pdf"),
        password: None,
        timeout: Duration::from_nanos(1),
        open_timeout: Some(Duration::from_secs(20)),
    })
    .unwrap();
    let output =
        std::env::temp_dir().join(format!("pdfree-hygiene-timeout-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&output);
    let started = Instant::now();
    let result = session.detect_forms(DetectScope::Pages(vec![1]), false, "eng", &output);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(30),
        "bounded wait must not hang: {elapsed:?}"
    );
    let err = result.unwrap_err();
    assert_eq!(
        err.code(),
        "timeout",
        "a deadline no round-trip can meet is always a timeout: {}",
        err.code()
    );
    assert!(!err.retryable, "outcome-unknown errors are never retryable");
    // A timeout poisons the session: the outcome cannot be known.
    assert_eq!(session.info().unwrap_err().code(), "stale_revision");
    let _ = std::fs::remove_file(&output);
}

#[test]
fn public_result_json_has_no_internal_zero_based_page_fields() {
    let copy =
        std::env::temp_dir().join(format!("pdfree-hygiene-{}-office.pdf", std::process::id()));
    std::fs::copy(fixture("office.pdf"), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy.clone(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap();
    let mutation = session
        .apply_ops(&OpBatch {
            schema_version: OP_SCHEMA_VERSION,
            operations: vec![EditOp::AddNote {
                page: 1,
                x: 50.0,
                y: 50.0,
                text: "hygiene note".into(),
            }],
        })
        .unwrap();

    let samples = vec![
        serde_json::to_value(session.info().unwrap()).unwrap(),
        serde_json::to_value(session.text(&[1]).unwrap()).unwrap(),
        serde_json::to_value(session.search("PDFree", 10).unwrap()).unwrap(),
        serde_json::to_value(session.outlines().unwrap()).unwrap(),
        serde_json::to_value(session.links(Some(&[1])).unwrap()).unwrap(),
        serde_json::to_value(session.annotations(Some(&[1])).unwrap()).unwrap(),
        serde_json::to_value(session.forms().unwrap()).unwrap(),
        serde_json::to_value(mutation).unwrap(),
    ];
    for sample in &samples {
        let mut strings = Vec::new();
        collect_strings(sample, &mut strings);
        for key in strings.iter().filter(|s| s.contains("page")) {
            assert!(
                !key.contains("page_index") && !key.contains("zero_based"),
                "internal zero-based naming leaked into public JSON: {key}"
            );
        }
    }

    // Every `page` integer in the serialized shapes is 1-based.
    fn check_pages(value: &serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, item) in map {
                    if key == "page"
                        && let Some(page) = item.as_u64()
                    {
                        assert!(page >= 1, "page fields are 1-based, got {page}");
                    }
                    check_pages(item);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    check_pages(item);
                }
            }
            _ => {}
        }
    }
    for sample in &samples {
        check_pages(sample);
    }
    let _ = std::fs::remove_file(&copy);
}
