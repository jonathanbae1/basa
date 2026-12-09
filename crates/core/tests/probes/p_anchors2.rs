use basa_core::anchors::*;
use basa_core::model::*;
use serde_json::{Value, json};
fn node(v: Value) -> DocNode {
    serde_json::from_value(v).unwrap()
}
fn h(text: &str, level: u64) -> Value {
    json!({"type":"heading","attrs":{"level":level},"content":[{"type":"text","text":text}]})
}
fn hn(text: &str) -> Value {
    json!({"type":"heading","content":[{"type":"text","text":text}]})
}
fn p(text: &str) -> Value {
    json!({"type":"paragraph","content":[{"type":"text","text":text}]})
}
fn kinds(r: Option<DocNode>) -> String {
    r.map_or("None".into(), |d| {
        d.children()
            .iter()
            .map(|c| format!("{}:{}", c.kind, basa_core::doc::inline_text(c)))
            .collect::<Vec<_>>()
            .join(" | ")
    })
}
fn main() {
    let d = node(json!({"type":"doc","content":[hn("NL"),p("x"),h("H1",1),p("y")]}));
    println!("no-level start then h1: {}", kinds(anchor_slice(&d, "nl")));
    let d = node(
        json!({"type":"doc","content":[h("S",2),p("x"),hn("NoLevel"),p("y"),h("H3",3),h("H2",2),p("z")]}),
    );
    println!("h2 then no-level heading: {}", kinds(anchor_slice(&d, "s")));
    let d = node(json!({"type":"doc","content":[h("S",1),p("x"),hn("NoLevel"),p("y")]}));
    println!("h1 then no-level heading: {}", kinds(anchor_slice(&d, "s")));
    let d = node(
        json!({"type":"doc","content":[json!({"type":"heading","attrs":{"level":"2"},"content":[{"type":"text","text":"Str"}]}),p("x"),h("H3",3), h("H2",2),p("end")]}),
    );
    println!("string level: {}", kinds(anchor_slice(&d, "str")));
    let d = node(
        json!({"type":"doc","content":[json!({"type":"heading","attrs":{"level":2.5},"content":[{"type":"text","text":"F"}]}),p("x"),h("H3",3), h("H2",2),p("end")]}),
    );
    println!("float level 2.5: {}", kinds(anchor_slice(&d, "f")));
    let d = node(json!({"type":"doc","content":[h("L0",0),p("x"),h("H1",1),p("y")]}));
    println!("level 0: {}", kinds(anchor_slice(&d, "l0")));
    let d = node(json!({"type":"doc","content":[h("L9",9),p("x"),h("H9",9),p("y")]}));
    println!("level 9 then 9: {}", kinds(anchor_slice(&d, "l9")));
    let d = node(json!({"type":"doc","content":[h("Last",2)]}));
    println!("heading is last: {}", kinds(anchor_slice(&d, "last")));
    let d = node(
        json!({"type":"doc","content":[{"type":"paragraph","attrs":{"blockId":""},"content":[]},p("a")]}),
    );
    println!("empty blockId + '^': {}", kinds(anchor_slice(&d, "^")));
    let d = node(json!({"type":"doc","content":[h("^x",1),p("a")]}));
    println!(
        "heading '^x' with anchor '^x' no blockId: {}",
        kinds(anchor_slice(&d, "^x"))
    );
    println!("## heading_matches details");
    let hm = |t: &str, a: &str| heading_matches(&node(h(t, 1)), a);
    for (t, a) in [
        (" One ", "one"),
        ("\u{a0}One\u{a0}", "one"),
        ("\u{feff}One", "one"),
        ("ΟΔΟΣ", "οδος"),
        ("ΟΔΟΣ", "οδοσ"),
        ("İ", "i̇"),
        ("İ", "İ"),
        ("İ", "i"),
        ("ǅ", "ǆ"),
        ("ǅ", "Ǆ"),
        ("K", "k"),
        ("\u{212a}", "k"),
        ("ß", "SS"),
        ("ß", "ß"),
        ("ẞ", "ß"),
        ("a\tb", "a\tb"),
        ("a\nb", "A\nB"),
        ("tab\t", "tab"),
    ] {
        println!("{t:?} vs {a:?}: {}", hm(t, a));
    }
    // blockId attr non-string
    let d = node(
        json!({"type":"doc","content":[{"type":"paragraph","attrs":{"blockId":5},"content":[]},p("a")]}),
    );
    println!("numeric blockId vs ^5: {}", kinds(anchor_slice(&d, "^5")));
    let d = node(
        json!({"type":"doc","content":[{"type":"table","content":[{"type":"tableRow","content":[{"type":"tableCell","content":[{"type":"paragraph","attrs":{"blockId":"c"},"content":[]}]}]}]}]}),
    );
    println!(
        "blockId deep in table cell: {}",
        kinds(anchor_slice(&d, "^c"))
    );
    // inline node with blockId
    let d = node(
        json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"t","attrs":{"blockId":"inl"}}]}]}),
    );
    println!("blockId on text node: {}", kinds(anchor_slice(&d, "^inl")));
    // heading inside a column at top-level? only top-level
    let d = node(
        json!({"type":"doc","content":[{"type":"columns","content":[{"type":"column","content":[h("InCol",1),p("z")]}]}]}),
    );
    println!("heading in column: {}", kinds(anchor_slice(&d, "incol")));
    // the root is a heading?
    let d = node(json!({"type":"doc","content":[]}));
    println!("empty doc: {}", kinds(anchor_slice(&d, "x")));
    // root non-doc with children
    let d = node(json!({"type":"blockquote","content":[h("Q",1),p("z")]}));
    println!(
        "non-doc root with heading child: {}",
        kinds(anchor_slice(&d, "q"))
    );
}
