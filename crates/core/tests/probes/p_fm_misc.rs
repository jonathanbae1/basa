use basa_core::frontmatter::*;
use serde_json::{Map, Value, json};
fn obj(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}
fn main() {
    println!("## find_key");
    let cases = vec![
        ("exact", json!({"Title":1,"title":2}), "title"),
        ("exact first key", json!({"title":1,"Title":2}), "Title"),
        ("ci only", json!({"TITLE":1}), "title"),
        ("ci two, first wins?", json!({"TITLE":1,"Title":2}), "title"),
        ("ci two reversed", json!({"Title":1,"TITLE":2}), "title"),
        ("absent", json!({"a":1}), "title"),
        ("unicode ci", json!({"ÉCOLE":1}), "école"),
        ("unicode ci rev", json!({"école":1}), "ÉCOLE"),
        ("ascii-only ci?", json!({"ǅ":1}), "ǆ"),
        ("sharp s", json!({"STRASSE":1}), "straße"),
        ("empty name", json!({"":1}), ""),
        ("empty name absent", json!({"a":1}), ""),
        ("trim?", json!({" title":1}), "title"),
        ("kelvin", json!({"K":1}), "k"),
        ("turkish i", json!({"İ":1}), "i"),
        ("final sigma", json!({"ΟΔΟΣ":1}), "οδος"),
    ];
    for (l, d, n) in cases {
        let m = obj(d);
        println!("{l}: find_key({n:?}) = {:?}", find_key(&m, n));
    }
    println!("## read_tags");
    let tag_cases = vec![
        ("list", json!(["a", "b"])),
        ("list spaces", json!([" a ", "b "])),
        ("list hash", json!(["#a", "#b/c"])),
        ("list dup", json!(["a", "a", "A"])),
        ("string", json!("a")),
        ("string comma", json!("a, b,c")),
        ("string space", json!("a b c")),
        ("string hash space", json!("#a #b")),
        ("string comma+space", json!("a b, c")),
        ("string empty", json!("")),
        ("string spaces", json!("   ")),
        ("string hash only", json!("#")),
        ("hash map", json!({"a":1})),
        ("null", json!(null)),
        ("number", json!(5)),
        ("bool", json!(true)),
        ("list non-strings", json!(["a",1,null,true,["x"],{"y":1}])),
        ("list nested", json!([["a", "b"]])),
        ("list empty strings", json!(["", "  ", "a"])),
        ("list with comma", json!(["a,b", "c"])),
        ("list with space", json!(["a b"])),
        ("slash tags", json!(["a/b", "/a", "a/", "a//b"])),
        ("unicode", json!(["한글", "é", "Å"])),
        ("upper", json!(["Tag", "TAG"])),
        ("hash in middle", json!(["a#b"])),
        ("double hash", json!(["##a"])),
        ("hash space", json!(["# a"])),
        ("dash underscore", json!(["a-b", "a_b", "-a", "_a"])),
        ("numbers", json!(["2024", "1/2"])),
        ("punct", json!(["a.b", "a:b", "a!", "a?"])),
        ("emoji", json!(["🙂"])),
        ("long", json!(["x".repeat(300)])),
        (
            "count",
            json!((0..1200).map(|i| format!("t{i}")).collect::<Vec<_>>()),
        ),
        ("string with #tags", json!("#a, #b")),
        ("newline string", json!("a\nb")),
        ("tab string", json!("a\tb")),
    ];
    for (l, v) in tag_cases {
        let r = read_tags(&v);
        println!(
            "{l}: {} items {}",
            r.len(),
            if r.len() > 12 {
                format!("first={:?} last={:?}", r.first(), r.last())
            } else {
                format!("{r:?}")
            }
        );
    }
    println!("## normalize_tag");
    for t in [
        "a",
        "#a",
        " a ",
        "A",
        "a b",
        "a,b",
        "",
        "#",
        "##a",
        "a/b",
        "a//b",
        "/a",
        "a/",
        "#/a",
        "#a/",
        "a#",
        "한글",
        "É",
        "a\tb",
        "a\nb",
        "\u{a0}a",
        "a-b",
        "1",
        "12/3",
        "a.b",
        "#a b",
        "\u{200b}a",
        "a\u{200b}",
        "ǅ",
        "İ",
        "ß",
        "A/B/C",
        "#A",
        "a/ b",
        "a /b",
    ] {
        println!("normalize_tag({t:?}) = {:?}", normalize_tag(t));
    }
}
