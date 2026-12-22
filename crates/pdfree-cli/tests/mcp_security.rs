//! Secrets, bad input, and staying responsive after both.

mod common;

use common::fixture;
use common::mcp::{Mcp, mcp};
use serde_json::json;

const PASSWORD_VARIABLE: &str = "PDFREE_MCP_TEST_PASSWORD";
/// The published password of the synthetic encrypted.pdf.
const FIXTURE_PASSWORD: &str = "pdfree-test";

/// A server whose environment holds `password`.
fn server(password: &str) -> Mcp {
    Mcp::start(&[], &[(PASSWORD_VARIABLE, password)], json!({}))
}

#[test]
fn secret_values_never_appear_in_json_rpc_errors_or_tool_results() {
    let encrypted = fixture("encrypted.pdf");
    let mut client = server("sentinel-WRONG-password");
    let error = client.err("pdfree_open", json!({"path": encrypted}));
    assert_eq!(error["data"]["code"], "password_required");
    let error = client.err(
        "pdfree_open",
        json!({"path": encrypted, "password_env": PASSWORD_VARIABLE}),
    );
    assert_eq!(error["data"]["code"], "password_rejected");

    // Mistakes an agent can make with a real password in hand. The
    // underscore variant is identifier-shaped, so it passes name validation
    // and reaches the lookup — the error for a variable that is not set must
    // not repeat the name either, since the name may be the password.
    for arguments in [
        json!({"path": encrypted, "password": "sentinel-open-password"}),
        json!({"path": encrypted, "password_env": "sentinel-open-password"}),
        json!({"path": encrypted, "password_env": "sentinel_open_password"}),
        json!({"path": encrypted, "password_env": ["sentinel-open-password"]}),
        json!({"sentinel-open-password": true}),
    ] {
        let error = client.err("pdfree_open", arguments);
        assert_eq!(error["data"]["code"], "invalid_input");
    }
    let exit = client.finish();
    assert_eq!(exit.code, Some(0));
    exit.assert_absent("sentinel-WRONG-password");
    exit.assert_absent("sentinel-open-password");
    exit.assert_absent("sentinel_open_password");
}

#[test]
fn a_correct_password_opens_the_document_without_appearing_anywhere() {
    let mut client = server(FIXTURE_PASSWORD);
    let opened = client.ok(
        "pdfree_open",
        json!({"path": fixture("encrypted.pdf"), "password_env": PASSWORD_VARIABLE}),
    );
    client.ok("pdfree_info", json!({"document": opened["document"]}));
    client.finish().assert_absent(FIXTURE_PASSWORD);
}

#[test]
fn malformed_and_unknown_tool_calls_are_json_rpc_errors_without_crash() {
    let mut client = mcp(&[]);
    for (tool, arguments, code) in [
        ("pdfree_no_such_tool", json!({}), "invalid_input"),
        ("pdfree_info", json!({}), "invalid_input"),
        ("pdfree_info", json!({"document": 7}), "invalid_input"),
        (
            "pdfree_info",
            json!({"document": "doc-1", "x": 1}),
            "invalid_input",
        ),
        ("pdfree_info", json!({"document": "doc-1"}), "not_found"),
        ("pdfree_capabilities", json!({"x": 1}), "invalid_input"),
    ] {
        let error = client.err(tool, arguments);
        assert_eq!(error["data"]["code"], code, "{tool}");
    }
    // Not JSON, not a request, and a request with the wrong shape.
    client.send("this is not json");
    client.send("[]");
    client.send(r#"{"jsonrpc": "2.0", "id": 900, "method": "tools/call", "params": 5}"#);
    let id = client.request("no/such/method", json!({}));
    assert!(client.response(id)["error"].is_object());

    let id = client.request("ping", json!({}));
    assert!(client.response(id)["result"].is_object());
    assert!(!client.tool_names().is_empty());
    client.open(&fixture("office.pdf"));
    assert_eq!(client.finish().code, Some(0));
}
