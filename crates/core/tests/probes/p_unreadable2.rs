use basa_core::frontmatter::*;
use basa_core::frontmatter_patch::*;
use serde_json::json;
fn main() {
    for (l, file, set) in [
        (
            "in-place new forced key, multi-line value",
            "---\na: 1\n---\n",
            json!({"hideTasks":"line one\n# two\n"}),
        ),
        (
            "whole-block (flow root), forced key, multi-line value",
            "---\n{a: 1}\n---\n",
            json!({"hideTasks":"line one\n# two\n"}),
        ),
        (
            "whole-block, forced key, short multi-line",
            "---\n{a: 1}\n---\n",
            json!({"hideTasks":"a\nb"}),
        ),
        (
            "whole-block, forced key, 60 chars multi-line",
            "---\n{a: 1}\n---\n",
            json!({"hideTasks":format!("{}\n{}", "x".repeat(30), "y".repeat(30))}),
        ),
        (
            "whole-block, ordinary key, same value",
            "---\n{a: 1}\n---\n",
            json!({"zz":"line one\n# two\n"}),
        ),
    ] {
        let p = patch_frontmatter(file.as_bytes(), set.as_object().unwrap());
        let out = String::from_utf8_lossy(&p.bytes).to_string();
        let s = split_frontmatter(&out);
        println!(
            "{l}: whole={} out={:?}\n    read back data={:?} error={:?}",
            p.rewritten_whole,
            out,
            s.data.as_ref().map(|d| serde_json::to_string(d).unwrap()),
            s.error
                .as_ref()
                .map(|e| e.chars().take(60).collect::<String>())
        );
    }
}
