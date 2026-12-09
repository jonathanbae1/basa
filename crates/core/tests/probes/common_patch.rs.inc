use basa_core::frontmatter::*;
use basa_core::frontmatter_patch::*;
use serde_json::{json, Value};

fn esc(b: &[u8]) -> String { format!("{:?}", String::from_utf8_lossy(b)) }
fn run(label: &str, file: &str, set: Value) {
    let setm = set.as_object().unwrap().clone();
    let p = patch_frontmatter(file.as_bytes(), &setm);
    // decline reason via internal path
    let split = split_frontmatter(file.trim_start_matches('\u{feff}'));
    let reason = match &split.data {
        Some(before) => {
            let after = apply(before, &setm);
            let parts = HeadParts::new(&split.head);
            match patch_yaml(&split.yaml, before, &after, &parts) { Ok(_) => "in-place".to_string(), Err(d) => format!("DECLINE {d:?}") }
        }
        None => if split.error.is_some() { "unreadable".into() } else { "no frontmatter".into() },
    };
    println!("## {label}\n  in : {}\n  set: {}\n  out: {}\n  whole={} [{}]", esc(file.as_bytes()), serde_json::to_string(&setm).unwrap(), esc(&p.bytes), p.rewritten_whole, reason);
}
