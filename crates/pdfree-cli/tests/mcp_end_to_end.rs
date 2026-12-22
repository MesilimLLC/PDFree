//! Whole sessions, as an agent would run them.

mod common;

use common::mcp::{mcp, mcp_with_tasks};
use common::{TempDir, cli, fixture, same_file, text};
use serde_json::{Value, json};
use std::path::Path;

fn note(text: &str) -> Value {
    json!({
        "schema_version": 1,
        "operations": [{"type": "add_note", "page": 1, "x": 72.0, "y": 72.0, "text": text}],
    })
}

#[test]
fn representative_mcp_agent_workflow_is_session_based() {
    let directory = TempDir::new();
    let source = directory.copy("office.pdf");
    let original = std::fs::read(&source).unwrap();
    let output = directory.join("reviewed.pdf");
    let mut client = mcp(&[]);

    let opened = client.ok("pdfree_open", json!({"path": source}));
    let document = opened["document"].clone();
    let text_result = client.ok("pdfree_text", json!({"document": document, "pages": "1"}));
    assert!(!text_result["pages"][0]["text"].as_str().unwrap().is_empty());
    let edited = client.ok(
        "pdfree_apply_ops",
        json!({"document": document, "batch": note("reviewed")}),
    );
    assert_eq!(edited["dirty"], true);
    // Nothing reaches the disk before it is asked for.
    assert_eq!(directory.names(), ["office.pdf"]);
    let saved = client.ok(
        "pdfree_save_as",
        json!({"document": document, "output": output}),
    );
    assert!(same_file(&saved["output"], &output));
    client.ok("pdfree_close", json!({"document": document}));
    assert_eq!(client.finish().code, Some(0));

    assert_eq!(std::fs::read(&source).unwrap(), original);
    let saved = Path::new(saved["output"].as_str().unwrap());
    let report = cli(&["annotations", text(saved), "--pages", "1"]).report(0);
    assert_eq!(
        report["result"]["pages"][0]["annotations"][0]["text"],
        "reviewed"
    );
}

#[test]
fn multi_document_operations_are_isolated() {
    let mut client = mcp(&[]);
    // The same file twice: even then the sessions share nothing.
    let first = json!(client.open(&fixture("office.pdf")));
    let second = json!(client.open(&fixture("office.pdf")));
    let state = |client: &mut common::mcp::Mcp| {
        (
            client.ok("pdfree_info", json!({"document": second})),
            client.ok("pdfree_annotations", json!({"document": second})),
        )
    };
    let before = state(&mut client);
    client.ok(
        "pdfree_apply_ops",
        json!({"document": first, "batch": note("only here")}),
    );
    assert_eq!(state(&mut client), before);
    client.ok("pdfree_close", json!({"document": first}));
    assert_eq!(state(&mut client), before);
}

#[test]
fn server_shutdown_cancels_all_sessions() {
    let directory = TempDir::new();
    let output = directory.join("never.pdf");
    let pages = "1-1000";
    // An ordinary call and a task are both still running when the client goes.
    for mut client in [mcp(&[]), mcp_with_tasks(&[])] {
        let document = client.open(&fixture("thousand.pdf"));
        client.open(&fixture("office.pdf"));
        for _ in 0..20 {
            client.start_call("pdfree_text", json!({"document": document, "pages": pages}));
        }
        client.start_call(
            "pdfree_save_as",
            json!({"document": document, "output": output}),
        );
        // `finish` fails the test if the process does not end by itself.
        let exit = client.finish();
        assert_eq!(exit.code, Some(0));
        assert_eq!(exit.stderr, "");
        // Whether the save came first is a race, but a file is never partial.
        if output.exists() {
            cli(&["info", text(&output)]).report(0);
            std::fs::remove_file(&output).unwrap();
        }
        assert!(directory.names().is_empty(), "{:?}", directory.names());
    }
}
