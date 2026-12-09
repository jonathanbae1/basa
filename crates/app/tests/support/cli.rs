//! Runs the real `basa` binary and parses its reply (spec/AGENT-API.md sections 2.1, 3.7).

use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One reply of a door: the JSON document plus how the door signalled it.
#[derive(Debug, Clone)]
pub struct Reply {
    /// CLI exit code; `None` for MCP.
    pub exit: Option<i32>,
    /// MCP `isError`; `None` for the CLI.
    pub is_error: Option<bool>,
    /// The reply object (`Value::Null` if the door produced none).
    pub json: Value,
    /// CLI: standard output as received. MCP: the `content[0].text` item.
    pub raw: String,
    /// CLI: standard error. MCP: empty.
    pub stderr: String,
    /// Why `json` is `Null`, or what is wrong with how the reply was framed.
    pub problem: Option<String>,
}

impl Reply {
    pub fn get(&self, pointer: &str) -> &Value {
        self.json.pointer(pointer).unwrap_or(&Value::Null)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.json.get(key).and_then(Value::as_str)
    }

    pub fn outcome(&self) -> Option<&str> {
        self.str("outcome")
    }

    /// The revision of a reply that must carry one (64 lowercase hex characters).
    #[track_caller]
    pub fn rev(&self) -> String {
        let revision = self.revision().unwrap_or_else(|| {
            panic!("the reply has no revision: {}", self.describe());
        });
        assert!(
            revision.len() == 64
                && revision
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "the revision is not 64 lowercase hex characters: {}",
            self.describe()
        );
        revision.to_string()
    }

    pub fn code(&self) -> Option<&str> {
        self.str("code")
    }

    pub fn revision(&self) -> Option<&str> {
        self.str("revision")
    }

    pub fn reason(&self) -> Option<&str> {
        self.get("/detail/reason").as_str()
    }

    pub fn names(&self, pointer: &str) -> Vec<String> {
        self.get(pointer)
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The conflict copy name of a `conflict` reply.
    pub fn conflict_file(&self) -> Option<&str> {
        self.get("/conflict/file").as_str()
    }

    /// Exit code and `isError` that section 3.7 derives from this reply.
    pub fn expected_signal(&self) -> (i32, bool) {
        match (self.outcome(), self.code()) {
            (Some("applied" | "merged"), _) => (0, false),
            (Some("conflict"), _) | (Some("rejected"), Some("conflict")) => (3, true),
            (_, Some("invalid")) => (2, true),
            (_, Some("lock_timeout" | "io" | "internal")) => (1, true),
            (_, Some("read_only" | "over_limit" | "address" | "exists" | "not_found")) => (4, true),
            (None, None) => (0, false),
            _ => (-1, true),
        }
    }

    /// Short text for assertion messages.
    pub fn describe(&self) -> String {
        format!(
            "exit={:?} is_error={:?} problem={:?}\n  json={}\n  stderr={}",
            self.exit,
            self.is_error,
            self.problem,
            clip(&self.json.to_string(), 1500),
            clip(self.stderr.trim(), 600)
        )
    }

    /// Asserts the framing of the door (one JSON document; exit code or `isError` agrees with
    /// the reply) and the `outcome`. For `rejected` replies pass the `code` too.
    #[track_caller]
    pub fn expect(&self, outcome: &str, code: Option<&str>) -> &Self {
        assert!(
            self.problem.is_none() && !self.json.is_null(),
            "no usable reply: {}",
            self.describe()
        );
        assert_eq!(
            self.outcome(),
            Some(outcome),
            "wrong outcome: {}",
            self.describe()
        );
        if let Some(code) = code {
            assert_eq!(self.code(), Some(code), "wrong code: {}", self.describe());
        }
        self.expect_signal();
        self
    }

    /// Asserts a read error (`code`, no `outcome`).
    #[track_caller]
    pub fn expect_error(&self, code: &str) -> &Self {
        assert!(
            self.problem.is_none() && !self.json.is_null(),
            "no usable reply: {}",
            self.describe()
        );
        assert!(
            self.outcome().is_none() && self.code() == Some(code),
            "expected a read error with code {code}: {}",
            self.describe()
        );
        self.expect_signal();
        self
    }

    /// Asserts a successful read (no `outcome`, no `code`).
    #[track_caller]
    pub fn expect_read(&self) -> &Self {
        assert!(
            self.problem.is_none() && !self.json.is_null(),
            "no usable reply: {}",
            self.describe()
        );
        assert!(
            self.outcome().is_none() && self.code().is_none(),
            "expected a successful read: {}",
            self.describe()
        );
        self.expect_signal();
        self
    }

    #[track_caller]
    pub fn expect_signal(&self) -> &Self {
        let (exit, is_error) = self.expected_signal();
        if let Some(actual) = self.exit {
            assert_eq!(
                actual,
                exit,
                "exit code disagrees with the reply: {}",
                self.describe()
            );
        }
        if let Some(actual) = self.is_error {
            assert_eq!(
                actual,
                is_error,
                "isError disagrees with the reply: {}",
                self.describe()
            );
        }
        self
    }
}

pub fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...[{} bytes]", &text[..end], text.len())
}

