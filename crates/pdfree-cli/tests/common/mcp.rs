//! A minimal MCP client over a real `pdfree-cli mcp` process. It speaks raw
//! JSON-RPC, so the tests see exactly the bytes a client would.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Only bounds a hang; no test expects a wait to end this way.
pub const PATIENCE: Duration = Duration::from_secs(120);

pub struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Result<String, String>>,
    stderr: Option<JoinHandle<String>>,
    /// Everything the server wrote to stdout, in order.
    pub transcript: Vec<Value>,
    last_id: u64,
    pub server: Value,
}

pub struct McpExit {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl McpExit {
    pub fn assert_absent(&self, secret: &str) {
        for stream in [&self.stdout, &self.stderr] {
            assert!(!stream.contains(secret), "secret leaked: {stream}");
        }
    }
}

/// Every permission flag the server takes, for tests that exercise the
/// flag-gated tools: `mcp(&[])` never advertises them.
pub const EVERY_PERMISSION: [&str; 4] = [
    "--allow-in-place-save",
    "--allow-rename",
    "--allow-signing",
    "--allow-print",
];

/// Start a server and complete the handshake as a client without tasks.
pub fn mcp(flags: &[&str]) -> Mcp {
    Mcp::start(flags, &[], json!({}))
}

/// The same, as a client that supports the tasks extension.
pub fn mcp_with_tasks(flags: &[&str]) -> Mcp {
    Mcp::start(
        flags,
        &[],
        json!({"extensions": {"io.modelcontextprotocol/tasks": {}}}),
    )
}

impl Mcp {
    pub fn start(flags: &[&str], environment: &[(&str, &str)], capabilities: Value) -> Self {
        let mut client = Self::connect(flags, environment);
        let id = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": capabilities,
                "clientInfo": {"name": "pdfree-tests", "version": "0"},
            }),
        );
        client.server = client.response(id)["result"].clone();
        client.notify("notifications/initialized", json!({}));
        client
    }

    /// Start a server without the handshake.
    pub fn connect(flags: &[&str], environment: &[(&str, &str)]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pdfree-cli"))
            .arg("mcp")
            .args(flags)
            .envs(environment.iter().copied())
            // Nothing may depend on where the client starts the server.
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let (sender, lines) = channel();
        // Decode failures travel through the channel: a panic here would end
        // the stream silently, and a `finish` waiting for EOF would read the
        // disconnect as a clean close — invalid stdout would pass as valid.
        std::thread::spawn(move || {
            for line in stdout.lines() {
                let broken = line.is_err();
                if sender
                    .send(line.map_err(|error| error.to_string()))
                    .is_err()
                    || broken
                {
                    break;
                }
            }
        });
        let stderr = std::thread::spawn(move || {
            let mut text = String::new();
            stderr.read_to_string(&mut text).unwrap();
            text
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            stderr: Some(stderr),
            transcript: Vec::new(),
            last_id: 0,
            server: Value::Null,
        }
    }

    pub fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        self.send(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        );
        id
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string());
    }

    /// Start a call and cancel it. Both messages go out in one write, so the
    /// server has the cancellation before the call can get far.
    pub fn start_and_cancel(&mut self, tool: &str, arguments: Value) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        let call = json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        });
        let cancel = json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": id},
        });
        self.send(&format!("{call}\n{cancel}"));
        id
    }

    /// The response to one request, whatever order responses arrive in.
    pub fn response(&mut self, id: u64) -> Value {
        // An absolute deadline, not per-frame patience: output that never
        // includes the awaited response would otherwise keep resetting the
        // window and hang the suite instead of failing it.
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(response) = self.transcript.iter().find(|frame| frame["id"] == id) {
                return response.clone();
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| panic!("no response to request {id} within {PATIENCE:?}"));
            let line = self
                .lines
                .recv_timeout(remaining)
                .unwrap_or_else(|error| panic!("no response to request {id}: {error}"))
                .unwrap_or_else(|error| panic!("the server's stdout is not valid UTF-8: {error}"));
            self.transcript.push(frame(&line));
        }
    }

    pub fn start_call(&mut self, tool: &str, arguments: Value) -> u64 {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let id = self.start_call(tool, arguments);
        self.response(id)
    }

    /// Call a tool that must succeed and return its structured result.
    pub fn ok(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.call(tool, arguments);
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{tool}: {response:#}");
        assert!(
            result["structuredContent"].is_object(),
            "{tool}: {response:#}"
        );
        result["structuredContent"].clone()
    }

    /// Call a tool that must fail and return the JSON-RPC error.
    pub fn err(&mut self, tool: &str, arguments: Value) -> Value {
        let response = self.call(tool, arguments);
        let error = &response["error"];
        assert!(error["data"]["code"].is_string(), "{tool}: {response:#}");
        assert_eq!(error["message"], error["data"]["message"]);
        let expected = if error["data"]["code"] == "invalid_input" {
            -32602
        } else {
            -32000
        };
        assert_eq!(error["code"], expected, "{tool}: {response:#}");
        error.clone()
    }

    /// Call a tool as a client with tasks and return the task's id.
    pub fn start_task(&mut self, tool: &str, arguments: Value) -> String {
        let response = self.call(tool, arguments);
        response["result"]["taskId"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool} did not start a task: {response:#}"))
            .to_owned()
    }

    /// Poll a task until it ends.
    pub fn finish_task(&mut self, task: &str) -> Value {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let id = self.request("tasks/get", json!({"taskId": task}));
            let response = self.response(id);
            let state = &response["result"];
            assert!(state["status"].is_string(), "{response:#}");
            if state["status"] != "working" {
                return state.clone();
            }
            assert!(Instant::now() < deadline, "the task never ended: {state:#}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Open a document and return its handle.
    pub fn open(&mut self, path: &Path) -> String {
        self.ok("pdfree_open", json!({"path": path}))["document"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    pub fn tools(&mut self) -> Vec<Value> {
        let id = self.request("tools/list", json!({}));
        self.response(id)["result"]["tools"]
            .as_array()
            .unwrap()
            .clone()
    }

    pub fn tool_names(&mut self) -> Vec<String> {
        self.tools()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Disconnect and wait for the server to end by itself.
    pub fn finish(mut self) -> McpExit {
        drop(self.stdin.take());
        // The reader's channel closes when the process closes stdout. The
        // deadline is absolute here too — a server that keeps writing without
        // ever closing must fail the test rather than hang it.
        let deadline = Instant::now() + PATIENCE;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| panic!("the server did not stop within {PATIENCE:?}"));
            match self.lines.recv_timeout(remaining) {
                Ok(Ok(line)) => self.transcript.push(frame(&line)),
                Ok(Err(error)) => panic!("the server's stdout is not valid UTF-8: {error}"),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("the server did not stop: {error}"),
            }
        }
        let code = wait_for_exit(&mut self.child);
        McpExit {
            code,
            stdout: self
                .transcript
                .iter()
                .map(|frame| format!("{frame}\n"))
                .collect(),
            stderr: self.stderr.take().unwrap().join().unwrap(),
        }
    }
}

impl Drop for Mcp {
    /// A failed test must not leave a server behind.
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let deadline = Instant::now() + PATIENCE;
        while self.child.try_wait().ok().flatten().is_none() {
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Reap the child within PATIENCE, killing it if it outstays its welcome: a
/// test that cannot end cannot report why the server misbehaved.
fn wait_for_exit(child: &mut Child) -> Option<i32> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the server did not exit within {PATIENCE:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Every line on stdout must be a protocol frame.
fn frame(line: &str) -> Value {
    let frame: Value = serde_json::from_str(line)
        .unwrap_or_else(|error| panic!("stdout has a line that is not JSON ({error}): {line}"));
    assert_eq!(frame["jsonrpc"], "2.0", "not a protocol frame: {line}");
    frame
}
