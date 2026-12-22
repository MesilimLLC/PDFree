//! Read-only commands: result shapes, page numbering and password handling.

mod common;

use common::*;

const OFFICE: &str = "tests/corpus/office.pdf";
const ENCRYPTED: &str = "tests/corpus/encrypted.pdf";
const PASSWORD_VARIABLE: &str = "PDFREE_CLI_TEST_PASSWORD";

#[test]
fn info_and_open_return_structured_capabilities() {
    let info = cli(&["info", OFFICE]).report(0);
    assert_eq!(info["command"], "info");
    assert_eq!(info["input"], OFFICE);
    assert_eq!(info["output"], serde_json::Value::Null);
    let result = &info["result"];
    assert!(result["pages"].as_u64().unwrap() >= 1);
    assert!(result["capabilities"]["can_copy"].is_boolean());
    assert!(result.get("probe_only").is_none());

    let probe = cli(&["open", OFFICE]).report(0);
    assert_eq!(probe["result"]["probe_only"], true);
    assert_eq!(probe["result"]["pages"], result["pages"]);
}

#[test]
fn text_pages_are_one_based_and_reuse_the_page_range_syntax() {
    let report = cli(&["text", OFFICE, "--pages", "1"]).report(0);
    let pages = report["result"]["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["page"], 1);
    assert!(
        pages[0]["text"]
            .as_str()
            .unwrap()
            .contains("PDFree fixture")
    );

    for range in ["0", "9999", "2-1", "one", ""] {
        let report = cli(&["text", OFFICE, "--pages", range]).report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{range:?}");
    }

    let report = cli(&["text", "tests/corpus/thousand.pdf", "--pages", "3,1-2,2"]).report(0);
    let pages: Vec<_> = report["result"]["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["page"].as_u64().unwrap())
        .collect();
    assert_eq!(pages, [1, 2, 3]);
}

#[test]
fn search_outlines_links_annotations_and_forms_are_structured() {
    let search = cli(&["search", OFFICE, "--query", "PDFREE FIXTURE"]).report(0);
    let hits = search["result"]["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|hit| hit["page"].as_u64().unwrap() >= 1));

    let outlines = cli(&["outlines", "tests/corpus/navigation.pdf"]).report(0);
    assert!(!outlines["result"]["entries"].as_array().unwrap().is_empty());

    let links = cli(&["links", "tests/corpus/navigation.pdf", "--pages", "1"]).report(0);
    let pages = links["result"]["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["page"], 1);

    let input = "tests/corpus/interactive-merge.pdf";
    let info = cli(&["info", input]).report(0);
    let annotations = cli(&["annotations", input]).report(0);
    assert_eq!(
        annotations["result"]["pages"].as_array().unwrap().len() as u64,
        info["result"]["pages"].as_u64().unwrap(),
        "every page is listed when --pages is omitted"
    );

    let forms = cli(&["forms", input]).report(0);
    let fields = forms["result"]["fields"].as_array().unwrap();
    assert!(!fields.is_empty());
    assert_eq!(fields[0]["id"].as_str().unwrap().split(':').count(), 3);
}

#[test]
fn search_reports_a_truncated_result() {
    let report = cli(&[
        "search",
        "tests/corpus/thousand.pdf",
        "--query",
        "e",
        "--max-hits",
        "1",
    ])
    .report(0);
    assert_eq!(report["result"]["hit_count"], 1);
    assert_eq!(report["result"]["truncated"], true);
}

#[test]
fn password_failures_are_distinct_and_never_leak() {
    let missing = cli(&["open", ENCRYPTED]).report(3);
    assert_eq!(missing["error"]["code"], "password_required");

    let wrong_password = "sentinel-WRONG-password";
    let arguments = ["open", ENCRYPTED, "--password-env", PASSWORD_VARIABLE];
    let output = cli(&arguments)
        .env(PASSWORD_VARIABLE, wrong_password)
        .output();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(envelope(&output)["error"]["code"], "password_rejected");
    assert_absent(&output, wrong_password);

    let password = "pdfree-test";
    let output = cli(&arguments).env(PASSWORD_VARIABLE, password).output();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(envelope(&output)["ok"], true);
    assert_absent(&output, password);
}

#[test]
fn a_missing_password_variable_fails_before_the_document_is_considered() {
    let mut messages = Vec::new();
    for input in [ENCRYPTED, "tests/corpus/no-such-file.pdf"] {
        let report = cli(&["open", input, "--password-env", PASSWORD_VARIABLE])
            .env_remove(PASSWORD_VARIABLE)
            .report(2);
        assert_eq!(report["error"]["code"], "invalid_input");
        let error = report["error"].to_string();
        assert!(error.contains("is not set"), "{error}");
        // The name could be a password that was typed in the wrong place.
        assert!(!error.contains(PASSWORD_VARIABLE), "{error}");
        messages.push(report["error"].clone());
    }
    assert_eq!(
        messages[0], messages[1],
        "the error must not reveal whether the document exists"
    );

    let report = cli(&["open", ENCRYPTED, "--password-env", PASSWORD_VARIABLE])
        .env(PASSWORD_VARIABLE, "")
        .report(2);
    assert_eq!(report["error"]["code"], "invalid_input");
    // Even a variable that is set is not named: a password typed in place of
    // its name is indistinguishable from one.
    assert!(!report["error"].to_string().contains(PASSWORD_VARIABLE));
}

#[test]
fn a_password_given_instead_of_a_variable_name_is_not_repeated() {
    let sentinel = "sentinel-open-password";
    let output = cli(&["open", ENCRYPTED, "--password-env", sentinel]).output();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(envelope(&output)["error"]["code"], "invalid_input");
    assert_absent(&output, sentinel);
}

#[test]
fn unusable_inputs_are_input_errors() {
    let directory = TempDir::new();
    let folder = directory.join("folder.pdf");
    std::fs::create_dir(&folder).unwrap();
    for input in ["README.md", "tests/corpus/no-such-file.pdf", text(&folder)] {
        let report = cli(&["info", input]).report(2);
        assert_eq!(report["error"]["code"], "invalid_input", "{input}");
    }
}

#[test]
fn relative_inputs_resolve_against_the_working_directory() {
    let directory = TempDir::new();
    directory.copy("office.pdf");
    let report = cli(&["info", "office.pdf"]).cwd(directory.path()).report(0);
    assert!(same_file(
        &report["result"]["path"],
        &directory.join("office.pdf")
    ));
}
