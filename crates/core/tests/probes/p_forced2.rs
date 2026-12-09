use basa_core::page_file::*;
use serde_json::{Map, Value, json};
fn main() {
    let long = "x".repeat(100);
    let strs = [
        "abc",
        "12345",
        "",
        "a b",
        "a:b",
        "a\"b",
        "a\\b",
        "a\nb",
        "a\n",
        "\na",
        "a\tb",
        "a\rb",
        "a\u{0}b",
        "a\u{7f}b",
        "a\u{85}b",
        "a\u{2028}b",
        "한글",
        "é",
        "🙂",
        "'q'",
        "#x",
        "- x",
        "true",
        "null",
        "~",
        "0x1f",
        "1e3",
        " lead",
        "trail ",
        "a'b",
        long.as_str(),
        "\u{1}",
        "\u{1b}",
        "a\u{a0}b",
        "\u{feff}",
        "\\",
        "\"",
        "a/b",
        "i",
        "i0",
        "A",
        "abc_12-X",
        "Qk3_x9Lm-0aBcD2e",
    ];
    for k in ["id", "order", "favorite", "hideTasks", "title"] {
        println!("## key {k}");
        for s in &strs {
            let mut m = Map::new();
            m.insert("a".into(), json!(1));
            m.insert(k.into(), json!(s));
            let out = render_page_text(m, None, "B");
            let body = out
                .strip_prefix("---\n")
                .unwrap()
                .strip_suffix("---\nB")
                .unwrap()
                .to_string();
            let short = if body.len() > 90 {
                format!("{}…", &body[..60])
            } else {
                body
            };
            println!(
                "   {:?} -> {:?}",
                if s.len() > 20 {
                    format!("{}…", &s[..10])
                } else {
                    s.to_string()
                },
                short
            );
        }
    }
}
