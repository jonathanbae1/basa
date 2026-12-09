use basa_core::page_file::*;
use serde_json::json;
fn main() {
    let cases: Vec<(&str, String)> = vec![
        ("gradient", "linear-gradient(red, blue)".into()),
        ("gradient no paren", "linear-gradient".into()),
        ("gradient open only", "linear-gradient(".into()),
        ("gradient unclosed", "linear-gradient(red".into()),
        ("gradient text after", "linear-gradient(red) x".into()),
        ("repeating", "repeating-linear-gradient(red, blue)".into()),
        ("conic", "conic-gradient(red, blue)".into()),
        ("radial", "radial-gradient(red, blue)".into()),
        ("gradient only", "gradient(red)".into()),
        ("css expression", "expression(alert(1))".into()),
        ("gradient mixed case", "Linear-Gradient(red, blue)".into()),
        (
            "gradient leading space",
            "  linear-gradient(red, blue)  ".into(),
        ),
        ("gradient nbsp", "\u{a0}linear-gradient(red, blue)".into()),
        (
            "gradient 4096",
            format!("linear-gradient({})", "r".repeat(4096 - 17)),
        ),
        (
            "gradient 4097",
            format!("linear-gradient({})", "r".repeat(4097 - 17)),
        ),
        ("gradient with ;", "linear-gradient(red, blue);x".into()),
        ("gradient with {", "linear-gradient(red, blue){".into()),
        ("gradient with url", "linear-gradient(url(x))".into()),
        (
            "gradient with newline",
            "linear-gradient(red,\nblue)".into(),
        ),
        ("path a.png", "a.png".into()),
        ("path a/b.png", "a/b.png".into()),
        ("path leading slash", "/a.png".into()),
        ("path ./a", "./a.png".into()),
        ("path ../a", "../a.png".into()),
        ("path a/../b", "a/../b.png".into()),
        ("path a/..", "a/..".into()),
        ("path ..", "..".into()),
        ("path a..b", "a..b.png".into()),
        ("path ...", "....".into()),
        ("path .", ".".into()),
        ("path colon", "a:b.png".into()),
        ("path colon later", "a/b:c.png".into()),
        ("path C:", "C:/x.png".into()),
        ("scheme http", "http://x".into()),
        ("scheme HTTPS", "HTTPS://x".into()),
        ("scheme ftp", "ftp://x".into()),
        ("scheme mailto", "mailto:x@y".into()),
        ("scheme data", "data:image/png;base64,AA".into()),
        ("scheme javascript", "javascript:alert(1)".into()),
        ("scheme file", "file:///x".into()),
        ("scheme basa", "basa://files/x".into()),
        ("scheme blob", "blob:x".into()),
        ("scheme custom x-y", "x-y:z".into()),
        ("protocol relative", "//x/y.png".into()),
        ("path with spaces edges", "  a.png  ".into()),
        ("path empty", String::new()),
        ("path spaces", "   ".into()),
        ("path 1024", format!("{}.png", "a".repeat(1020))),
        ("path 2048", format!("{}.png", "a".repeat(2044))),
        ("path 4096", format!("{}.png", "a".repeat(4092))),
        ("path 4097", format!("{}.png", "a".repeat(4093))),
        ("path 100", "a".repeat(100)),
        ("path 300", "a".repeat(300)),
        ("path 500", "a".repeat(500)),
        ("path 501", "a".repeat(501)),
        ("path 1000", "a".repeat(1000)),
        ("path 1001", "a".repeat(1001)),
        ("path 1500", "a".repeat(1500)),
        ("path backslash", "a\\b.png".into()),
        ("path newline", "a\nb.png".into()),
        ("path tab", "a\tb.png".into()),
        ("path nul", "a\u{0}b".into()),
        ("path control", "a\u{1}b".into()),
        ("path url-encoded", "a%20b.png".into()),
        ("path query", "a.png?x=1".into()),
        ("path hash", "a.png#x".into()),
        ("path double slash", "a//b.png".into()),
        ("path trailing slash", "a/".into()),
        ("path dot hidden", ".hidden/x.png".into()),
        ("path leading dot", ".a.png".into()),
        ("path hangul", "표지.png".into()),
    ];
    for (l, s) in &cases {
        println!(
            "{l}: {:?} -> {:?}",
            if s.len() > 50 {
                format!("{}…[{}]", &s[..30], s.len())
            } else {
                s.clone()
            },
            valid_cover(&json!(s)).map(|c| if c.len() > 50 {
                format!("{}…[{}]", &c[..30], c.len())
            } else {
                c
            })
        );
    }
    for v in [
        json!(null),
        json!(5),
        json!(true),
        json!(["a"]),
        json!({"a":1}),
    ] {
        println!("{v}: {:?}", valid_cover(&v));
    }
}
