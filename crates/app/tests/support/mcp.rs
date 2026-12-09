//! A minimal MCP client over stdio (protocol 2025-11-25, spec/AGENT-API.md section 6):
//! one JSON-RPC message per line, spawned as `basa mcp --vault <dir> --writer <name>`.

use super::cli::{Reply, clip};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PROTOCOL_VERSION: &str = "2025-11-25";
const REPLY_DEADLINE: Duration = Duration::from_secs(60);

pub struct McpClient {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
    next_id: u64,
    notifications: VecDeque<Value>,
    pub capabilities: Value,
    pub writer: String,
}

impl McpClient {
    /// Spawns the server and completes the `initialize` handshake. Panics with the server's
    /// diagnostics if the process does not answer.
    #[track_caller]
    pub fn start(vault: &Path, state: &Path, writer: &str) -> McpClient {
        McpClient::start_with(vault, state, writer, &[])
    }

    /// Like `start`, with more words on the command line.
    #[track_caller]
    pub fn start_with(vault: &Path, state: &Path, writer: &str, extra: &[&str]) -> McpClient {
        let mut child = Command::new(env!("CARGO_BIN_EXE_basa"))
            .arg("mcp")
            .arg("--vault")
            .arg(vault)
            .arg("--writer")
            .arg(writer)
            .args(extra)
            .env("BASA_STATE_DIR", state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn basa mcp");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let mut stderr_pipe = child.stderr.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(l) => {
                        if tx.send(l).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let sink = stderr.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stderr_pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                sink.lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        });
        let mut client = McpClient {
            child,
            stdin,
            lines,
            stderr,
            next_id: 1,
            notifications: VecDeque::new(),
            capabilities: Value::Null,
            writer: writer.to_string(),
        };
        let mut init = client.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "basa-tests", "version": "0" }
            }),
        );
        assert_eq!(
            init.pointer("/result/protocolVersion")
                .and_then(Value::as_str),
            Some(PROTOCOL_VERSION),
            "initialize did not answer protocol {PROTOCOL_VERSION}: {}\n  server stderr: {}",
            clip(&init.to_string(), 800),
            client.stderr_text()
        );
        client.capabilities = init["result"]["capabilities"].take();
        client.notify("notifications/initialized", json!({}));
        client
    }

    pub fn stderr_text(&self) -> String {
        clip(self.stderr.lock().unwrap().trim(), 800)
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin closed");
        let mut line = message.to_string();
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .unwrap_or_else(|e| {
                panic!(
                    "writing to the MCP server failed ({e}); it exited: {:?}\n  stderr: {}",
                    self.child.try_wait().ok().flatten(),
                    self.stderr_text()
                )
            });
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Sends a request and returns the whole JSON-RPC response with the same id.
    #[track_caller]
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            match self.lines.recv_timeout(REPLY_DEADLINE) {
                Ok(line) => {
                    let value: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
                        panic!(
                            "MCP server wrote a line that is not JSON ({e}): {}",
                            clip(&line, 300)
                        )
                    });
                    if value.get("id") == Some(&json!(id)) {
                        return value;
                    }
                    if value.get("id").is_none() && value.get("method").is_some() {
                        self.notifications.push_back(value);
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!(
                    "no answer to {method} within {REPLY_DEADLINE:?}\n  stderr: {}",
                    self.stderr_text()
                ),
                Err(RecvTimeoutError::Disconnected) => panic!(
                    "the MCP server closed standard output before answering {method}; exit: {:?}\n  stderr: {}",
                    self.child.try_wait().ok().flatten(),
                    self.stderr_text()
                ),
            }
        }
    }

    /// Receives a server notification, including ones interleaved with earlier replies.
    #[track_caller]
    pub fn next_notification(&mut self, timeout: Duration) -> Option<Value> {
        if let Some(buffered) = self.notifications.pop_front() {
            return Some(buffered);
        }
        match self.lines.recv_timeout(timeout) {
            Ok(line) => {
                let value: Value = serde_json::from_str(&line).expect("JSON-RPC notification");
                assert!(
                    value.get("id").is_none() && value["method"].is_string(),
                    "{value}"
                );
                Some(value)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                panic!("MCP server closed standard output: {}", self.stderr_text());
            }
        }
    }

    pub fn tools_list(&mut self) -> Vec<String> {
        let response = self.request("tools/list", json!({}));
        response
            .pointer("/result/tools")
            .and_then(Value::as_array)
            .unwrap_or_else(|| {
                panic!(
                    "tools/list has no tools: {}",
                    clip(&response.to_string(), 500)
                )
            })
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_string))
            .collect()
    }

    /// `tools/call`, folded into the same `Reply` the CLI produces.
    #[track_caller]
    pub fn call(&mut self, tool: &str, arguments: Value) -> Reply {
        let response = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        if let Some(error) = response.get("error") {
            return Reply {
                exit: None,
                is_error: None,
                json: error.clone(),
                raw: String::new(),
                stderr: String::new(),
                problem: Some(format!("JSON-RPC error: {}", clip(&error.to_string(), 400))),
            };
        }
        let result = response.get("result").cloned().unwrap_or(Value::Null);
        let structured = result.get("structuredContent").cloned();
        let text = result
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut problem = None;
        let json = if let Some(v) = structured {
            // The compatibility rule: content[0].text is the same JSON.
            match serde_json::from_str::<Value>(&text) {
                Ok(t) if t == v => {}
                _ => problem = Some("content[0].text differs from structuredContent".into()),
            }
            v
        } else {
            problem = Some("no structuredContent in the tool result".into());
            Value::Null
        };
        Reply {
            exit: None,
            is_error: result.get("isError").and_then(Value::as_bool),
            json,
            raw: text,
            stderr: String::new(),
            problem,
        }
    }

    /// SIGKILL, as a crash: the base store must already hold what the reads handed out.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stdin = None;
    }

    /// Closes standard input, which the server must treat as the end of the session, and
    /// returns the exit code.
    pub fn shutdown(mut self) -> Option<i32> {
        self.stdin = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return status.code();
            }
            if std::time::Instant::now() > deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
