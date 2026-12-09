//! The write-back probe corpus, `spec/fixtures/probes/`: 50 cases in four byte variants.

use super::{Block, Cli, Reply, TestVault, blocks_of, fixture, replace_op, sha256_hex};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const VARIANTS: [&str; 4] = ["lf", "crlf", "bom", "noeol"];
pub const PAGE: &str = "probe.md";
pub const REPLACEMENT: &str = "EDITED";

#[derive(Debug, Clone)]
pub struct Case {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub name: String,
    pub lossy: bool,
    pub feature: Option<String>,
    pub find: String,
    pub replace: String,
}

pub struct Probe {
    pub variant: String,
    pub bytes: Vec<u8>,
    pub cases: Vec<Case>,
}

pub fn load(variant: &str) -> Probe {
    let dir = fixture("probes");
    let bytes = std::fs::read(dir.join(format!("probe-{variant}.md"))).expect("probe file");
    let index: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(dir.join(format!("probe-{variant}-index.json")))
            .expect("probe index"),
    )
    .expect("index json");
    let edits: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("edits.json")).expect("edits.json"))
            .expect("edits json");
    let by_id: BTreeMap<u64, &Value> = edits
        .iter()
        .map(|e| (e["case_id"].as_u64().expect("case_id"), e))
        .collect();
    let cases = index
        .iter()
        .map(|c| {
            let id = c["id"].as_u64().unwrap();
            let edit = by_id[&id];
            Case {
                id: id as usize,
                start: c["start"].as_u64().unwrap() as usize,
                end: c["end"].as_u64().unwrap() as usize,
                name: c["name"].as_str().unwrap().to_string(),
                lossy: c["lossy"].as_bool().unwrap(),
                feature: c["feature"].as_str().map(str::to_string),
                find: edit["find"].as_str().unwrap().to_string(),
                replace: edit["replace"].as_str().unwrap().to_string(),
            }
        })
        .collect();
    Probe {
        variant: variant.to_string(),
        bytes,
        cases,
    }
}

impl Probe {
    /// The text of the case as written in the file, line endings as LF.
    pub fn case_text(&self, case: &Case) -> String {
        String::from_utf8(self.bytes[case.start..case.end].to_vec())
            .expect("probe cases are UTF-8")
            .replace("\r\n", "\n")
    }

    /// A one-file vault holding this variant, and its CLI.
    pub fn vault(&self, label: &str) -> (TestVault, Cli) {
        let v = TestVault::with_files(label, &[(PAGE, self.bytes.as_slice())]);
        let cli = v.cli_as("probe");
        (v, cli)
    }
}

/// The block of the case that holds `case.find`: among the blocks whose range overlaps the
/// case's byte range, the first whose Markdown contains it.
pub fn block_for<'a>(blocks: &'a [Block], case: &Case) -> Result<&'a Block, String> {
    blocks
        .iter()
        .find(|b| b.range.0 < case.end && b.range.1 > case.start && b.markdown.contains(&case.find))
        .ok_or_else(|| {
            format!(
                "case {} ({}): no block overlapping [{}, {}) contains {:?}; blocks: {:?}",
                case.id,
                case.name,
                case.start,
                case.end,
                case.find,
                blocks
                    .iter()
                    .map(|b| (b.index, b.range, b.markdown.clone()))
                    .collect::<Vec<_>>()
            )
        })
}

/// `replace` of `block` by `markdown`, addressed with the address `page read` handed out. If
/// the heading path matches several sections the reply is `address` / `ambiguous` with
/// candidates (AGENT-API 3.4); the agent then adds the `occurrence` of the candidate that is
/// this block and sends the same operation again.
pub fn replace_block(cli: &Cli, base: &str, block: &Block, markdown: &str) -> Reply {
    let send = |address: &Value| {
        cli.edit_ops(
            PAGE,
            base,
            &json!([replace_op(address.clone(), markdown)]),
            &[],
        )
    };
    let reply = send(&block.address);
    if reply.code() == Some("address") && reply.reason() == Some("ambiguous") {
        let occurrence = reply
            .get("/detail/candidates")
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c.get("block_index").and_then(Value::as_u64) == Some(block.index as u64))
            .and_then(|c| c.get("occurrence").cloned());
        if let (Some(occurrence), Some(map)) = (occurrence, block.address.as_object()) {
            let mut address = map.clone();
            address.insert("occurrence".into(), occurrence);
            return send(&Value::Object(address));
        }
    }
    reply
}

/// The probe file's revision as the tests compute it.
pub fn revision_of(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

pub fn read_blocks_checked(cli: &Cli, bytes: &[u8]) -> Result<(Vec<Block>, String), String> {
    let read = cli.read_blocks(PAGE);
    if read.problem.is_some() || read.exit != Some(0) || read.json.get("blocks").is_none() {
        return Err(format!(
            "page read --format blocks failed: {}",
            read.describe()
        ));
    }
    let revision = read.revision().unwrap_or("").to_string();
    if revision != revision_of(bytes) {
        return Err(format!(
            "the revision {revision} is not the SHA-256 of the file {}",
            revision_of(bytes)
        ));
    }
    Ok((blocks_of(&read), revision))
}
