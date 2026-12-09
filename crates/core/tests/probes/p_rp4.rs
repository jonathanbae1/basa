include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    for (l, t) in [
        ("tab inner", "a\tb"),
        ("two tabs", "a\t\tb"),
        ("sp tab sp", "a \t b"),
        ("vt", "a\u{b}b"),
        ("ff", "a\u{c}b"),
        ("nel", "a\u{85}b"),
        ("cr", "a\rb"),
        ("crlf", "a\r\nb"),
        ("lf cr lf", "a\n\r\nb"),
        ("nl tab nl", "a\n\tb"),
        ("tab edge", "\tx\t"),
        ("nl edge", "\nx\n"),
        ("two nl edge", "\n\nx\n\n"),
        ("tabs only", "\t\t"),
        ("nl tab only", "\n\t\n"),
        ("nbsp mid", "a\u{a0}b"),
        ("ls", "a\u{2028}b"),
        ("vt only", "\u{b}"),
        ("nel only", "\u{85}"),
        ("nbsp only", "\u{a0}"),
        ("ideographic space only", "\u{3000}"),
        ("zwsp only", "\u{200b}"),
        ("bom only", "\u{feff}"),
        ("zwsp x", "\u{200b}x"),
    ] {
        let yaml = format!("---\ntitle: {}\n---\n", serde_json::to_string(t).unwrap());
        cp(l, &yaml);
    }
}