/// Parses CLI standard output: exactly one JSON document and a newline (section 2.1).
fn parse_stdout(stdout: &str) -> (Value, Option<String>) {
    if stdout.trim().is_empty() {
        return (Value::Null, Some("standard output is empty".into()));
    }
    let mut problem = None;
    if !stdout.ends_with('\n') || stdout.trim_end_matches('\n').contains('\n') {
        problem = Some("standard output is not exactly one line ending in a newline".into());
    }
    match serde_json::from_str::<Value>(stdout.trim()) {
        Ok(v) => (v, problem),
        Err(e) => (
            Value::Null,
            Some(format!("standard output is not JSON: {e}")),
        ),
    }
}

/// A handle on the binary, one vault and one state root.
#[derive(Debug, Clone)]
pub struct Cli {
    pub vault: PathBuf,
    pub state: PathBuf,
    pub scratch: PathBuf,
    pub writer: Option<String>,
}

const CLI_DEADLINE: Duration = Duration::from_secs(120);
/// Arguments longer than this go through a file, so no argv limit decides a test.
const INLINE_LIMIT: usize = 64 * 1024;

impl Cli {
    pub fn writer(&self, name: &str) -> Cli {
        Cli {
            writer: Some(name.to_string()),
            ..self.clone()
        }
    }

    pub fn with_state(&self, state: &Path) -> Cli {
        Cli {
            state: state.to_path_buf(),
            ..self.clone()
        }
    }

    /// Runs `basa <args> --vault <vault>`; `--writer` is added only when `writes`.
    pub fn run_args(&self, args: &[String], writes: bool) -> Reply {
        let mut command = Command::new(env!("CARGO_BIN_EXE_basa"));
        command.args(args);
        command.arg("--vault").arg(&self.vault);
        if writes && let Some(w) = &self.writer {
            command.arg("--writer").arg(w);
        }
        command
            .env("BASA_STATE_DIR", &self.state)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("spawn basa");
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let out_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        });
        let err_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            buf
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("try_wait") {
                break Some(status);
            }
            if started.elapsed() > CLI_DEADLINE {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let stdout = String::from_utf8_lossy(&out_thread.join().unwrap()).into_owned();
        let stderr = String::from_utf8_lossy(&err_thread.join().unwrap()).into_owned();
        let (json, mut problem) = parse_stdout(&stdout);
        let exit = if let Some(s) = status {
            s.code().unwrap_or(-9)
        } else {
            problem = Some(format!("killed after {CLI_DEADLINE:?}"));
            -9
        };
        Reply {
            exit: Some(exit),
            is_error: None,
            json,
            raw: stdout,
            stderr,
            problem,
        }
    }

    pub fn run(&self, args: &[&str]) -> Reply {
        let args: Vec<String> = args.iter().map(std::string::ToString::to_string).collect();
        self.run_args(&args, false)
    }

    pub fn run_write(&self, args: &[&str]) -> Reply {
        let args: Vec<String> = args.iter().map(std::string::ToString::to_string).collect();
        self.run_args(&args, true)
    }

    /// Writes `text` to a scratch file outside the vault and returns its path.
    pub fn scratch_file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.scratch.join(name);
        std::fs::write(&path, text).expect("write scratch file");
        path
    }

    // ---- named commands (AGENT-API section 4) ----

    pub fn read(&self, page: &str) -> Reply {
        self.run(&["page", "read", page])
    }

    pub fn read_blocks(&self, page: &str) -> Reply {
        self.run(&["page", "read", page, "--format", "blocks"])
    }

    pub fn read_revision(&self, page: &str, revision: &str) -> Reply {
        self.run(&["page", "read", page, "--revision", revision])
    }

    pub fn edit_ops(&self, page: &str, base: &str, ops: &Value, resolves: &[&str]) -> Reply {
        let json = ops.to_string();
        let ops_arg = if json.len() > INLINE_LIMIT {
            let p = self.scratch_file(&format!("ops-{}.json", unique_suffix()), &json);
            format!("@{}", p.display())
        } else {
            json
        };
        let mut args: Vec<String> = ["page", "edit", page, "--base-revision", base, "--ops"]
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        args.push(ops_arg);
        for r in resolves {
            args.push("--resolves".into());
            args.push(r.to_string());
        }
        self.run_args(&args, true)
    }

    pub fn edit_content(&self, page: &str, base: &str, content: &str) -> Reply {
        let mut args: Vec<String> = ["page", "edit", page, "--base-revision", base]
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        self.push_content(&mut args, content);
        self.run_args(&args, true)
    }

    pub fn append(&self, page: &str, base: &str, content: &str) -> Reply {
        let mut args: Vec<String> = ["page", "append", page, "--base-revision", base]
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        self.push_content(&mut args, content);
        self.run_args(&args, true)
    }

    pub fn create(&self, title: &str, content: &str) -> Reply {
        let mut args: Vec<String> = ["page", "create", "--title", title]
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        self.push_content(&mut args, content);
        self.run_args(&args, true)
    }

    fn push_content(&self, args: &mut Vec<String>, content: &str) {
        if content.len() > INLINE_LIMIT {
            let p = self.scratch_file(&format!("content-{}.md", unique_suffix()), content);
            args.push("--content-file".into());
            args.push(p.display().to_string());
        } else {
            args.push("--content".into());
            args.push(content.to_string());
        }
    }
}

pub fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}
