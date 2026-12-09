//! Harness of the `serve_*` tests: runs the real `basa serve` as a child process on `127.0.0.1:0`
//! and talks to it over plain HTTP with a small client of its own (the hub is the subject, so the
//! client shares no code with it). Hashes come from `support::sha256_hex`, an independent SHA-256.
#![allow(dead_code)]

use super::support::{TestVault, sha256_hex};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub fn basa() -> Command {
    Command::new(env!("CARGO_BIN_EXE_basa"))
}

/// Gives a hub that `terminate` will stop its own console (without a window). On Windows the stop is a Ctrl+C sent to
/// the console the hub runs in, so the hub must not share the test's.
pub fn own_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Asks the hub to stop the way a service manager does: SIGTERM on Unix, Ctrl+Break in the hub's console on Windows.
pub fn terminate(child: &Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .arg("-TERM")
            .arg(child.id().to_string())
            .status();
    }
    #[cfg(windows)]
    {
        use std::sync::Mutex;
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn FreeConsole() -> i32;
            fn AttachConsole(process_id: u32) -> i32;
            fn SetConsoleCtrlHandler(
                handler: unsafe extern "system" fn(u32) -> i32,
                add: i32,
            ) -> i32;
            fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
        }
        unsafe extern "system" fn handled(_event: u32) -> i32 {
            1
        }
        // a console belongs to the whole process, so tests that run side by side must take turns
        static CONSOLE: Mutex<()> = Mutex::new(());
        let _turn = CONSOLE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: plain console calls; the test process handles the event itself while attached to the hub's console,
        // so the event stops only the hub, and gets its own console state back afterwards.
        unsafe {
            FreeConsole();
            if AttachConsole(child.id()) != 0 {
                SetConsoleCtrlHandler(handled, 1);
                GenerateConsoleCtrlEvent(1, 0); // CTRL_BREAK_EVENT to every process on the console
                std::thread::sleep(Duration::from_millis(200));
                FreeConsole();
                SetConsoleCtrlHandler(handled, 0);
            }
        }
    }
}

/// `basa serve <args> --vault <dir>` to completion: exit code and the JSON reply (or `Null`).
pub fn serve_cmd(v: &TestVault, args: &[&str]) -> (i32, Value) {
    let out = basa()
        .arg("serve")
        .args(args)
        .arg("--vault")
        .arg(&v.vault)
        .env("BASA_STATE_DIR", &v.state)
        .stdin(Stdio::null())
        .output()
        .expect("run basa serve");
    let json = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    (out.status.code().unwrap_or(-1), json)
}

/// `serve init`, which must succeed.
#[track_caller]
pub fn init(v: &TestVault) -> Value {
    let (code, reply) = serve_cmd(v, &["init"]);
    assert_eq!(code, 0, "serve init: {reply}");
    reply
}

/// `serve token add <name>`; returns the token.
#[track_caller]
pub fn add_token(v: &TestVault, name: &str, agent: bool) -> String {
    let mut args = vec!["token", "add", name];
    if agent {
        args.push("--agent");
    }
    let (code, reply) = serve_cmd(v, &args);
    assert_eq!(code, 0, "token add {name}: {reply}");
    reply["token"].as_str().expect("a token").to_string()
}

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "status {} body is not JSON ({e}): {}",
                self.status,
                self.text()
            )
        })
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn dechunk(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = find(raw, b"\r\n") else {
            return out;
        };
        let size = usize::from_str_radix(std::str::from_utf8(&raw[..line_end]).unwrap().trim(), 16)
            .unwrap_or(0);
        raw = &raw[line_end + 2..];
        if size == 0 || raw.len() < size {
            return out;
        }
        out.extend_from_slice(&raw[..size]);
        raw = raw.get(size + 2..).unwrap_or_default();
    }
}

/// One HTTP/1.1 request on a fresh connection. `declared_length` overrides the `Content-Length`
/// of the body (a request that promises a body it never sends).
pub fn http(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: &[u8],
    declared_length: Option<usize>,
) -> Resp {
    request(
        addr,
        method,
        path,
        token,
        headers,
        body,
        declared_length,
        false,
    )
}

/// A request whose body stops short of its `Content-Length`, after which the client closes its
/// sending side, as a dropped connection does.
pub fn http_cut_short(
    addr: &str,
    path: &str,
    token: &str,
    body: &[u8],
    declared_length: usize,
) -> Resp {
    request(
        addr,
        "PUT",
        path,
        Some(token),
        &[],
        body,
        Some(declared_length),
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn request(
    addr: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: &[u8],
    declared_length: Option<usize>,
    half_close: bool,
) -> Resp {
    let mut stream = TcpStream::connect(addr).unwrap_or_else(|e| panic!("connect {addr}: {e}"));
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if let Some(token) = token {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() || declared_length.is_some() || method == "POST" || method == "PUT" {
        head.push_str(&format!(
            "Content-Length: {}\r\n",
            declared_length.unwrap_or(body.len())
        ));
    }
    head.push_str("\r\n");
    // a server that answers early and closes may reset the connection while the body is written
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body));
    if half_close {
        let _ = stream.shutdown(std::net::Shutdown::Write);
    }
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = find(&raw, b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no response head: {:?}", String::from_utf8_lossy(&raw)));
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let rest = &raw[split + 4..];
    let chunked = headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && v.eq_ignore_ascii_case("chunked")
    });
    Resp {
        status,
        headers,
        body: if chunked {
            dechunk(rest)
        } else {
            rest.to_vec()
        },
    }
}

