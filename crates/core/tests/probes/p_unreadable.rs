use basa_core::frontmatter::*;
use serde_json::json;
fn main() {
    for (l, v) in [
        ("hash line", "line one\n# two\n"),
        ("plain 2 lines trailing nl", "line one\nline two\n"),
        ("hash line no trailing nl", "line one\n# two"),
        ("dash line", "a\n- b\n"),
        ("colon line", "a\nb: c\n"),
        ("lines no hash", "a\nb\nc"),
        ("long second line", &format!("a\n{}", "b".repeat(60))),
    ] {
        let m = json!({"k": v});
        let out = join_frontmatter(m.as_object().unwrap(), "");
        let s = split_frontmatter(&out);
        println!(
            "{l}: {:?} -> {:?}\n    read back: {:?} error={:?}",
            v,
            out,
            s.data.as_ref().map(|d| serde_json::to_string(d).unwrap()),
            s.error
                .as_ref()
                .map(|e| e.chars().take(70).collect::<String>())
        );
    }
}
