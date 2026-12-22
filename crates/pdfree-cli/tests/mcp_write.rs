//! Editing, writing files, and the policy that limits both.

mod common;

use common::mcp::{Mcp, mcp};
use common::{TempDir, fixture, same_file};
use serde_json::{Value, json};

fn note(text: &str) -> Value {
    json!({"type": "add_note", "page": 1, "x": 72.0, "y": 72.0, "text": text})
}

fn apply(client: &mut Mcp, document: &str, operations: Value) -> Value {
    client.ok(
        "pdfree_apply_ops",
        json!({
            "document": document,
            "batch": {"schema_version": 1, "operations": operations},
        }),
    )
}

/// The texts of the notes on page 1.
fn notes(client: &mut Mcp, document: &str) -> Vec<String> {
    let result = client.ok(
        "pdfree_annotations",
        json!({"document": document, "pages": "1"}),
    );
    result["pages"][0]["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|annotation| annotation["text"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn apply_ops_undo_and_redo_share_cli_wire_format() {
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    let handle = json!({"document": document});
    let height = client.ok("pdfree_info", handle.clone())["first_page"]["height"].clone();

    let edited = apply(
        &mut client,
        &document,
        json!([note("first"), {"type": "rotate_pages", "pages": [1], "degrees": 90}]),
    );
    assert_eq!(edited["revision"], 1);
    assert_eq!(edited["dirty"], true);
    assert_eq!(edited["operation_count"], 2);
    assert_eq!(notes(&mut client, &document), ["first"]);
    let rotated = client.ok("pdfree_info", handle.clone())["first_page"]["width"].clone();
    assert_eq!(rotated, height);

    client.ok("pdfree_undo", handle.clone());
    assert!(notes(&mut client, &document).is_empty());
    let restored = client.ok("pdfree_info", handle.clone())["first_page"]["height"].clone();
    assert_eq!(restored, height);

    client.ok("pdfree_redo", handle);
    assert_eq!(notes(&mut client, &document), ["first"]);
}

#[test]
fn rejected_operations_name_their_position_and_change_nothing() {
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    for (operations, expected) in [
        (
            json!([note("x"), {"type": "add_note", "page": "sentinel text"}]),
            "operations[1]",
        ),
        (
            json!([{"type": "merge_pdf", "paths": ["relative.pdf"]}]),
            "absolute",
        ),
        (json!([]), "at least one"),
    ] {
        let error = client.err(
            "pdfree_apply_ops",
            json!({
                "document": document,
                "batch": {"schema_version": 1, "operations": operations},
            }),
        );
        assert_eq!(error["data"]["code"], "invalid_input");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains("sentinel"), "{message}");
    }
    let info = client.ok("pdfree_info", json!({"document": document}));
    assert_eq!(info["revision"], 0);
}

#[test]
fn output_tools_validate_absolute_collision_free_targets() {
    let directory = TempDir::new();
    let mut client = mcp(&[]);
    let document = client.open(&fixture("office.pdf"));
    let error = client.err(
        "pdfree_save_as",
        json!({"document": document, "output": "copy.pdf"}),
    );
    assert_eq!(error["data"]["code"], "invalid_input");

    let taken = directory.join("taken.pdf");
    std::fs::write(&taken, b"keep").unwrap();
    let error = client.err(
        "pdfree_extract",
        json!({"document": document, "pages": "1", "output": taken}),
    );
    assert_eq!(error["data"]["code"], "output_exists");
    assert_eq!(std::fs::read(&taken).unwrap(), b"keep");

    let part = directory.join("part.pdf");
    let extracted = client.ok(
        "pdfree_extract",
        json!({"document": document, "pages": "2-3", "output": part}),
    );
    assert!(same_file(&extracted["output"], &part));
    assert_eq!(extracted["diagnostics"][0]["code"], "not_secure_redaction");

    let split = json!({"document": document, "after_page": 1, "output_dir": directory.path()});
    let result = client.ok("pdfree_split", split.clone());
    let files = result["files"].as_array().unwrap();
    assert!(same_file(
        &files[0]["path"],
        &directory.join("office-part-1.pdf")
    ));
    assert!(same_file(
        &files[1]["path"],
        &directory.join("office-part-2.pdf")
    ));
    let error = client.err("pdfree_split", split);
    assert_eq!(error["data"]["code"], "output_exists");
}

#[test]
fn sensitive_save_and_rename_are_absent_by_default_and_present_with_exact_flags() {
    for (flags, expected) in [
        (&[][..], &[][..]),
        (&["--allow-in-place-save"], &["pdfree_save"]),
        (&["--allow-rename"], &["pdfree_rename"]),
    ] {
        let mut client = mcp(flags);
        let mut names = client.tool_names();
        names.retain(|name| ["pdfree_save", "pdfree_rename"].contains(&name.as_str()));
        assert_eq!(names, expected, "{flags:?}");
    }
    // Knowing the name is not enough.
    let directory = TempDir::new();
    let copy = directory.copy("office.pdf");
    let before = std::fs::read(&copy).unwrap();
    let mut client = mcp(&[]);
    let document = client.open(&copy);
    apply(&mut client, &document, json!([note("unsaved")]));
    client.err("pdfree_save", json!({"document": document}));
    client.err(
        "pdfree_rename",
        json!({"document": document, "name": "b.pdf"}),
    );
    assert_eq!(std::fs::read(&copy).unwrap(), before);
    assert_eq!(directory.names(), ["office.pdf"]);
}

