use basa_core::page_file::*;
use serde_json::json;
fn main() {
    for (l, s) in [
        ("hangul 500", "한".repeat(500)),
        ("hangul 501", "한".repeat(501)),
        ("astral 250", "𠀀".repeat(250)),
        ("astral 251", "𠀀".repeat(251)),
        ("bytes 500 multi", "é".repeat(250)),
        ("bytes 501 multi", "é".repeat(251)),
        ("pad 500+2 spaces", format!(" {} ", "a".repeat(500))),
        ("pad 501+2", format!(" {} ", "a".repeat(501))),
    ] {
        println!(
            "{l}: {:?}",
            valid_cover(&json!(s)).map(|c| (c.chars().count(), c.encode_utf16().count()))
        );
    }
    for (l, s) in [
        ("a.b..c", "a.b..c"),
        ("..a", "..a"),
        ("a..", "a.."),
        ("a/./b", "a/./b"),
        ("a/.../b", "a/.../b"),
        ("scheme-like after slash", "/a:b"),
        ("scheme single letter", "a:"),
        ("digit start", "1a:b"),
        ("plus scheme", "a+b:c"),
        ("dot scheme", "a.b:c"),
        ("colon first", ":a"),
        ("tab then scheme", "\thttp://x"),
        ("scheme with space", "ht tp://x"),
        ("uppercase path", "A/B.PNG"),
    ] {
        println!("{l}: {s:?} -> {:?}", valid_cover(&json!(s)));
    }
}
