//! Contracts for the live-GUI agent surfaces: build configuration, control
//! identifiers and the documentation that describes them.

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    let path = workspace_root().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn slint_mcp_feature_and_debug_ids_are_configured() {
    let cargo = include_str!("../Cargo.toml");
    let slint = cargo
        .lines()
        .find(|line| line.starts_with("slint = "))
        .expect("slint dependency");
    assert!(slint.contains("\"mcp\""), "slint mcp feature must be on");
    assert!(slint.contains("=1.18.1"), "slint must stay pinned");
    let build = include_str!("../build.rs");
    assert!(build.contains("with_debug_info(true)"));
    assert!(
        !build.contains("PROFILE"),
        "release builds must keep element IDs too"
    );
}

#[test]
fn gui_agent_docs_explain_slint_mcp_launch_and_localhost_boundary() {
    let doc = read("docs/agent/gui.md");
    for phrase in [
        "SLINT_MCP_PORT",
        "127.0.0.1",
        "/mcp",
        "not the document MCP server",
        "no authentication",
        "debug feature",
    ] {
        assert!(doc.contains(phrase), "missing {phrase}");
    }
}

/// Every value given to `name: "..."` in the window definition.
fn quoted_values(ui: &str, name: &str) -> Vec<String> {
    ui.split(&format!("{name}: \""))
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn primary_controls_have_stable_source_ids_and_accessible_ids() {
    let ui = include_str!("../ui/app.slint");
    for source_id in [
        "open-btn",
        "save-btn",
        "settings-btn",
        "find-input",
        "page-entry-input",
        "page-range-input",
        "rename-input",
        "note-editor",
        "deck-input",
        "document-viewport",
        "status-text",
        "page-count-text",
        "zoom-status-text",
    ] {
        assert!(
            ui.contains(&format!("{source_id} := ")),
            "missing source id {source_id}"
        );
    }
    for id in [
        "pdfree.toolbar.open",
        "pdfree.toolbar.save",
        "pdfree.search.input",
        "pdfree.navigation.page_entry",
        "pdfree.dialog.password",
        "pdfree.document.viewport",
    ] {
        assert!(ui.contains(&format!("\"{id}\"")), "missing {id}");
    }
}

#[test]
fn accessible_ids_are_unique_and_every_text_control_has_one() {
    let ui = include_str!("../ui/app.slint");
    let mut ids = quoted_values(ui, "accessible-id");
    ids.extend(quoted_values(ui, "input-id"));
    assert!(ids.iter().all(|id| id.starts_with("pdfree.")));
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "an accessible id is used twice");
    // Without an input-id these controls would publish an empty one.
    for component in ["WorkbenchLine", "WorkbenchText", "WorkbenchChoice"] {
        for usage in ui.split(&format!(":= {component} {{")).skip(1) {
            assert!(
                usage.trim_start().starts_with("input-id: \"pdfree."),
                "{component} without an input-id"
            );
        }
        assert!(!ui.contains(&format!(": {component} {{")));
    }
}

#[test]
fn accessible_ids_do_not_replace_human_labels() {
    let ui = include_str!("../ui/app.slint");
    let open = ui
        .lines()
        .find(|line| line.contains("accessible-id: \"pdfree.toolbar.open\""))
        .expect("open control");
    assert!(open.contains("accessible-label: \"Open PDF\""));
}

#[test]
fn gui_agent_docs_cover_ipc_security_methods_and_action_classes() {
    let doc = read("docs/agent/gui.md");
    for phrase in [
        "--agent-ipc=read",
        "--agent-ipc=control",
        "--agent-ipc=full",
        "PDFREE_AGENT_TOKEN",
        "system.hello",
        "gui.capabilities",
        "gui.state",
        "gui.open",
        "gui.navigate",
        "gui.search",
        "gui.invoke_action",
        "full_only",
        "Slint MCP",
        "accessible-id",
        "AccessKit author ID",
        "depends on the platform",
    ] {
        assert!(doc.contains(phrase), "missing {phrase}");
    }
}

#[test]
fn validation_scripts_cover_slint_mcp_and_ipc_without_destructive_actions() {
    for script in [
        "scripts/validate-agent-gui.ps1",
        "scripts/validate-agent-gui.sh",
    ] {
        let text = read(script);
        assert!(text.contains("SLINT_MCP_PORT"), "{script}");
        assert!(text.contains("--agent-ipc=read"), "{script}");
        assert!(!text.contains("gui.invoke_action"), "{script} runs actions");
        assert!(!text.contains("\"print\""), "{script} prints");
    }
}
