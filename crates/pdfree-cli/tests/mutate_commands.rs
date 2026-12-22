//! Commands that write files: output policy, operations input and artifacts.

mod common;

use common::*;
use serde_json::json;

fn note(text: &str) -> serde_json::Value {
    json!({
        "schema_version": 1,
        "operations": [{"type": "add_note", "page": 1, "x": 72.0, "y": 72.0, "text": text}]
    })
}

fn page_count(path: &std::path::Path) -> u64 {
    cli(&["info", text(path)]).report(0)["result"]["pages"]
        .as_u64()
        .unwrap()
}

#[test]
fn edit_from_an_ops_file_creates_the_output_and_reports_the_revision() {
    let directory = TempDir::new();
    let input = directory.copy("office.pdf");
    let before = std::fs::read(&input).unwrap();
    let ops = directory.write_json("ops.json", note("agent note"));
    let output = directory.join("out.pdf");

    let report = cli(&[
        "edit",
        text(&input),
        "--ops",
        text(&ops),
        "--output",
        text(&output),
    ])
    .report(0);
    // Compared as files: Windows temporary folders can have a short alias.
    assert!(same_file(&report["output"], &output));
    assert_eq!(report["result"]["revision"], 1);
    assert_eq!(report["result"]["dirty"], false);
    assert_eq!(report["result"]["changed_pages"], json!([1]));
    assert_eq!(std::fs::read(&input).unwrap(), before, "input is untouched");

    let annotations = cli(&["annotations", text(&output)]).report(0);
    assert!(annotations.to_string().contains("agent note"));
}

#[test]
fn malformed_operations_are_exit_two_and_create_nothing() {
    let directory = TempDir::new();
    let output = directory.join("unused.pdf");
    let valid = note("n").to_string();
    for body in [
        "not json".to_owned(),
        String::new(),
        "[]".to_owned(),
        r#"{"schema_version":2,"operations":[{"type":"undo"}]}"#.to_owned(),
        r#"{"schema_version":1,"operations":[]}"#.to_owned(),
        r#"{"schema_version":1,"operations":[{"type":"explode"}]}"#.to_owned(),
        format!("{valid}{valid}"),
    ] {
        let report = cli(&[
            "edit",
            "tests/corpus/office.pdf",
            "--ops",
            "-",
            "--output",
            text(&output),
        ])
        .stdin(body.clone())
        .report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{body}");
    }
    assert!(directory.names().is_empty());
}

#[test]
fn an_existing_output_is_never_changed() {
    let directory = TempDir::new();
    let ops = directory.write_json("ops.json", note("n"));
    let pdf = directory.join("taken.pdf");
    let png = directory.join("taken.png");
    std::fs::write(&pdf, b"keep").unwrap();
    std::fs::write(&png, b"keep").unwrap();
    let input = "tests/corpus/office.pdf";
    for arguments in [
        vec!["extract", input, "--pages", "1", "--output", text(&pdf)],
        vec!["save-as", input, "--output", text(&pdf)],
        vec!["edit", input, "--ops", text(&ops), "--output", text(&pdf)],
        vec!["render", input, "--page", "1", "--output", text(&png)],
    ] {
        let report = cli(&arguments).report(2);
        assert_eq!(report["error"]["code"], "output_exists", "{arguments:?}");
        assert_eq!(report["output"], serde_json::Value::Null);
    }
    assert_eq!(std::fs::read(&pdf).unwrap(), b"keep");
    assert_eq!(std::fs::read(&png).unwrap(), b"keep");
    assert_eq!(directory.names(), ["ops.json", "taken.pdf", "taken.png"]);
}

#[test]
fn relative_outputs_resolve_against_the_working_directory() {
    let source = TempDir::new();
    let input = source.copy("office.pdf");
    let working = TempDir::new();
    let report = cli(&["save-as", text(&input), "--output", "copy.pdf"])
        .cwd(working.path())
        .report(0);
    assert!(same_file(&report["output"], &working.join("copy.pdf")));
    assert_eq!(source.names(), ["office.pdf"]);
}

#[test]
fn relative_paths_in_operations_follow_the_ops_file_or_the_working_directory() {
    let operations = TempDir::new();
    operations.copy("blank.pdf");
    let batch = json!({
        "schema_version": 1,
        "operations": [{"type": "merge_pdf", "paths": ["blank.pdf"]}]
    });
    let ops = operations.write_json("ops.json", batch.clone());
    let elsewhere = TempDir::new();
    let input = elsewhere.copy("office.pdf");
    let expected = page_count(&input) + 1;

    let from_file = elsewhere.join("from-file.pdf");
    cli(&[
        "edit",
        text(&input),
        "--ops",
        text(&ops),
        "--output",
        text(&from_file),
    ])
    .cwd(elsewhere.path())
    .report(0);
    assert_eq!(page_count(&from_file), expected);

    let from_stdin = elsewhere.join("from-stdin.pdf");
    cli(&[
        "edit",
        text(&input),
        "--ops",
        "-",
        "--output",
        text(&from_stdin),
    ])
    .cwd(operations.path())
    .stdin(batch.to_string())
    .report(0);
    assert_eq!(page_count(&from_stdin), expected);
}

