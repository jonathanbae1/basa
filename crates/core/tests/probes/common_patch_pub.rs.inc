use basa_core::frontmatter_patch::*;
use serde_json::{json, Value};

fn esc(b: &[u8]) -> String { format!("{:?}", String::from_utf8_lossy(b)) }
fn run(label: &str, file: &str, set: Value) {
    let setm = set.as_object().unwrap().clone();
    let p = patch_frontmatter(file.as_bytes(), &setm);
    println!("## {label}\n  in : {}\n  set: {}\n  out: {}\n  whole={}", esc(file.as_bytes()), serde_json::to_string(&setm).unwrap(), esc(&p.bytes), p.rewritten_whole);
}
