//! Whole workflows, driven the way an agent would: each step uses paths and
//! ids taken from an earlier report.

mod common;

use common::*;
use serde_json::{Value, json};

fn path(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn a_representative_agent_workflow_is_scriptable() {
    let directory = TempDir::new();
    let input = directory.copy("navigation.pdf");

    let info = cli(&["info", text(&input)]).report(0);
    let source = path(&info["result"]["path"]);
    let pages = info["result"]["pages"].as_u64().unwrap();
    assert!(pages >= 2);

    let image = directory.join("page.png");
    let render = cli(&["render", source, "--page", "1", "--output", text(&image)]).report(0);
    assert_eq!(
        std::fs::metadata(path(&render["output"])).unwrap().len(),
        render["result"]["bytes"].as_u64().unwrap()
    );

    let edited = directory.join("edited.pdf");
    let batch = json!({
        "schema_version": 1,
        "operations": [
            {"type": "add_note", "page": 1, "x": 72.0, "y": 72.0, "text": "first pass"},
            {"type": "insert_blank", "after_page": pages}
        ]
    });
    let edit = cli(&["edit", source, "--ops", "-", "--output", text(&edited)])
        .stdin(batch.to_string())
        .report(0);
    let edited = path(&edit["output"]);

    let annotations = cli(&["annotations", edited, "--pages", "1"]).report(0);
    let note = annotations["result"]["pages"][0]["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|annotation| annotation["text"] == "first pass")
        .expect("the note is listed");
    let batch = json!({
        "schema_version": 1,
        "operations": [
            {"type": "update_note", "annotation_id": note["id"], "text": "second pass"}
        ]
    });
    cli(&["edit", edited, "--ops", "-", "--in-place"])
        .stdin(batch.to_string())
        .report(0);

    let part = directory.join("part.pdf");
    let last = format!("1,{}", pages + 1);
    let extract = cli(&["extract", edited, "--pages", &last, "--output", text(&part)]).report(0);
    let part = path(&extract["output"]);
    let info = cli(&["info", part]).report(0);
    assert_eq!(info["result"]["pages"], 2);
    assert!(
        cli(&["annotations", part])
            .report(0)
            .to_string()
            .contains("second pass")
    );

    let verify = cli(&["verify", part]).report(0);
    assert_eq!(verify["result"]["document_signed"], false);
    assert_eq!(
        directory.names(),
        ["edited.pdf", "navigation.pdf", "page.png", "part.pdf"]
    );
}

#[test]
fn a_malformed_pdf_still_produces_one_report() {
    let output = cli(&["info", "tests/corpus/malformed.pdf"]).output();
    assert_eq!(output.status.code(), Some(1));
    let report = envelope(&output);
    assert_eq!(report["ok"], false);
    assert_eq!(report["error"]["code"], "engine_error");
    assert!(output.stderr.is_empty());
}

#[test]
fn a_long_document_can_be_read_in_bounded_parts() {
    let input = "tests/corpus/thousand.pdf";
    let info = cli(&["info", input]).report(0);
    let last = info["result"]["pages"].as_u64().unwrap();
    assert!(last >= 1_000);
    // Crosses the engine's 16-page request batches and ends on the last page.
    let first = last - 39;
    let report = cli(&["text", input, "--pages", &format!("{first}-{last}")]).report(0);
    let pages = report["result"]["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 40);
    for (page, expected) in pages.iter().zip(first..) {
        assert_eq!(page["page"], expected);
        assert_eq!(page["truncated"], false);
    }
}

#[test]
fn a_restricted_document_is_reported_as_a_permission_problem() {
    let input = "tests/corpus/restricted-copy.pdf";
    // The synthetic fixture also needs its published password to open.
    let unlock = ["--password-env", "PDFREE_CLI_TEST_PASSWORD"];
    let run = |arguments: &[&str]| {
        cli(&[arguments, &unlock].concat()).env("PDFREE_CLI_TEST_PASSWORD", "pdfree-test")
    };
    let info = run(&["info", input]).report(0);
    assert_eq!(info["result"]["capabilities"]["can_copy"], false);
    let report = run(&["text", input, "--pages", "1"]).report(1);
    assert_eq!(report["error"]["code"], "permission_denied");
}

#[test]
fn concurrent_commands_do_not_share_state() {
    let directory = TempDir::new();
    let input = directory.copy("office.pdf");
    let outputs: Vec<_> = (0..4)
        .map(|index| directory.join(&format!("{index}.pdf")))
        .collect();
    std::thread::scope(|scope| {
        for (index, output) in outputs.iter().enumerate() {
            let input = &input;
            scope.spawn(move || {
                let batch = json!({
                    "schema_version": 1,
                    "operations": [{
                        "type": "add_note", "page": 1, "x": 72.0, "y": 72.0,
                        "text": format!("worker {index}")
                    }]
                });
                cli(&["edit", text(input), "--ops", "-", "--output", text(output)])
                    .stdin(batch.to_string())
                    .report(0);
            });
        }
    });
    for (index, output) in outputs.iter().enumerate() {
        let annotations = cli(&["annotations", text(output)]).report(0).to_string();
        for other in 0..outputs.len() {
            assert_eq!(
                annotations.contains(&format!("worker {other}")),
                other == index
            );
        }
    }
}

/// Two commands race for one new path: one wins, the other is told why.
#[test]
fn a_contested_output_is_written_once() {
    let directory = TempDir::new();
    let input = directory.copy("office.pdf");
    let output = directory.join("contested.pdf");
    let reports: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let (input, output) = (&input, &output);
                scope.spawn(move || {
                    envelope(&cli(&["save-as", text(input), "--output", text(output)]).output())
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });
    let succeeded = reports.iter().filter(|report| report["ok"] == true).count();
    assert_eq!(succeeded, 1, "{reports:#?}");
    let loser = reports.iter().find(|report| report["ok"] == false).unwrap();
    assert_eq!(loser["error"]["code"], "output_exists", "{loser:#}");
    cli(&["info", text(&output)]).report(0);
    assert_eq!(directory.names(), ["contested.pdf", "office.pdf"]);
}
