//! Shared harness for the integration tests that drive the real `basa` binary.
//!
//! Everything here drives the real binary (`CARGO_BIN_EXE_basa`) through its CLI or its
//! MCP server, as spec/AGENT-API.md defines them. Nothing here is a hook in production code:
//! hashes, loss detection and expected bytes are computed independently by the tests.
//!
//! Each test file declares `mod support;` and uses a different subset, hence `dead_code`.
#![allow(dead_code, unused_imports)]

pub mod cli;
pub mod example;
pub mod loss;
pub mod mcp;
pub mod probes;
pub mod sha256;

pub use cli::{Cli, Reply, clip, unique_suffix};
pub use mcp::McpClient;
pub use sha256::sha256_hex;

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn fixture(rel: &str) -> PathBuf {
    repo_root().join("spec/fixtures").join(rel)
}

/// A temporary directory removed on drop (set `BASA_KEEP_TEST_DIRS=1` to keep it).
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(label: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("basa-test-{}-{label}", unique_suffix()));
        fs::create_dir_all(&path).expect("create temp dir");
        TempDir {
            path: path.canonicalize().expect("canonicalize temp dir"),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if std::env::var_os("BASA_KEEP_TEST_DIRS").is_none() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// A vault in a temporary directory, with its own `BASA_STATE_DIR` outside the vault
/// (ST-1), so no test shares base store, journal, index or history with another.
pub struct TestVault {
    tmp: TempDir,
    pub vault: PathBuf,
    pub state: PathBuf,
}

impl TestVault {
    pub fn empty(label: &str) -> TestVault {
        let tmp = TempDir::new(label);
        let vault = tmp.path.join("vault");
        let state = tmp.path.join("state");
        fs::create_dir_all(&vault).unwrap();
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(tmp.path.join("scratch")).unwrap();
        TestVault { tmp, vault, state }
    }

    /// A vault holding exactly these files (vault-relative path, bytes).
    pub fn with_files(label: &str, files: &[(&str, &[u8])]) -> TestVault {
        let v = TestVault::empty(label);
        for (rel, bytes) in files {
            v.write(rel, bytes);
        }
        v
    }

    /// A vault that is a copy of a fixture directory.
    pub fn from_dir(label: &str, source: &Path) -> TestVault {
        let v = TestVault::empty(label);
        copy_dir(source, &v.vault);
        v
    }

    pub fn scratch(&self) -> PathBuf {
        self.tmp.path.join("scratch")
    }

    /// Another state root outside the vault (the two-state-root case, R1).
    pub fn extra_state(&self, name: &str) -> PathBuf {
        let p = self.tmp.path.join(format!("state-{name}"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    pub fn cli(&self) -> Cli {
        Cli {
            vault: self.vault.clone(),
            state: self.state.clone(),
            scratch: self.scratch(),
            writer: None,
        }
    }

    pub fn cli_as(&self, writer: &str) -> Cli {
        self.cli().writer(writer)
    }

    #[track_caller]
    pub fn mcp(&self, writer: &str) -> McpClient {
        McpClient::start(&self.vault, &self.state, writer)
    }

    /// The person's grant of schema changes to `writer` on this device: its entry in
    /// `<state root>/writers.json`, the only place a CLI or `basa mcp` writer gets it.
    pub fn grant_schema(&self, writer: &str) {
        let file = self.state.join("writers.json");
        let mut config: Value = std::fs::read_to_string(&file).ok().map_or_else(
            || json!({ "writers": {} }),
            |text| serde_json::from_str(&text).unwrap(),
        );
        config["writers"][writer] = json!({ "schema": true });
        std::fs::create_dir_all(&self.state).unwrap();
        std::fs::write(&file, config.to_string()).unwrap();
    }

    /// An MCP server whose writer the person granted schema changes.
    #[track_caller]
    pub fn mcp_granted(&self, writer: &str) -> McpClient {
        self.grant_schema(writer);
        McpClient::start(&self.vault, &self.state, writer)
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.vault.join(rel)
    }

    pub fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.path(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, bytes).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    pub fn read_bytes(&self, rel: &str) -> Vec<u8> {
        fs::read(self.path(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
    }

    pub fn read_text(&self, rel: &str) -> String {
        String::from_utf8(self.read_bytes(rel))
            .unwrap_or_else(|e| panic!("{rel} is not UTF-8: {e}"))
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    /// SHA-256 of a vault file's bytes (its revision).
    pub fn hash(&self, rel: &str) -> String {
        sha256_hex(&self.read_bytes(rel))
    }

    /// Names in a vault directory (`""` is the root) that are conflict copies.
    pub fn conflict_copies(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path(dir))
            .unwrap()
            .filter_map(std::result::Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(" (conflict ") && n.ends_with(".md"))
            .collect();
        names.sort();
        names
    }

    /// Every file under the vault root: relative path to SHA-256.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        walk_files(&self.vault, &self.vault, &mut out);
        out
    }
}

fn walk_files(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir)
        .unwrap()
        .filter_map(std::result::Result::ok)
    {
        let path = entry.path();
        if path.is_dir() {
            walk_files(root, &path, out);
        } else {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, sha256_hex(&fs::read(&path).unwrap()));
        }
    }
}

pub fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from)
        .unwrap()
        .filter_map(std::result::Result::ok)
    {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses `YYYY-MM-DDTHH:MM:SSZ`.
pub fn parse_utc(stamp: &str) -> SystemTime {
    let b = stamp.as_bytes();
    assert!(
        b.len() == 20 && b[10] == b'T' && b[19] == b'Z',
        "bad UTC stamp {stamp}"
    );
    let n = |a: usize, z: usize| stamp[a..z].parse::<i64>().expect("digits");
    let secs = days_from_civil(n(0, 4), n(5, 7), n(8, 10)) * 86400
        + n(11, 13) * 3600
        + n(14, 16) * 60
        + n(17, 19);
    UNIX_EPOCH + Duration::from_secs(secs as u64)
}

/// Sets a file's modification time; git does not keep them, so tests set them (FORMAT, DUP).
pub fn set_mtime(path: &Path, stamp: &str) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("open {} to set its mtime: {e}", path.display()));
    file.set_modified(parse_utc(stamp)).expect("set_modified");
}

// ---- block lists (`page read --format blocks`, AGENT-API section 4.2) ----

#[derive(Debug, Clone)]
pub struct Block {
    pub index: usize,
    pub kind: String,
    pub block_id: Option<String>,
    pub address: Value,
    pub markdown: String,
    pub range: (usize, usize),
    pub grouped: bool,
}

/// The `blocks` of a read reply; panics with the reply if it has none.
#[track_caller]
pub fn blocks_of(reply: &Reply) -> Vec<Block> {
    reply.expect_read();
    let list = reply
        .json
        .get("blocks")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("the read reply has no blocks array: {}", reply.describe()));
    list.iter()
        .map(|b| {
            let range = b.get("range").and_then(Value::as_array);
            let at = |i: usize| {
                range
                    .and_then(|r| r.get(i))
                    .and_then(Value::as_u64)
                    .unwrap_or_else(|| panic!("block without a range: {b}"))
                    as usize
            };
            Block {
                index: b.get("index").and_then(Value::as_u64).expect("block index") as usize,
                kind: b
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                block_id: b
                    .get("block_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                address: b.get("address").cloned().unwrap_or(Value::Null),
                markdown: b
                    .get("markdown")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .replace("\r\n", "\n"),
                range: (at(0), at(1)),
                grouped: b.get("grouped").and_then(Value::as_bool).unwrap_or(false),
            }
        })
        .collect()
}

/// The block whose `address` is `{heading_path, index}` (index `None`: the heading itself).
#[track_caller]
pub fn block_at<'a>(blocks: &'a [Block], heading_path: &[&str], index: Option<usize>) -> &'a Block {
    blocks
        .iter()
        .find(|b| {
            let path: Vec<&str> = b
                .address
                .get("heading_path")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            path == heading_path
                && b.address
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|i| i as usize)
                    == index
        })
        .unwrap_or_else(|| panic!("no block at {heading_path:?} index {index:?} in {blocks:#?}"))
}