/// A running `basa serve`.
pub struct Server {
    child: Child,
    pub addr: String,
    pub epoch: String,
    stderr_path: std::path::PathBuf,
}

impl Server {
    /// Starts the hub of `v` (which must be initialized) with a short git quiet period.
    #[track_caller]
    pub fn start(v: &TestVault) -> Server {
        Server::start_with_debounce(v, 300)
    }

    /// Starts the hub with the git quiet period `debounce_ms` long.
    #[track_caller]
    pub fn start_with_debounce(v: &TestVault, debounce_ms: u64) -> Server {
        let stderr_path = v
            .scratch()
            .join(format!("serve-{}.err", super::support::unique_suffix()));
        let mut command = basa();
        own_console(&mut command)
            .arg("serve")
            .args([
                "--listen",
                "127.0.0.1:0",
                "--git-debounce-ms",
                &debounce_ms.to_string(),
            ])
            .arg("--vault")
            .arg(&v.vault)
            .env("BASA_STATE_DIR", &v.state)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&stderr_path).unwrap());
        let mut child = command.spawn().expect("spawn basa serve");
        let mut stdout = child.stdout.take().unwrap();
        let mut line = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut byte = [0u8; 1];
        while Instant::now() < deadline {
            match stdout.read(&mut byte) {
                Ok(1) if byte[0] == b'\n' => break,
                Ok(1) => line.push(byte[0]),
                _ => break,
            }
        }
        let started: Value = serde_json::from_slice(&line).unwrap_or_else(|_| {
            let _ = child.kill();
            panic!(
                "basa serve printed no listening line ({:?}); stderr: {}",
                String::from_utf8_lossy(&line),
                std::fs::read_to_string(&stderr_path).unwrap_or_default()
            )
        });
        Server {
            child,
            addr: started["listening"]
                .as_str()
                .expect("an address")
                .to_string(),
            epoch: started["epoch"].as_str().expect("an epoch").to_string(),
            stderr_path,
        }
    }

    pub fn stderr(&self) -> String {
        std::fs::read_to_string(&self.stderr_path).unwrap_or_default()
    }

    pub fn get(&self, path: &str, token: Option<&str>) -> Resp {
        http(&self.addr, "GET", path, token, &[], &[], None)
    }

    pub fn put(&self, path: &str, token: Option<&str>, body: &[u8]) -> Resp {
        http(&self.addr, "PUT", path, token, &[], body, None)
    }

    pub fn post(&self, path: &str, token: Option<&str>, body: &[u8]) -> Resp {
        http(
            &self.addr,
            "POST",
            path,
            token,
            &[("Content-Type", "application/json")],
            body,
            None,
        )
    }

    /// `POST /v1/call/<tool>` with JSON arguments.
    pub fn call(&self, token: &str, tool: &str, arguments: &Value) -> Resp {
        self.post(
            &format!("/v1/call/{tool}"),
            Some(token),
            arguments.to_string().as_bytes(),
        )
    }

    pub fn manifest(&self, token: &str) -> Value {
        let response = self.get("/v1/manifest", Some(token));
        assert_eq!(response.status, 200, "{}", response.text());
        response.json()
    }

    /// Ends the process the way a service manager does and waits for it.
    pub fn stop(mut self) -> String {
        terminate(&self.child);
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stderr()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Polls `check` until it returns `Some`, or panics with `what` after `seconds`.
#[track_caller]
pub fn wait_for<T>(what: &str, seconds: u64, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "timed out after {seconds}s waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Lines of `git -C <dir> <args>`.
#[track_caller]
pub fn git(dir: &Path, args: &[&str]) -> Vec<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

pub fn entry<'a>(manifest: &'a Value, path: &str) -> Option<&'a Value> {
    manifest["entries"]
        .as_array()?
        .iter()
        .find(|e| e["path"] == path)
}

pub fn hash(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// Every file of the vault by path with its SHA-256, without `.git`, which the hub's own commits
/// change.
pub fn files(v: &TestVault) -> std::collections::BTreeMap<String, String> {
    let mut all = v.snapshot();
    all.retain(|path, _| !path.starts_with(".git/"));
    all
}
