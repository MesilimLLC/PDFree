//! The tasks extension, cancellation, and the detection, signing and printing
//! tools.

mod common;

use common::mcp::{Mcp, PATIENCE, mcp, mcp_with_tasks};
use common::{
    CERTIFICATE_PASSWORD, CERTIFICATE_VARIABLE, TempDir, certificate, fixture, ocr_available,
    same_file, signable, text,
};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

#[test]
fn client_without_task_capability_gets_normal_tool_result() {
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    let response = client.call(
        "pdfree_search",
        json!({"document": document, "query": "page"}),
    );
    assert!(response["result"]["taskId"].is_null(), "{response:#}");
    assert!(response["result"]["structuredContent"]["hits"].is_array());
}

#[test]
fn task_capable_client_receives_pollable_terminal_task() {
    let mut client = mcp_with_tasks(&[]);
    let document = client.open(&fixture("office.pdf"));
    let arguments = json!({"document": document, "query": "page", "max_hits": 5});
    let task = client.start_task("pdfree_search", arguments.clone());
    let finished = client.finish_task(&task);
    assert_eq!(finished["status"], "completed", "{finished:#}");
    assert_eq!(finished["result"]["isError"], false);

    let mut plain = mcp(&[]);
    plain.open(&fixture("office.pdf"));
    assert_eq!(
        finished["result"]["structuredContent"],
        plain.ok("pdfree_search", arguments)
    );
    // Quick tools answer directly for every client.
    client.ok("pdfree_verify", json!({"document": document}));
}

#[test]
fn failed_tasks_carry_the_same_error_as_a_call() {
    let arguments = json!({"document": "doc-1", "pages": "9999"});
    let mut client = mcp_with_tasks(&[]);
    client.open(&fixture("office.pdf"));
    let task = client.start_task("pdfree_text", arguments.clone());
    let finished = client.finish_task(&task);
    assert_eq!(finished["status"], "failed", "{finished:#}");

    let mut plain = mcp(&[]);
    plain.open(&fixture("office.pdf"));
    assert_eq!(finished["error"], plain.err("pdfree_text", arguments));
}

#[test]
fn unknown_tasks_are_rejected() {
    let mut client = mcp_with_tasks(&[]);
    for method in ["tasks/get", "tasks/cancel"] {
        let id = client.request(method, json!({"taskId": "no-such-task"}));
        let error = client.response(id)["error"].clone();
        // The same shape as any other failure, with a message that does not
        // quote the submitted id back.
        assert_eq!(error["code"], -32000, "{method}: {error:#}");
        assert_eq!(error["data"]["code"], "not_found", "{method}: {error:#}");
        assert!(!error["message"].as_str().unwrap().contains("no-such-task"));
    }
}

#[test]
fn task_cancellation_is_cooperative_and_session_becomes_cancelled() {
    let directory = TempDir::new();
    let output = directory.join("never.pdf");
    let mut client = mcp_with_tasks(&["--max-docs", "2"]);
    let document = client.open(&fixture("thousand.pdf"));
    let other = client.open(&fixture("office.pdf"));
    // The save waits for the extraction, so the cancel reaches it before it
    // can publish anything.
    let reading = client.start_task(
        "pdfree_text",
        json!({"document": document, "pages": "1-1000"}),
    );
    let saving = client.start_task(
        "pdfree_save_as",
        json!({"document": document, "output": output}),
    );
    let id = client.request("tasks/cancel", json!({"taskId": saving}));
    assert!(client.response(id)["error"].is_null());

    let saved = client.finish_task(&saving);
    assert_eq!(saved["status"], "cancelled", "{saved:#}");
    // Both used the same document, but only one was asked to stop.
    let read = client.finish_task(&reading);
    assert_eq!(read["status"], "failed", "{read:#}");
    assert_eq!(read["error"]["data"]["code"], "cancelled");
    assert!(!output.exists());

    let error = client.err("pdfree_info", json!({"document": document}));
    assert_eq!(error["data"]["code"], "cancelled");
    client.ok("pdfree_info", json!({"document": other}));
    // The cancelled document no longer takes up one of the two places.
    client.open(&fixture("blank.pdf"));
    client.ok("pdfree_close", json!({"document": document}));
}

#[test]
fn published_output_survives_a_later_cancel() {
    let directory = TempDir::new();
    let output = directory.join("copy.pdf");
    let mut client = mcp_with_tasks(&[]);
    let document = client.open(&fixture("office.pdf"));
    let task = client.start_task(
        "pdfree_save_as",
        json!({"document": document, "output": output}),
    );
    client.finish_task(&task);
    let id = client.request("tasks/cancel", json!({"taskId": task}));
    client.response(id);
    let finished = client.finish_task(&task);
    assert_eq!(finished["status"], "completed");
    assert!(same_file(
        &finished["result"]["structuredContent"]["output"],
        &output
    ));
    client.ok("pdfree_info", json!({"document": document}));
}

#[test]
fn cancelling_an_ordinary_call_closes_its_document() {
    let mut client = mcp(&[]);
    let document = client.open(&fixture("thousand.pdf"));
    let id = client.start_and_cancel(
        "pdfree_text",
        json!({"document": document, "pages": "1-1000"}),
    );
    let started = Instant::now();
    // The notification has no answer. A call that overtakes it still succeeds.
    let error = loop {
        let response = client.call("pdfree_info", json!({"document": document}));
        if response["error"].is_object() {
            break response["error"].clone();
        }
        let finished = client.transcript.iter().any(|frame| frame["id"] == id);
        assert!(!finished, "the call finished instead of being cancelled");
        assert!(started.elapsed() < PATIENCE, "the document stayed open");
    };
    assert_eq!(error["data"]["code"], "cancelled");
    client.ok("pdfree_close", json!({"document": document}));
}

