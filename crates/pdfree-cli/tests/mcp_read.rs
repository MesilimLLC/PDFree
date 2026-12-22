//! Document handles and the read tools.

mod common;

use common::mcp::mcp;
use common::{TempDir, fixture, same_file};
use serde_json::json;

#[test]
fn open_info_query_and_close_roundtrip_are_structured() {
    let mut client = mcp(&["--read-only"]);
    let opened = client.ok("pdfree_open", json!({"path": fixture("office.pdf")}));
    assert_eq!(opened["document"], "doc-1");
    assert_eq!(opened["revision"], 0);
    assert!(opened["pages"].as_u64().unwrap() > 0);
    assert!(same_file(&opened["path"], &fixture("office.pdf")));

    let document = json!({"document": "doc-1"});
    let info = client.ok("pdfree_info", document.clone());
    assert_eq!(info["pages"], opened["pages"]);
    let text = client.ok("pdfree_text", json!({"document": "doc-1", "pages": "1"}));
    assert_eq!(text["pages"][0]["page"], 1);
    assert!(!text["pages"][0]["text"].as_str().unwrap().is_empty());
    for tool in [
        "pdfree_outlines",
        "pdfree_links",
        "pdfree_annotations",
        "pdfree_forms",
    ] {
        client.ok(tool, document.clone());
    }

    let closed = client.ok("pdfree_close", document.clone());
    assert_eq!(closed["closed"], true);
    for tool in ["pdfree_info", "pdfree_close"] {
        let error = client.err(tool, document.clone());
        assert_eq!(error["data"]["code"], "not_found");
    }
}

#[test]
fn search_uses_the_document_and_checks_its_limits() {
    let mut client = mcp(&["--read-only"]);
    let document = client.open(&fixture("office.pdf"));
    let text = client.ok("pdfree_text", json!({"document": document, "pages": "1"}));
    let word = text["pages"][0]["text"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .find(|word| word.len() > 3 && word.chars().all(char::is_alphanumeric))
        .unwrap()
        .to_owned();
    let found = client.ok(
        "pdfree_search",
        json!({"document": document, "query": word, "max_hits": 1}),
    );
    assert_eq!(found["hits"].as_array().unwrap().len(), 1);
    let error = client.err(
        "pdfree_search",
        json!({"document": document, "query": word, "max_hits": 0}),
    );
    assert_eq!(error["data"]["code"], "invalid_input");
}

#[test]
fn relative_input_paths_are_rejected_as_invalid_params() {
    let mut client = mcp(&[]);
    let error = client.err("pdfree_open", json!({"path": "tests/corpus/office.pdf"}));
    assert_eq!(error["code"], -32602);
    assert_eq!(error["data"]["code"], "invalid_input");
}

#[test]
fn open_handle_cap_is_enforced_without_reusing_handles() {
    let mut client = mcp(&["--max-docs", "1"]);
    let office = json!({"path": fixture("office.pdf")});
    assert_eq!(client.open(&fixture("office.pdf")), "doc-1");
    let error = client.err("pdfree_open", office.clone());
    assert_eq!(error["data"]["code"], "limit_exceeded");
    client.ok("pdfree_close", json!({"document": "doc-1"}));
    // A failed open gives its place back.
    client.err("pdfree_open", json!({"path": fixture("missing.pdf")}));
    assert_eq!(client.ok("pdfree_open", office)["document"], "doc-2");
}

#[test]
fn blocking_query_does_not_starve_server() {
    let mut client = mcp(&["--read-only"]);
    let large = client.open(&fixture("thousand.pdf"));
    let small = client.open(&fixture("office.pdf"));
    // More simultaneous work than the runtime has threads. The searches of one
    // document run one after another, so the last one ends well after a
    // request on another document can.
    let searches: Vec<_> = (0..8)
        .map(|_| {
            client.start_call(
                "pdfree_search",
                json!({"document": large, "query": "no page contains this"}),
            )
        })
        .collect();
    let info = client.start_call("pdfree_info", json!({"document": small}));
    for id in searches {
        let response = client.response(id);
        assert_eq!(
            response["result"]["structuredContent"]["scanned_pages"], 1000,
            "{response:#}"
        );
    }
    client.response(info);
    let last = client.transcript.last().unwrap();
    assert_ne!(last["id"], info, "info waited for every search");
}

#[test]
fn render_page_requires_absolute_output_and_writes_png() {
    let directory = TempDir::new();
    let output = directory.join("page.png");
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    let render = |output: &std::path::Path| {
        json!({
            "document": document, "page": 1, "scale": 1.0, "rotation": 90, "output": output,
        })
    };
    let error = client.err("pdfree_render_page", render("page.png".as_ref()));
    assert_eq!(error["data"]["code"], "invalid_input");

    let result = client.ok("pdfree_render_page", render(&output));
    assert!(result["width"].as_u64().unwrap() > 0);
    assert!(result["height"].as_u64().unwrap() > 0);
    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let error = client.err("pdfree_render_page", render(&output));
    assert_eq!(error["data"]["code"], "output_exists");
    assert_eq!(std::fs::read(&output).unwrap(), bytes);

    // A rotation outside the quarter turns is a bad argument, not an engine
    // failure, and renders nothing.
    let mut invalid = render(&directory.join("never.png"));
    invalid["rotation"] = json!(45);
    let error = client.err("pdfree_render_page", invalid);
    assert_eq!(error["data"]["code"], "invalid_input");
    assert_eq!(error["code"], -32602);
    assert!(!directory.join("never.png").exists());
}
