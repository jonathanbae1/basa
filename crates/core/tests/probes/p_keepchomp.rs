use basa_core::frontmatter::*;
use basa_core::frontmatter_patch::*;
use serde_json::json;
fn main() {
    for (l, file, set) in [
        (
            "keep-chomp last entry, add key",
            "---\nt: |+\n  a\n  b\n\n---\n",
            json!({"z":1}),
        ),
        (
            "keep-chomp last entry then comment, add key",
            "---\nt: |+\n  a\n  b\n\n# c\n---\n",
            json!({"z":1}),
        ),
        (
            "keep-chomp middle entry, change other",
            "---\nt: |+\n  a\n  b\n\nu: 1\n---\n",
            json!({"u":2}),
        ),
        (
            "keep-chomp middle entry, remove other",
            "---\nt: |+\n  a\n  b\n\nu: 1\n---\n",
            json!({"u":null}),
        ),
        (
            "keep-chomp first entry removed key before",
            "---\nu: 1\nt: |+\n  a\n  b\n\n---\n",
            json!({"u":null}),
        ),
        (
            "clip last entry, add key",
            "---\nt: |\n  a\n  b\n\n---\n",
            json!({"z":1}),
        ),
    ] {
        let p = patch_frontmatter(file.as_bytes(), set.as_object().unwrap());
        let out = String::from_utf8_lossy(&p.bytes).to_string();
        let a = split_frontmatter(file).data;
        let b = split_frontmatter(&out).data;
        println!(
            "{l}: whole={} out={:?}\n    before t={:?} after t={:?}",
            p.rewritten_whole,
            out,
            a.as_ref().and_then(|d| d.get("t")),
            b.as_ref().and_then(|d| d.get("t"))
        );
    }
}
