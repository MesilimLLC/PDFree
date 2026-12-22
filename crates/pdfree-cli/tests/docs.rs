//! The guide and the reference must describe the program that ships.

mod common;

use common::*;

fn read(path: &str) -> String {
    std::fs::read_to_string(workspace_root().join(path)).unwrap()
}

#[test]
fn the_guide_is_the_packaged_skill_and_states_the_safety_rules() {
    let output = cli(&["guide"]).output();
    assert_eq!(output.status.code(), Some(0));
    let guide = String::from_utf8(output.stdout).unwrap();
    assert!(guide.contains(read("assets/agent/pdfree/SKILL.md").trim()));
    let guide = guide.to_ascii_lowercase();
    for phrase in [
        "never overwrite",
        "--password-env",
        "not secure redaction",
        "print",
        "mcp",
    ] {
        assert!(guide.contains(phrase), "guide lacks {phrase:?}");
    }
}

#[test]
fn the_reference_covers_every_command() {
    let reference = read("docs/agent/cli.md");
    let report = cli(&["capabilities"]).report(0);
    let commands = report["result"]["commands"].as_array().unwrap();
    assert!(!commands.is_empty());
    for command in commands {
        let command = command.as_str().unwrap();
        assert!(
            reference.contains(&format!("### `pdfree-cli {command}")),
            "docs/agent/cli.md has no section for {command}"
        );
    }
}

#[test]
fn the_documented_operations_work() {
    let directory = TempDir::new();
    for (index, path) in ["docs/agent/cli.md", "assets/agent/pdfree/SKILL.md"]
        .into_iter()
        .enumerate()
    {
        let document = read(path);
        let batch = document
            .split("```json")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .find(|block| block.contains("\"operations\""))
            .unwrap_or_else(|| panic!("{path} has no operations example"));
        let output = directory.join(&format!("{index}.pdf"));
        cli(&[
            "edit",
            "tests/corpus/office.pdf",
            "--ops",
            "-",
            "--output",
            text(&output),
        ])
        .stdin(batch)
        .report(0);
    }
}
