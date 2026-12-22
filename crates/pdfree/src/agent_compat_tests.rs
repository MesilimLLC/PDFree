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
