//! Subprocess harness shared by the CLI integration tests.
#![allow(dead_code)]

pub mod mcp;

use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn workspace_root() -> PathBuf {
    std::path::absolute(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

pub fn fixture(name: &str) -> PathBuf {
    workspace_root().join("tests").join("corpus").join(name)
}

/// One CLI invocation. Runs from the workspace root unless told otherwise.
pub struct Cli {
    command: Command,
    stdin: Option<Vec<u8>>,
}

pub fn cli<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> Cli {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pdfree-cli"));
    command.args(args).current_dir(workspace_root());
    Cli {
        command,
        stdin: None,
    }
}

impl Cli {
    pub fn env(mut self, name: &str, value: impl AsRef<std::ffi::OsStr>) -> Self {
        self.command.env(name, value);
        self
    }

    pub fn env_remove(mut self, name: &str) -> Self {
        self.command.env_remove(name);
        self
    }

    pub fn cwd(mut self, directory: &Path) -> Self {
        self.command.current_dir(directory);
        self
    }

    pub fn stdin(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(bytes.into());
        self
    }

    pub fn output(mut self) -> Output {
        let Some(bytes) = self.stdin else {
            return self.command.stdin(Stdio::null()).output().unwrap();
        };
        let mut child = self
            .command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A command that rejects its arguments may exit without reading stdin.
        let _ = child.stdin.take().unwrap().write_all(&bytes);
        child.wait_with_output().unwrap()
    }

    /// Run and require the machine contract: exit `code` and exactly one JSON
    /// envelope, newline terminated, with nothing else on stdout.
    pub fn report(self, code: i32) -> Value {
        let output = self.output();
        let value = envelope(&output);
        assert_eq!(output.status.code(), Some(code), "report: {value:#}");
        assert_eq!(value["ok"], code == 0, "report: {value:#}");
        value
    }
}

/// Parse stdout as exactly one newline-terminated envelope.
pub fn envelope(output: &Output) -> Value {
    let stdout = std::str::from_utf8(&output.stdout).expect("stdout is UTF-8");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stdout
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("stdout must end with a newline: {stdout:?} / {stderr}"));
    assert!(!line.contains('\n'), "stdout must be one line: {stdout}");
    let value: Value = serde_json::from_str(line)
        .unwrap_or_else(|error| panic!("stdout is not one JSON object ({error}): {stdout}"));
    for key in [
        "protocol_version",
        "command",
        "input",
        "output",
        "ok",
        "cancelled",
        "result",
        "diagnostics",
        "error",
    ] {
        assert!(value.get(key).is_some(), "envelope lacks {key}: {value:#}");
    }
    assert_eq!(value["protocol_version"], "1");
    value
}

pub fn assert_absent(output: &Output, secret: &str) {
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains(secret), "secret leaked: {text}");
    }
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "pdfree-cli-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn copy(&self, name: &str) -> PathBuf {
        let target = self.join(name);
        std::fs::copy(fixture(name), &target).unwrap();
        target
    }

    pub fn write_json(&self, name: &str, value: Value) -> PathBuf {
        let target = self.join(name);
        std::fs::write(&target, value.to_string()).unwrap();
        target
    }

    /// Every file name currently in the directory, sorted. Save-lock
    /// sidecars are an automation implementation detail — on Unix they stay
    /// beside the document by design — so assertions about user-visible
    /// output never list them.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with(".pdfree-savelock-"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

pub fn same_file(reported: &Value, expected: &Path) -> bool {
    std::fs::canonicalize(reported.as_str().unwrap()).unwrap()
        == std::fs::canonicalize(expected).unwrap()
}
