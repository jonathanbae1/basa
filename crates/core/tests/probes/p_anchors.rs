use basa_core::anchors::*;
use basa_core::model::*;
use serde_json::{Value, json};
fn node(v: Value) -> DocNode {
    serde_json::from_value(v).unwrap()
}
fn h(text: &str, level: u64) -> Value {
    json!({"type":"heading","attrs":{"level":level},"content":[{"type":"text","text":text}]})
}
fn p(text: &str) -> Value {
    json!({"type":"paragraph","content":[{"type":"text","text":text}]})
}
fn pid(text: &str, id: &str) -> Value {
    json!({"type":"paragraph","attrs":{"blockId":id},"content":[{"type":"text","text":text}]})
}
fn show(label: &str, r: Option<DocNode>) {
    println!(
        "{label}: {}",
        r.map_or("None".into(), |d| serde_json::to_string(&d).unwrap())
    );
}
fn main() {
    println!("## is_block_anchor");
    for a in [
        "^abc", "^", "^a b", "abc", "^ABC-9_x", "^-", "", "  ^abc", "^abc ", "^é", "^a^b",
        "^abc\n", "^",
    ] {
        println!("{a:?} -> {}", is_block_anchor(a));
    }
    println!("## heading_matches");
    let hh = |t: &str| node(h(t, 2));
    for (t, a) in [
        ("One", "one"),
        ("One", "One"),
        ("One", " One "),
        ("One   Two", "one two"),
        ("One Two", "One  Two"),
        ("Café", "CAFÉ"),
        ("Straße", "STRASSE"),
        ("One", "On"),
        ("", ""),
        ("One", ""),
        ("a-b", "a b"),
        ("A.B", "a.b"),
        ("Go! Now", "go now"),
    ] {
        println!("heading {t:?} vs {a:?}: {}", heading_matches(&hh(t), a));
    }
    println!(
        "paragraph 'One' vs one: {}",
        heading_matches(&node(p("One")), "one")
    );
    println!(
        "heading w/ marks: {}",
        heading_matches(
            &node(
                json!({"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"Bo","marks":[{"type":"bold"}]},{"type":"text","text":"ld"}]})
            ),
            "bold"
        )
    );
    println!(
        "heading w/ pageLink: {}",
        heading_matches(
            &node(
                json!({"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"See "},{"type":"pageLink","attrs":{"alias":"Other"}}]})
            ),
            "see other"
        )
    );
    println!("heading anchor ^x: {}", heading_matches(&hh("^x"), "^x"));
    println!(
        "heading w/ trailing blockId: {}",
        heading_matches(
            &node(
                json!({"type":"heading","attrs":{"level":1,"blockId":"q"},"content":[{"type":"text","text":"T"}]})
            ),
            "t"
        )
    );
    println!("## anchor_slice");
    let doc = node(
        json!({"type":"doc","content":[h("Plan",1),p("Intro"),h("Goals",2),pid("Ship it","ship"),h("Detail",3),p("More"),h("Later",2),p("After"),h("Goals",2),p("dup goals")]}),
    );
    show("Plan", anchor_slice(&doc, "plan"));
    show("goals (first of two)", anchor_slice(&doc, "goals"));
    show("Detail", anchor_slice(&doc, "detail"));
    show("^ship", anchor_slice(&doc, "^ship"));
    show("^nope", anchor_slice(&doc, "^nope"));
    show("nope", anchor_slice(&doc, "nope"));
    show("empty anchor", anchor_slice(&doc, ""));
    show("^ only", anchor_slice(&doc, "^"));
    show("Later", anchor_slice(&doc, "Later"));
    println!("-- levels");
    let doc2 = node(
        json!({"type":"doc","content":[p("pre"),h("A",3),p("a body"),h("B",1),p("b body"),h("C",2),p("c body"),h("D",2),p("d body")]}),
    );
    show("A (level 3 then level 1)", anchor_slice(&doc2, "a"));
    show("B (level 1 spans C and D)", anchor_slice(&doc2, "b"));
    show("C", anchor_slice(&doc2, "c"));
    println!("-- heading missing level attr");
    let doc3 = node(
        json!({"type":"doc","content":[{"type":"heading","content":[{"type":"text","text":"NoLevel"}]},p("x"),h("Next",2),p("y")]}),
    );
    show("NoLevel", anchor_slice(&doc3, "nolevel"));
    println!("-- nested");
    let doc4 = node(json!({"type":"doc","content":[
       {"type":"blockquote","content":[pid("quoted","qid"), h("InQuote",2), p("after in quote")]},
       {"type":"bulletList","content":[{"type":"listItem","content":[pid("item","iid")]}]},
       {"type":"details","content":[{"type":"detailsSummary","content":[{"type":"text","text":"S"}]},{"type":"detailsContent","content":[h("InDetails",2), p("det")]}]},
       h("Top",2), p("t"),
       {"type":"table","attrs":{"blockId":"tbl"},"content":[]},
       {"type":"heading","attrs":{"level":2,"blockId":"hid"},"content":[{"type":"text","text":"HeadWithId"}]}, p("hb")
    ]}));
    show("^qid nested in quote", anchor_slice(&doc4, "^qid"));
    show("^iid nested in list", anchor_slice(&doc4, "^iid"));
    show("InQuote heading nested", anchor_slice(&doc4, "inquote"));
    show("InDetails heading nested", anchor_slice(&doc4, "indetails"));
    show("^tbl", anchor_slice(&doc4, "^tbl"));
    show("^hid (heading block id)", anchor_slice(&doc4, "^hid"));
    show("HeadWithId by title", anchor_slice(&doc4, "headwithid"));
    println!("-- duplicate block ids");
    let doc5 = node(json!({"type":"doc","content":[pid("first","d"),pid("second","d")]}));
    show("^d", anchor_slice(&doc5, "^d"));
    println!("-- root attrs preserved?");
    let doc6 = node(json!({"type":"doc","attrs":{"x":1},"content":[h("A",1),p("a")]}));
    show("root attrs", anchor_slice(&doc6, "a"));
    println!("-- heading anchor text equal to a ^ literal heading");
    let doc7 = node(json!({"type":"doc","content":[h("^lit",1),p("x"),pid("para","lit")]}));
    show("^lit", anchor_slice(&doc7, "^lit"));
    println!("-- anchor with leading/trailing space");
    show(" Plan ", anchor_slice(&doc, " Plan "));
    show("^ship with space", anchor_slice(&doc, "^ship "));
    println!("-- non-doc root");
    show(
        "root paragraph",
        anchor_slice(&node(json!({"type":"paragraph","content":[]})), "x"),
    );
    println!("-- heading whose text equals anchor but block ids too");
    let doc8 = node(json!({"type":"doc","content":[pid("x","same"), h("same",2), p("body")]}));
    show("same (no caret => heading)", anchor_slice(&doc8, "same"));
    show("^same", anchor_slice(&doc8, "^same"));
    println!("-- block id case");
    show("^SHIP", anchor_slice(&doc, "^SHIP"));
    println!("-- heading text includes inline marks and hardBreak");
    let doc9 = node(
        json!({"type":"doc","content":[{"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"a"},{"type":"hardBreak"},{"type":"text","text":"b"}]},p("x")]}),
    );
    show("a\\nb", anchor_slice(&doc9, "a\nb"));
    show("a b", anchor_slice(&doc9, "a b"));
    show("ab", anchor_slice(&doc9, "ab"));
}
