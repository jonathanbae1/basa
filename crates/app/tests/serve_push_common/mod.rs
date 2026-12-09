//! Harness of the `serve_push*` tests: a hub (`basa serve`, the real binary) on `127.0.0.1:0` with a
//! device token and an agent token, a JSON client for `POST /v1/push`, and the receipts and journal
//! of the hub read from disk. Hashes come from `support::sha256_hex`, which shares no code with the hub.
#![allow(dead_code)]

use super::serve_common::{
    Resp, add_token, basa, http, init, own_console, serve_cmd, terminate, wait_for,
};
use super::support::{TestVault, sha256_hex, unique_suffix};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// A running hub, started with extra environment variables when a test needs them.
pub struct Hub {
    child: Child,
    pub addr: String,
    stderr_path: PathBuf,
}

impl Hub {
    #[track_caller]
    pub fn start(v: &TestVault, debounce_ms: u64, envs: &[(&str, &str)]) -> Hub {
        let stderr_path = v.scratch().join(format!("hub-{}.err", unique_suffix()));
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
        for (name, value) in envs {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("spawn basa serve");
        let mut stdout = child.stdout.take().unwrap();
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        let deadline = Instant::now() + Duration::from_secs(60);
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
        Hub {
            child,
            addr: started["listening"]
                .as_str()
                .expect("an address")
                .to_string(),
            stderr_path,
        }
    }

    pub fn stderr(&self) -> String {
        std::fs::read_to_string(&self.stderr_path).unwrap_or_default()
    }

    /// Sends a push request and returns whether the hub answered it. A hub that aborts while it
    /// applies the request closes the connection without an answer.
    pub fn push_unanswered(&self, token: &str, body: &Value) -> bool {
        let body = body.to_string();
        let Ok(mut stream) = TcpStream::connect(&self.addr) else {
            return false;
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        let head = format!(
            "POST /v1/push HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.addr,
            body.len()
        );
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body.as_bytes()));
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        !String::from_utf8_lossy(&raw).starts_with("HTTP/1.1 ")
    }

    /// Waits for the process to end and returns how. The hub that aborts leaves no exit code.
    #[track_caller]
    pub fn wait_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = self.child.try_wait().expect("wait for the hub") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the hub did not stop; stderr: {}",
                self.stderr()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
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

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A vault that is a hub, with a device token `mac` and an agent token `agent`.
pub struct Fx {
    pub v: TestVault,
    pub hub: Hub,
    pub token: String,
    pub agent: String,
    pub device: String,
    /// The hub's state directory (receipts, incoming blobs).
    pub state: PathBuf,
}

impl Fx {
    #[track_caller]
    pub fn new(label: &str, files: &[(&str, &[u8])]) -> Fx {
        Fx::with(TestVault::with_files(label, files), 300, &[])
    }