pub fn target(heading_path: &[&str], index: Option<usize>) -> Value {
    match index {
        Some(i) => json!({ "heading_path": heading_path, "index": i }),
        None => json!({ "heading_path": heading_path }),
    }
}

pub fn replace_op(target: Value, markdown: &str) -> Value {
    json!({ "op": "replace", "target": target, "markdown": markdown })
}

// ---- one scenario over both doors ----

/// What a scenario needs from a door; implemented for the CLI and the MCP client so a check
/// can be written once and run through each (AGENT-API section 2: same arguments, same reply).
pub trait Door {
    fn label(&self) -> &'static str;
    fn door_read(&mut self, page: &str, format: &str) -> Reply;
    fn door_edit_ops(&mut self, page: &str, base: &str, ops: &Value) -> Reply;
    fn door_edit_content(&mut self, page: &str, base: &str, content: &str) -> Reply;
    fn door_create(&mut self, title: &str, content: &str) -> Reply;
}

impl Door for Cli {
    fn label(&self) -> &'static str {
        "cli"
    }
    fn door_read(&mut self, page: &str, format: &str) -> Reply {
        self.run(&["page", "read", page, "--format", format])
    }
    fn door_edit_ops(&mut self, page: &str, base: &str, ops: &Value) -> Reply {
        self.edit_ops(page, base, ops, &[])
    }
    fn door_edit_content(&mut self, page: &str, base: &str, content: &str) -> Reply {
        self.edit_content(page, base, content)
    }
    fn door_create(&mut self, title: &str, content: &str) -> Reply {
        self.create(title, content)
    }
}

impl Door for McpClient {
    fn label(&self) -> &'static str {
        "mcp"
    }
    fn door_read(&mut self, page: &str, format: &str) -> Reply {
        self.call("read_page", json!({ "page": page, "format": format }))
    }
    fn door_edit_ops(&mut self, page: &str, base: &str, ops: &Value) -> Reply {
        self.call(
            "edit_page",
            json!({ "page": page, "base_revision": base, "ops": ops }),
        )
    }
    fn door_edit_content(&mut self, page: &str, base: &str, content: &str) -> Reply {
        self.call(
            "edit_page",
            json!({ "page": page, "base_revision": base, "content": content }),
        )
    }
    fn door_create(&mut self, title: &str, content: &str) -> Reply {
        self.call("create_page", json!({ "title": title, "content": content }))
    }
}
