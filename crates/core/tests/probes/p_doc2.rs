use basa_core::doc::*;
use basa_core::model::*;
use serde_json::{Value, json};
fn node(v: Value) -> DocNode {
    serde_json::from_value(v).unwrap()
}
fn chain(depth: usize) -> DocNode {
    let mut n = DocNode::new("paragraph");
    for _ in 0..depth.saturating_sub(2) {
        n = DocNode::new("paragraph").with_content(vec![n]);
    }
    DocNode::new("doc").with_content(vec![n])
}
fn main() {
    println!("## validate order");
    // deep chain in the middle of lots of flat nodes
    let mut kids: Vec<DocNode> = (0..150_000).map(|_| DocNode::new("paragraph")).collect();
    kids.push(chain(80).content.unwrap().remove(0));
    kids.extend((0..60_000).map(|_| DocNode::new("paragraph")));
    let d = DocNode::new("doc").with_content(kids);
    println!(
        "many then deep then many (total > 200000): {:?}",
        validate_doc(&d)
    );
    let mut kids: Vec<DocNode> = (0..1000).map(|_| DocNode::new("paragraph")).collect();
    kids.push(chain(80).content.unwrap().remove(0));
    println!(
        "deep only: {:?}",
        validate_doc(&DocNode::new("doc").with_content(kids))
    );
    let mut kids: Vec<DocNode> = vec![chain(80).content.unwrap().remove(0)];
    kids.extend((0..200_010).map(|_| DocNode::new("paragraph")));
    println!(
        "deep first then count over: {:?}",
        validate_doc(&DocNode::new("doc").with_content(kids))
    );
    let mut kids: Vec<DocNode> = (0..200_010).map(|_| DocNode::new("paragraph")).collect();
    kids.push(chain(80).content.unwrap().remove(0));
    println!(
        "count over then deep last: {:?}",
        validate_doc(&DocNode::new("doc").with_content(kids))
    );
    println!(
        "not doc + too deep: {:?}",
        validate_doc(&{
            let mut c = chain(80);
            c.kind = "paragraph".into();
            c
        })
    );
    // depth where deep is exactly via non-content (attrs don't count)
    println!("## dates");
    for k in [
        "2026-01-05\n",
        "2026-01-99",
        "2026-01-40",
        "2026-01-33",
        "0000-01-01",
        "2026-01-31",
        "2026-12-00",
        "2026-12-12\u{0}",
        "2026-01-0５",
        "2026-01-05T",
        "+026-01-05",
        "-026-01-05",
        "2026-01-100",
    ] {
        println!("{k:?} -> {:?}", readable_date(k));
    }
    println!("## attr_str via pageLink alias");
    for (l, a) in [
        ("null", json!(null)),
        ("true", json!(true)),
        ("false", json!(false)),
        ("1.5", json!(1.5)),
        ("int 7", json!(7)),
        ("big", json!(1e21)),
        ("neg0", json!(-0.0)),
        ("arr", json!(["x"])),
        ("obj", json!({"a":1})),
        ("empty arr", json!([])),
        ("0", json!(0)),
        ("1e-7", json!(1e-7)),
        ("float 3.0", json!(3.0)),
    ] {
        let n = node(json!({"type":"pageLink","attrs":{"alias":a.clone(),"label":"L"}}));
        println!("alias={l}: inline_text={:?}", inline_text(&n));
    }
    let n = node(json!({"type":"pageLink","attrs":{"alias":null,"label":null}}));
    println!("both null: {:?}", inline_text(&n));
    let n = node(json!({"type":"pageLink","attrs":{"label":["a"]}}));
    println!("label arr: {:?}", inline_text(&n));
    let n = node(json!({"type":"dateMention","attrs":{"date":20_260_101}}));
    println!("date number: {:?}", inline_text(&n));
    let n = node(json!({"type":"inlineMath","attrs":{"latex":true}}));
    println!("latex bool: {:?}", inline_text(&n));
    println!("## plain text matrix (single block of each known type, root = doc)");
    let attrs = json!({"alt":"ALT","name":"NAME","latex":"LATEX","text":"TEXT","label":"LABEL","title":"TITLE","src":"SRC","html":"HTML","fileId":"FID","caption":"CAP","language":"LANG","url":"URL","alias":"ALIAS","date":"2026-01-02","description":"DESC","content":"CONTENT","raw":"RAW","code":"CODE","value":"VALUE"});
    for ty in KNOWN_NODE_TYPES.iter().chain(["mystery"].iter()) {
        let with_child = node(
            json!({"type":"doc","content":[{"type":ty,"attrs":attrs,"content":[{"type":"paragraph","content":[{"type":"text","text":"CHILD"}]}]}]}),
        );
        let leaf = node(json!({"type":"doc","content":[{"type":ty,"attrs":attrs}]}));
        let inline_child = node(
            json!({"type":"doc","content":[{"type":ty,"content":[{"type":"text","text":"INL"}]}]}),
        );
        println!(
            "{ty:>16}: child={:?} leaf={:?} inline={:?}",
            doc_to_plain_text(&with_child),
            doc_to_plain_text(&leaf),
            doc_to_plain_text(&inline_child)
        );
    }
    println!("## plain text as root (not doc)");
    for ty in [
        "paragraph",
        "heading",
        "bulletList",
        "text",
        "codeBlock",
        "image",
        "blockMath",
        "table",
    ] {
        let r = node(
            json!({"type":ty,"attrs":{"alt":"ALT","latex":"LATEX","name":"NAME"},"content":[{"type":"paragraph","content":[{"type":"text","text":"CHILD"}]}]}),
        );
        println!("root {ty}: {:?}", doc_to_plain_text(&r));
    }
    println!(
        "text directly under doc: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"text","text":"direct"}]})
        ))
    );
    println!(
        "pageLink directly under doc: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"pageLink","attrs":{"alias":"AL"}}]})
        ))
    );
    println!(
        "hardBreak directly under doc: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"hardBreak"}]})
        ))
    );
    println!(
        "para: marks ignored: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"b","marks":[{"type":"bold"}]}]}]})
        ))
    );
    println!(
        "image attr numeric alt: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"image","attrs":{"alt":5}}]})
        ))
    );
    println!(
        "image alt empty: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"image","attrs":{"alt":""}}, {"type":"paragraph","content":[{"type":"text","text":"x"}]}]})
        ))
    );
    println!(
        "paragraph nested in paragraph: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"a"},{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}]})
        ))
    );
    println!(
        "listItem with two paragraphs: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]},{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}]}]})
        ))
    );
    println!(
        "heading with image inline: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"heading","content":[{"type":"text","text":"a"},{"type":"image","attrs":{"alt":"A"}}]}]})
        ))
    );
    println!(
        "detailsSummary with paragraph: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"details","content":[{"type":"detailsSummary","content":[{"type":"paragraph","content":[{"type":"text","text":"P"}]}]}]}]})
        ))
    );
    println!(
        "tableCell with text direct: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"table","content":[{"type":"tableRow","content":[{"type":"tableCell","content":[{"type":"text","text":"direct"}]}]}]}]})
        ))
    );
    println!(
        "callout with direct text: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"callout","content":[{"type":"text","text":"direct"}]}]})
        ))
    );
    println!(
        "codeBlock multiple text nodes: {:?}",
        doc_to_plain_text(&node(
            json!({"type":"doc","content":[{"type":"codeBlock","content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}]})
        ))
    );
    println!("## is_doc_empty extra");
    for (l, v) in [
        (
            "paragraph root with single empty paragraph child",
            json!({"type":"paragraph","content":[{"type":"paragraph"}]}),
        ),
        (
            "doc one para content=null attrs",
            json!({"type":"doc","content":[{"type":"paragraph","marks":[{"type":"bold"}]}]}),
        ),
        (
            "doc one para with text field only",
            json!({"type":"doc","content":[{"type":"paragraph","text":"zz"}]}),
        ),
        (
            "doc: one empty heading",
            json!({"type":"doc","content":[{"type":"heading","content":[]}]}),
        ),
        (
            "doc: text",
            json!({"type":"doc","content":[{"type":"text","text":""}]}),
        ),
        (
            "doc: paragraph empty + paragraph empty",
            json!({"type":"doc","content":[{"type":"paragraph","content":[]},{"type":"paragraph","content":[]}]}),
        ),
    ] {
        println!("{l}: {}", is_doc_empty(&node(v)));
    }
    println!("## file ids matrix");
    for ty in KNOWN_NODE_TYPES.iter().chain(["mystery"].iter()) {
        let n = node(json!({"type":"doc","content":[{"type":ty,"attrs":{"fileId":"FID"}}]}));
        let ids = file_ids_in_doc(&n);
        if !ids.is_empty() {
            println!("{ty}: {:?}", ids);
        }
    }
    let d = node(
        json!({"type":"doc","content":[{"type":"columns","content":[{"type":"column","content":[{"type":"paragraph","content":[{"type":"image","attrs":{"fileId":"deep"}}]}]}]},{"type":"image","attrs":{"fileId":"deep"}}]}),
    );
    println!("nested ids: {:?}", file_ids_in_doc(&d));
    let mut m = std::collections::BTreeMap::new();
    m.insert("deep".to_string(), "DEEP2".to_string());
    println!(
        "nested remap: {}",
        serde_json::to_string(&remap_file_ids(&d, &m)).unwrap()
    );
    let mut m = std::collections::BTreeMap::new();
    m.insert("a".to_string(), "b".to_string());
    m.insert("b".to_string(), "c".to_string());
    let d = node(
        json!({"type":"doc","content":[{"type":"image","attrs":{"fileId":"a"}},{"type":"image","attrs":{"fileId":"b"}}]}),
    );
    println!(
        "chain map not transitive: {}",
        serde_json::to_string(&remap_file_ids(&d, &m)).unwrap()
    );
    let mut m = std::collections::BTreeMap::new();
    m.insert(String::new(), "empty".to_string());
    let d = node(json!({"type":"doc","content":[{"type":"fileAttachment","attrs":{"fileId":""}}]}));
    println!(
        "empty-id remap: {}",
        serde_json::to_string(&remap_file_ids(&d, &m)).unwrap()
    );
    let d = node(
        json!({"type":"doc","content":[{"type":"image","attrs":{"fileId":"a","src":"basa://files/a"},"marks":[{"type":"x"}],"text":"t"}]}),
    );
    let mut m = std::collections::BTreeMap::new();
    m.insert("a".to_string(), "b".to_string());
    println!(
        "remap keeps other fields: {}",
        serde_json::to_string(&remap_file_ids(&d, &m)).unwrap()
    );
}