#[test]
fn sensitive_sign_and_print_are_absent_without_flags() {
    for (flags, expected) in [
        (&[][..], &[][..]),
        (&["--allow-signing"], &["pdfree_sign"]),
        (&["--allow-print"], &["pdfree_print"]),
    ] {
        let mut names = mcp(flags).tool_names();
        names.retain(|name| ["pdfree_sign", "pdfree_print"].contains(&name.as_str()));
        assert_eq!(names, expected, "{flags:?}");
    }
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    for tool in ["pdfree_sign", "pdfree_print"] {
        let error = client.err(tool, json!({"document": document}));
        assert_eq!(error["data"]["code"], "invalid_input");
    }
}

#[test]
fn detection_checks_its_arguments_before_scanning() {
    let directory = TempDir::new();
    let output = directory.join("detected.pdf");
    let mut client = mcp(&[]);
    let document = client.open(&fixture("flat-form.pdf"));
    for change in [
        json!({"language": "klingon"}),
        json!({"pages": "9999"}),
        json!({"timeout_ms": 0}),
        json!({"timeout_ms": 3_600_001}),
        json!({"output": "relative.pdf"}),
    ] {
        let mut arguments = json!({"document": document, "output": output});
        arguments
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let error = client.err("pdfree_detect_forms", arguments);
        assert_eq!(error["data"]["code"], "invalid_input", "{change}");
    }
    assert!(directory.names().is_empty());
}

#[test]
fn detection_writes_a_new_file_and_only_installs_when_confirmed() {
    if !ocr_available() {
        eprintln!("PDFREE_OCR_DIR unset; skipping detection test");
        return;
    }
    let directory = TempDir::new();
    let mut client = mcp(&[]);
    for (name, confirm) in [("preview.pdf", false), ("installed.pdf", true)] {
        let document = client.open(&fixture("flat-form.pdf"));
        let output = directory.join(name);
        let result = client.ok(
            "pdfree_detect_forms",
            json!({"document": document, "pages": "1", "confirm": confirm, "output": output}),
        );
        assert_eq!(result["installed"], confirm);
        let candidates = result["candidates"].as_array().unwrap().len();
        assert!(candidates > 0);
        // The handle now refers to the new file.
        let info = client.ok("pdfree_info", json!({"document": document}));
        assert!(same_file(&info["path"], &output));
        let forms = client.ok("pdfree_forms", json!({"document": document}));
        assert_eq!(
            forms["fields"].as_array().unwrap().len(),
            if confirm { candidates } else { 0 }
        );
    }
}

/// A server whose environment holds `password`.
fn signing_server(password: &str) -> Mcp {
    Mcp::start(
        &["--allow-signing"],
        &[(CERTIFICATE_VARIABLE, password)],
        json!({}),
    )
}

#[test]
fn sign_and_verify_work_without_revealing_the_certificate_password() {
    let directory = TempDir::new();
    let certificate = certificate(&directory);
    let (unsigned, field) = signable(&directory);
    let sign = |document: &str, output: &Path| -> Value {
        json!({
            "document": document,
            "field_id": field,
            "certificate": certificate,
            "certificate_password_env": CERTIFICATE_VARIABLE,
            "output": output,
        })
    };

    let mut client = signing_server("sentinel-WRONG-password");
    let document = client.open(&unsigned);
    let rejected = directory.join("rejected.pdf");
    let error = client.err("pdfree_sign", sign(&document, &rejected));
    assert_eq!(error["data"]["code"], "engine_error");
    assert!(!rejected.exists());
    client.finish().assert_absent("sentinel-WRONG-password");

    let mut client = signing_server(CERTIFICATE_PASSWORD);
    let document = client.open(&unsigned);
    let signed = directory.join("signed.pdf");
    let result = client.ok("pdfree_sign", sign(&document, &signed));
    assert_eq!(result["integrity_verified"], true);
    let document = client.open(&signed);
    let verified = client.ok("pdfree_verify", json!({"document": document}));
    assert_eq!(verified["document_signed"], true);
    client.finish().assert_absent(CERTIFICATE_PASSWORD);
}

#[test]
fn signing_arguments_are_checked() {
    let directory = TempDir::new();
    let wrong_type = directory.join("certificate.pem");
    std::fs::write(&wrong_type, b"not a certificate").unwrap();
    let missing = directory.join("missing.p12");
    let mut client = signing_server(CERTIFICATE_PASSWORD);
    let document = client.open(&fixture("blank.pdf"));
    for (certificate, variable, expected) in [
        ("relative.p12", CERTIFICATE_VARIABLE, "absolute"),
        (text(&wrong_type), CERTIFICATE_VARIABLE, "PKCS#12"),
        (text(&missing), CERTIFICATE_VARIABLE, "unavailable"),
        (text(&missing), "PDFREE_TEST_UNSET_VARIABLE", "variable"),
    ] {
        let error = client.err(
            "pdfree_sign",
            json!({
                "document": document,
                "field_id": "1:5:6",
                "certificate": certificate,
                "certificate_password_env": variable,
                "output": directory.join("signed.pdf"),
            }),
        );
        assert_eq!(error["data"]["code"], "invalid_input");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(expected), "{message}");
    }
}
