//! Starting, listing and stopping the MCP server.

mod common;

use common::cli;
use common::mcp::{EVERY_PERMISSION, Mcp, mcp};
use serde_json::json;

#[test]
fn mcp_server_initializes_and_lists_expected_tools_over_stdio() {
    let mut client = mcp(&["--read-only"]);
    assert_eq!(client.server["serverInfo"]["name"], "pdfree");
    assert_eq!(
        client.server["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(client.server["capabilities"]["tools"].is_object());

    let names = client.tool_names();
    for expected in ["pdfree_open", "pdfree_info", "pdfree_text"] {
        assert!(names.iter().any(|name| name == expected), "{names:?}");
    }
    for absent in [
        "pdfree_render_page",
        "pdfree_save",
        "pdfree_sign",
        "pdfree_print",
    ] {
        assert!(!names.iter().any(|name| name == absent), "{names:?}");
    }
}

#[test]
fn every_tool_is_described_closed_world_and_returns_an_object() {
    // The default policy only advertises ungated tools, so the same checks
    // run again with every permission: a gated tool that lost its schema or
    // annotations would otherwise pass this suite unnoticed.
    for flags in [&[][..], &EVERY_PERMISSION[..]] {
        for tool in mcp(flags).tools() {
            let name = tool["name"].as_str().unwrap();
            assert!(
                name.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
                "{name}"
            );
            assert!(!tool["description"].as_str().unwrap().is_empty(), "{name}");
            assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
            assert!(tool["inputSchema"]["properties"].is_object(), "{name}");
            assert_eq!(tool["outputSchema"]["type"], "object", "{name}");
            assert_eq!(tool["annotations"]["openWorldHint"], false, "{name}");
            assert!(tool["annotations"]["readOnlyHint"].is_boolean(), "{name}");
        }
    }
}

#[test]
fn destructive_annotations_match_what_the_tools_actually_do() {
    // A client uses these hints to decide whether a call needs confirmation,
    // so they are pinned exactly rather than only checked for presence.
    let mut client = mcp(&EVERY_PERMISSION);
    let tools = client.tools();
    let annotations = |name: &str| {
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not advertised"));
        (
            tool["annotations"]["readOnlyHint"].as_bool().unwrap(),
            tool["annotations"]["destructiveHint"].as_bool().unwrap(),
        )
    };
    // (read_only, destructive) — save and rename replace the file itself,
    // clear_cache deletes cached files; sign, print and save_as only ever
    // create something new. Read-only tools omit destructiveHint entirely,
    // so they are covered by the shape assertions above instead.
    for (tool, expected) in [
        ("pdfree_save", (false, true)),
        ("pdfree_rename", (false, true)),
        ("pdfree_clear_cache", (false, true)),
        ("pdfree_sign", (false, false)),
        ("pdfree_print", (false, false)),
        ("pdfree_save_as", (false, false)),
    ] {
        assert_eq!(annotations(tool), expected, "{tool}");
    }
    client.finish();
}

/// The client harness rejects any stdout line that is not a protocol frame, so
/// this covers startup, a failed call and shutdown.
#[test]
fn stdio_stdout_contains_only_mcp_json_frames() {
    let mut client = mcp(&[]);
    client.tool_names();
    client.err("pdfree_info", json!({"document": "doc-9"}));
    let exit = client.finish();
    assert_eq!(exit.code, Some(0));
    assert_eq!(exit.stdout.lines().count(), 3, "{}", exit.stdout);
    assert_eq!(exit.stderr, "");
}

#[test]
fn a_client_that_leaves_without_a_handshake_ends_the_server() {
    let exit = Mcp::connect(&[], &[]).finish();
    assert_eq!(exit.code, Some(0));
    assert_eq!(exit.stdout, "");
}

#[test]
fn max_docs_is_bounded() {
    for value in ["0", "17", "many"] {
        let report = cli(&["mcp", "--max-docs", value]).report(2);
        assert_eq!(report["command"], "mcp");
        assert_eq!(report["error"]["code"], "invalid_input");
    }
    let capabilities = mcp(&["--max-docs", "1"]).ok("pdfree_capabilities", json!({}));
    assert_eq!(capabilities["max_docs"], 1);
}

#[test]
fn read_only_cannot_be_combined_with_a_permission() {
    for flag in [
        "--allow-in-place-save",
        "--allow-rename",
        "--allow-signing",
        "--allow-print",
    ] {
        let report = cli(&["mcp", "--read-only", flag]).report(2);
        let message = report["error"]["message"].as_str().unwrap();
        assert!(message.contains("--read-only"), "{message}");
        assert!(message.contains(flag), "{message}");
    }
}