#[test]
fn in_place_needs_its_flag_and_excludes_an_output() {
    let directory = TempDir::new();
    let input = directory.copy("office.pdf");
    let original = std::fs::read(&input).unwrap();
    let ops = directory.write_json("ops.json", note("in place"));
    let output = directory.join("x.pdf");

    let both = cli(&[
        "edit",
        text(&input),
        "--ops",
        text(&ops),
        "--output",
        text(&output),
        "--in-place",
    ])
    .report(2);
    assert_eq!(both["error"]["code"], "invalid_input");
    let neither = cli(&["edit", text(&input), "--ops", text(&ops)]).report(2);
    assert_eq!(neither["error"]["code"], "invalid_input");
    assert_eq!(std::fs::read(&input).unwrap(), original);
    assert_eq!(directory.names(), ["office.pdf", "ops.json"]);

    let report = cli(&["edit", text(&input), "--ops", text(&ops), "--in-place"]).report(0);
    assert_eq!(report["result"]["action"], "save");
    assert!(same_file(&report["output"], &input));
    assert_ne!(std::fs::read(&input).unwrap(), original);
    let annotations = cli(&["annotations", text(&input)]).report(0);
    assert!(annotations.to_string().contains("in place"));
}

#[test]
fn a_rejected_operation_leaves_no_output() {
    let directory = TempDir::new();
    let output = directory.join("out.pdf");
    let batch = json!({
        "schema_version": 1,
        "operations": [{"type": "add_note", "page": 9999, "x": 1.0, "y": 1.0, "text": "n"}]
    });
    let report = cli(&[
        "edit",
        "tests/corpus/office.pdf",
        "--ops",
        "-",
        "--output",
        text(&output),
    ])
    .stdin(batch.to_string())
    .report(2);
    assert_eq!(report["error"]["code"], "invalid_input");
    assert!(directory.names().is_empty());
}

#[test]
fn save_as_and_rename_publish_the_document() {
    let directory = TempDir::new();
    let input = directory.copy("office.pdf");
    let copy = directory.join("copy.pdf");
    cli(&["save-as", text(&input), "--output", text(&copy)]).report(0);
    assert_eq!(page_count(&copy), page_count(&input));

    for name in ["nested/name.pdf", "", ".."] {
        let report = cli(&["rename", text(&copy), "--name", name]).report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{name:?}");
    }
    let report = cli(&["rename", text(&copy), "--name", "renamed.pdf"]).report(0);
    assert!(same_file(&report["output"], &directory.join("renamed.pdf")));
    assert_eq!(directory.names(), ["office.pdf", "renamed.pdf"]);

    let taken = cli(&["rename", text(&input), "--name", "renamed.pdf"]).report(2);
    assert_eq!(taken["error"]["code"], "output_exists");
}

#[cfg(unix)]
#[test]
fn renaming_a_link_does_not_move_its_target() {
    let directory = TempDir::new();
    let target = directory.copy("office.pdf");
    let link = directory.join("link.pdf");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let report = cli(&["rename", text(&link), "--name", "renamed.pdf"]).report(2);
    assert_eq!(report["error"]["code"], "invalid_input");
    assert_eq!(directory.names(), ["link.pdf", "office.pdf"]);
}

#[test]
fn extract_and_split_create_new_documents_with_a_redaction_warning() {
    let directory = TempDir::new();
    let input = directory.copy("navigation.pdf");
    let total = page_count(&input);
    assert!(total >= 2);

    let output = directory.join("first.pdf");
    let report = cli(&[
        "extract",
        text(&input),
        "--pages",
        "1-1",
        "--output",
        text(&output),
    ])
    .report(0);
    assert_eq!(page_count(&output), 1);
    assert_eq!(report["diagnostics"][0]["code"], "not_secure_redaction");

    let parts = TempDir::new();
    let report = cli(&[
        "split",
        text(&input),
        "--after-page",
        "1",
        "--output-dir",
        text(parts.path()),
    ])
    .report(0);
    assert_eq!(
        parts.names(),
        ["navigation-part-1.pdf", "navigation-part-2.pdf"]
    );
    assert_eq!(report["result"]["files"][0]["pages"], json!([1]));
    assert_eq!(page_count(&parts.join("navigation-part-2.pdf")), total - 1);

    let last = total.to_string();
    let empty = TempDir::new();
    let report = cli(&[
        "split",
        text(&input),
        "--after-page",
        &last,
        "--output-dir",
        text(empty.path()),
    ])
    .report(2);
    assert_eq!(report["error"]["code"], "invalid_input");
    assert!(empty.names().is_empty());
}

#[test]
fn render_writes_a_png_of_the_reported_size() {
    let directory = TempDir::new();
    let output = directory.join("page.png");
    let report = cli(&[
        "render",
        "tests/corpus/office.pdf",
        "--page",
        "1",
        "--scale",
        "1.0",
        "--output",
        text(&output),
    ])
    .report(0);
    let png = std::fs::read(&output).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let dimension = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert!(dimension(16) > 0 && dimension(20) > 0);
    assert_eq!(report["result"]["width"], dimension(16));
    assert_eq!(report["result"]["height"], dimension(20));

    let rotated = directory.join("rotated.png");
    let report = cli(&[
        "render",
        "tests/corpus/office.pdf",
        "--page",
        "1",
        "--rotation",
        "90",
        "--output",
        text(&rotated),
    ])
    .report(0);
    assert_eq!(report["result"]["width"], dimension(20));

    for (option, value) in [("--rotation", "45"), ("--scale", "NaN"), ("--page", "0")] {
        let mut arguments = vec!["render", "tests/corpus/office.pdf"];
        if option != "--page" {
            arguments.extend(["--page", "1"]);
        }
        let unused = directory.join("unused.png");
        arguments.extend([option, value, "--output", text(&unused)]);
        let report = cli(&arguments).report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{option} {value}");
        assert!(!unused.exists());
    }
}