    #[track_caller]
    pub fn with(v: TestVault, debounce_ms: u64, envs: &[(&str, &str)]) -> Fx {
        let state = PathBuf::from(init(&v)["state_dir"].as_str().expect("state_dir"));
        let token = add_token(&v, "mac", false);
        let agent = add_token(&v, "agent", true);
        let (code, listed) = serve_cmd(&v, &["token", "list"]);
        assert_eq!(code, 0);
        let device = listed["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "mac")
            .unwrap()["device"]
            .as_str()
            .unwrap()
            .to_string();
        let hub = Hub::start(&v, debounce_ms, envs);
        Fx {
            v,
            hub,
            token,
            agent,
            device,
            state,
        }
    }

    /// Replaces the running hub with a new process on the same vault.
    #[track_caller]
    pub fn restart(&mut self, debounce_ms: u64, envs: &[(&str, &str)]) {
        let fresh = Hub::start(&self.v, debounce_ms, envs);
        self.hub = fresh;
    }

    pub fn post(&self, path: &str, token: &str, body: &Value) -> Resp {
        http(
            &self.hub.addr,
            "POST",
            path,
            Some(token),
            &[("Content-Type", "application/json")],
            body.to_string().as_bytes(),
            None,
        )
    }

    pub fn push(&self, acked_through: u64, ops: &[Value]) -> Resp {
        self.post(
            "/v1/push",
            &self.token,
            &json!({ "acked_through": acked_through, "ops": ops }),
        )
    }

    /// A push that must be answered `200`; the `results` array.
    #[track_caller]
    pub fn push_ok(&self, acked_through: u64, ops: &[Value]) -> Vec<Value> {
        let response = self.push(acked_through, ops);
        assert_eq!(response.status, 200, "push: {}", response.text());
        response.json()["results"]
            .as_array()
            .expect("results")
            .clone()
    }

    /// Uploads `bytes` as a blob; returns its revision.
    #[track_caller]
    pub fn upload(&self, bytes: &[u8]) -> String {
        let rev = sha256_hex(bytes);
        let response = http(
            &self.hub.addr,
            "PUT",
            &format!("/v1/blobs/{rev}"),
            Some(&self.token),
            &[],
            bytes,
            None,
        );
        assert_eq!(response.status, 204, "upload {rev}: {}", response.text());
        rev
    }

    /// Fetches a blob as a device does; the hub keeps a Markdown revision it hands out.
    #[track_caller]
    pub fn fetch(&self, rev: &str) -> Vec<u8> {
        let response = http(
            &self.hub.addr,
            "GET",
            &format!("/v1/blobs/{rev}"),
            Some(&self.token),
            &[],
            &[],
            None,
        );
        assert_eq!(response.status, 200, "fetch {rev}");
        response.body
    }

    pub fn manifest(&self) -> Value {
        let response = http(
            &self.hub.addr,
            "GET",
            "/v1/manifest",
            Some(&self.token),
            &[],
            &[],
            None,
        );
        assert_eq!(response.status, 200);
        response.json()
    }

    /// Waits until the manifest lists `path` (a direct change the hub's watcher has seen).
    #[track_caller]
    pub fn wait_listed(&self, path: &str, listed: bool) {
        wait_for(
            &format!("{path} listed={listed} in the manifest"),
            30,
            || {
                let manifest = self.manifest();
                let found = manifest["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["path"] == path);
                (found == listed).then_some(())
            },
        );
    }

    /// The receipt file of op `seq_no` of the device, as JSON.
    pub fn receipt(&self, seq_no: u64) -> Option<Value> {
        let path = self
            .state
            .join("sync/receipts")
            .join(&self.device)
            .join(format!("{seq_no:020}.json"));
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn receipt_files(&self) -> Vec<String> {
        let dir = self.state.join("sync/receipts").join(&self.device);
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(std::result::Result::ok)
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

// ---- op builders ----

pub fn id(page: &str) -> Value {
    json!({ "id": page })
}

pub fn at(path: &str) -> Value {
    json!({ "path": path })
}

pub fn put(seq_no: u64, item: Value, path: &str, base: Option<&str>, rev: &str) -> Value {
    json!({ "op": "put", "seq_no": seq_no, "item": item, "path": path, "base": base, "rev": rev })
}

pub fn delete(seq_no: u64, item: Value, base: &str) -> Value {
    json!({ "op": "delete", "seq_no": seq_no, "item": item, "base": base })
}

/// `(item, from, to, base, rev)` for each move.
pub fn moves(seq_no: u64, list: &[(Value, &str, &str, &str, &str)]) -> Value {
    let moves: Vec<Value> = list
        .iter()
        .map(|(item, from, to, base, rev)| json!({ "item": item, "from": from, "to": to, "base": base, "rev": rev }))
        .collect();
    json!({ "op": "moves", "seq_no": seq_no, "moves": moves })
}

/// A page file with a frontmatter id.
pub fn page(id: &str, body: &str) -> String {
    format!("---\nid: {id}\n---\n{body}")
}