#[test]
fn a_dirty_rename_needs_the_in_place_save_policy() {
    let directory = TempDir::new();
    let copy = directory.copy("office.pdf");
    let before = std::fs::read(&copy).unwrap();
    // Renaming is allowed; overwriting in place is not.
    let mut client = mcp(&["--allow-rename"]);
    let document = client.open(&copy);
    apply(&mut client, &document, json!([note("unsaved")]));

    // A rename publishes unsaved edits, and with the name unchanged it is an
    // in-place save in everything but name — exactly the bypass the policy
    // exists to close. Neither name may be written.
    for name in ["office.pdf", "renamed.pdf"] {
        let error = client.err("pdfree_rename", json!({"document": document, "name": name}));
        assert_eq!(error["data"]["code"], "permission_denied", "{name}");
        assert_eq!(std::fs::read(&copy).unwrap(), before, "{name}");
        assert_eq!(directory.names(), ["office.pdf"], "{name}");
    }

    // Once the edits are undone, the rename is pure movement and allowed.
    client.ok("pdfree_undo", json!({"document": document}));
    client.ok(
        "pdfree_rename",
        json!({"document": document, "name": "renamed.pdf"}),
    );
    assert_eq!(directory.names(), ["renamed.pdf"]);
}

#[test]
fn a_dirty_rename_is_allowed_when_in_place_save_is() {
    let directory = TempDir::new();
    let copy = directory.copy("office.pdf");
    let mut client = mcp(&["--allow-in-place-save", "--allow-rename"]);
    let document = client.open(&copy);
    apply(&mut client, &document, json!([note("kept")]));
    client.ok(
        "pdfree_rename",
        json!({"document": document, "name": "renamed.pdf"}),
    );
    assert_eq!(directory.names(), ["renamed.pdf"]);
    client.ok("pdfree_close", json!({"document": document}));
    let document = client.open(&directory.join("renamed.pdf"));
    assert_eq!(notes(&mut client, &document), ["kept"]);
}

#[test]
fn allowed_save_and_rename_change_the_opened_file() {
    let directory = TempDir::new();
    let copy = directory.copy("office.pdf");
    let mut client = mcp(&["--allow-in-place-save", "--allow-rename"]);
    let document = client.open(&copy);
    apply(&mut client, &document, json!([note("saved")]));
    let saved = client.ok("pdfree_save", json!({"document": document}));
    assert!(same_file(&saved["output"], &copy));
    client.ok(
        "pdfree_rename",
        json!({"document": document, "name": "renamed.pdf"}),
    );
    assert_eq!(directory.names(), ["renamed.pdf"]);

    client.ok("pdfree_close", json!({"document": document}));
    let document = client.open(&directory.join("renamed.pdf"));
    assert_eq!(notes(&mut client, &document), ["saved"]);
}

#[test]
fn read_only_policy_omits_all_mutation_and_output_tools() {
    let mut client = mcp(&["--read-only"]);
    let tools = client.tools();
    let mut changing: Vec<_> = tools
        .iter()
        .filter(|tool| tool["annotations"]["readOnlyHint"] == false)
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    changing.sort_unstable();
    assert_eq!(changing, ["pdfree_close", "pdfree_open"]);
    let document = client.open(&fixture("office.pdf"));
    client.err("pdfree_undo", json!({"document": document}));
}

#[test]
fn replacing_tools_are_marked_destructive_and_outputs_are_not_idempotent() {
    let mut client = mcp(&["--allow-in-place-save", "--allow-rename"]);
    for tool in client.tools() {
        let name = tool["name"].as_str().unwrap();
        let annotations = &tool["annotations"];
        if [
            "pdfree_apply_ops",
            "pdfree_save",
            "pdfree_rename",
            "pdfree_clear_cache",
        ]
        .contains(&name)
        {
            assert_eq!(annotations["destructiveHint"], true, "{name}");
        } else {
            assert_ne!(annotations["destructiveHint"], true, "{name}");
        }
        if tool["inputSchema"]["properties"].get("output").is_some() {
            assert_eq!(annotations["idempotentHint"], false, "{name}");
        }
    }
}

#[test]
fn mutations_are_serialized_per_document_but_independent_across_documents() {
    let mut client = mcp(&[]);
    let first = client.open(&fixture("office.pdf"));
    let second = client.open(&fixture("blank.pdf"));
    let edits: Vec<_> = (0..4)
        .map(|index| {
            client.start_call(
                "pdfree_apply_ops",
                json!({
                    "document": first,
                    "batch": {"schema_version": 1, "operations": [note(&index.to_string())]},
                }),
            )
        })
        .collect();
    let other = client.ok("pdfree_info", json!({"document": second}));
    assert_eq!(other["revision"], 0);
    let mut revisions: Vec<_> = edits
        .into_iter()
        .map(|id| {
            client.response(id)["result"]["structuredContent"]["revision"]
                .as_u64()
                .unwrap()
        })
        .collect();
    // Simultaneous requests may be applied in any order, but never together.
    revisions.sort_unstable();
    assert_eq!(revisions, [1, 2, 3, 4]);
    assert_eq!(notes(&mut client, &first).len(), 4);
}
