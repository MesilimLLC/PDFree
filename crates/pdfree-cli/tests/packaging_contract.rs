//! Release packages are too expensive to build in a test, so this checks that
//! the scripts still ship the CLI and its documentation. CI installs the Linux
//! package and the release workflow runs the packaged Windows executable.

mod common;

use common::workspace_root;

fn read(path: &str) -> String {
    std::fs::read_to_string(workspace_root().join(path)).unwrap()
}

#[test]
fn package_scripts_include_the_cli_and_agent_documentation() {
    let windows = read("scripts/package.ps1");
    assert!(windows.contains("pdfree-cli.exe"));
    assert!(windows.contains("-LiteralPath 'docs' "));
    assert!(windows.contains("'assets/agent'"));
    assert!(read("scripts/build-installer.ps1").contains("'pdfree-cli.exe'"));
    assert!(read("scripts/inspect-installer.ps1").contains("'pdfree-cli.exe'"));

    let linux = read("scripts/package-linux.sh");
    assert!(linux.contains("-p pdfree-cli"));
    assert!(linux.contains("/usr/bin/pdfree-cli"));
    assert!(linux.contains("docs/agent assets/agent"));
    assert!(linux.contains("/usr/share/doc/pdfree/"));

    let macos = read("scripts/package-macos.sh");
    assert!(macos.contains("-p pdfree-cli"));
    assert!(macos.contains("Contents/MacOS/pdfree-cli"));
    assert!(macos.contains("docs/agent assets/agent"));
    assert!(macos.contains("cp -RL"));
    assert!(macos.contains("Contents/MacOS/lib"));
    assert!(macos.contains("ocr/tesseract\" --version"));
}

#[test]
fn workflows_run_the_packaged_cli() {
    let ci = read(".github/workflows/ci.yml");
    assert_eq!(ci.matches("/usr/bin/pdfree-cli capabilities").count(), 2);
    assert!(ci.contains("pdfree-cli capabilities"));
    let release = read(".github/workflows/release.yml");
    assert!(release.contains("/usr/bin/pdfree-cli capabilities"));
    assert!(release.contains("pdfree-cli.exe' capabilities"));
    assert!(release.contains("pdfree-cli capabilities"));
}
