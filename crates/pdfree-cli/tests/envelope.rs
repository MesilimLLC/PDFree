//! The machine contract every command shares: one JSON envelope on stdout and
//! a stable exit code.

mod common;

use common::*;

#[test]
fn capabilities_is_one_json_object_on_stdout() {
    let value = cli(&["capabilities"]).report(0);
    assert_eq!(value["command"], "capabilities");
    let result = &value["result"];
    let commands: Vec<_> = result["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command.as_str().unwrap())
        .collect();
    for command in [
        "capabilities",
        "schema",
        "guide",
        "open",
        "info",
        "text",
        "search",
        "outlines",
        "links",
        "annotations",
        "forms",
        "render",
        "edit",
        "save-as",
        "rename",
        "extract",
        "split",
        "detect-forms",
        "sign",
        "verify",
        "print",
        "clear-cache",
    ] {
        assert!(commands.contains(&command), "missing {command}");
    }
    assert_eq!(result["protocol_version"], "1");
    assert_eq!(result["pdfree_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(result["engine"], "mupdf");
    assert_eq!(result["platform"], std::env::consts::OS);
    assert_eq!(result["network"], false);
    assert_eq!(result["operations_schema_version"], 1);
    assert_eq!(result["ocr_languages"], serde_json::json!(["eng", "spa"]));
    assert_eq!(result["safety"]["new_outputs_no_overwrite"], true);
    assert_eq!(result["safety"]["in_place_requires_explicit_flag"], true);
}

#[test]
fn schema_and_guide_are_machine_accessible() {
    for (name, expected) in [
        ("ops", "add_note"),
        ("report", "protocol_version"),
        ("capabilities", "ocr_languages"),
    ] {
        let schema = cli(&["schema", name]).output();
        assert_eq!(schema.status.code(), Some(0));
        let value: serde_json::Value = serde_json::from_slice(&schema.stdout).unwrap();
        assert!(value.get("ok").is_none(), "schema output is not a report");
        assert!(value.to_string().contains(expected), "{name}: {value}");
    }

    let guide = cli(&["guide"]).output();
    assert_eq!(guide.status.code(), Some(0));
    let text = String::from_utf8(guide.stdout).unwrap();
    assert!(text.contains("pdfree-cli"));
    assert!(text.contains("MCP"));
}

#[test]
fn usage_errors_are_json_on_stdout_and_exit_two() {
    for (args, command) in [
        (&["text"][..], "text"),
        (&["schema", "nonsense"], "schema"),
        (&["no-such-command"], "pdfree-cli"),
        (&[], "pdfree-cli"),
        (&["info", "a.pdf", "--timeout-ms", "0"], "info"),
        (
            &["search", "a.pdf", "--query", "x", "--max-hits", "10001"],
            "search",
        ),
    ] {
        let output = cli(args).output();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}");
        let value = envelope(&output);
        assert_eq!(value["command"], command);
        assert_eq!(value["ok"], false);
        assert_eq!(value["result"], serde_json::Value::Null);
        assert_eq!(value["error"]["code"], "invalid_input");
        assert_eq!(value["error"]["retryable"], false);
        let message = value["error"]["message"].as_str().unwrap();
        assert!(!message.is_empty() && !message.contains('\n'), "{message}");
    }
}

#[test]
fn a_password_typed_on_the_command_line_is_rejected_without_an_echo() {
    let sentinel = "sentinel-open-password";
    let joined = format!("--password={sentinel}");
    for args in [
        &["open", "a.pdf", "--password", sentinel][..],
        &["open", "a.pdf", &joined],
        &["open", "a.pdf", sentinel],
        &["open", "a.pdf", "--password-env", "NAME", sentinel],
        &["open", "a.pdf", "--sentinel-open-password"],
        &["open", "a.pdf", "--password-env", "sentinel_open_password"],
        &[
            "detect-forms",
            "a.pdf",
            "--document",
            "--output",
            "b.pdf",
            "--language",
            sentinel,
        ],
    ] {
        let output = cli(args).output();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        envelope(&output);
        assert_absent(&output, sentinel);
        assert_absent(&output, "sentinel_open_password");
    }
}

#[test]
fn help_and_version_are_the_only_plaintext_exceptions() {
    for args in [&["--help"][..], &["edit", "--help"], &["--version"]] {
        let output = cli(args).output();
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.trim_start().starts_with('{'));
        assert!(text.contains("Usage:") || text.starts_with("pdfree-cli "));
    }
}
