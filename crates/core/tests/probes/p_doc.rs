use basa_core::doc::*;
use basa_core::model::*;
use serde_json::{Value, json};

fn node(v: Value) -> DocNode {
    serde_json::from_value(v).unwrap()
}
fn chain(depth: usize) -> DocNode {
    // doc -> paragraph -> paragraph ... with `depth` levels total including the doc
    let mut n = DocNode::new("paragraph");
    for _ in 0..depth.saturating_sub(2) {
        n = DocNode::new("paragraph").with_content(vec![n]);
    }
    DocNode::new("doc").with_content(vec![n])
}
fn flat(count: usize) -> DocNode {
    // doc with `count` total nodes including root
    DocNode::new("doc").with_content((0..count - 1).map(|_| DocNode::new("paragraph")).collect())
}
fn main() {
    println!("## validate_doc");
    println!("not a doc: {:?}", validate_doc(&DocNode::new("paragraph")));
    println!("empty doc: {:?}", validate_doc(&DocNode::new("doc")));
    for d in [1, 2, 63, 64, 65, 66, 100] {
        println!("depth {d}: {:?}", validate_doc(&chain(d)));
    }
    for c in [1, 199_999, 200_000, 200_001, 200_002] {
        println!("nodes {c}: {:?}", validate_doc(&flat(c)));
    }
    // nodes: do text nodes count? do marks count?
    let t = DocNode::new("doc").with_content(
        (0..100_000)
            .map(|_| DocNode::new("paragraph").with_content(vec![DocNode::text("a")]))
            .collect(),
    );
    println!(
        "100000 paragraphs each with 1 text => {} nodes: {:?}",
        1 + 200_000,
        validate_doc(&t)
    );
    let t = DocNode::new("doc").with_content(
        (0..99_999)
            .map(|_| DocNode::new("paragraph").with_content(vec![DocNode::text("a")]))
            .collect(),
    );
    println!(
        "99999 paragraphs each with 1 text => {} nodes: {:?}",
        1 + 199_998,
        validate_doc(&t)
    );
    // marks: do they count as depth / nodes?
    let marks: Vec<DocMark> = (0..300_000)
        .map(|_| DocMark {
            kind: "bold".into(),
            attrs: None,
        })
        .collect();
    let mut tn = DocNode::text("a");
    tn.marks = Some(marks);
    println!(
        "text with 300000 marks: {:?}",
        validate_doc(
            &DocNode::new("doc")
                .with_content(vec![DocNode::new("paragraph").with_content(vec![tn])])
        )
    );
    // depth AND nodes both exceeded
    let mut big = chain(70);
    big.content
        .as_mut()
        .unwrap()
        .extend((0..200_001).map(|_| DocNode::new("paragraph")));
    println!("both: {:?}", validate_doc(&big));
    // unknown type does not matter
    println!(
        "unknown type: {:?}",
        validate_doc(&DocNode::new("doc").with_content(vec![DocNode::new("weird")]))
    );
    // exact depth boundary at a non-first branch
    let mut two = DocNode::new("doc");
    two.content = Some(vec![
        DocNode::new("paragraph"),
        chain(65).content.unwrap().remove(0),
    ]);
    println!("deep second child (depth 65+?): {:?}", validate_doc(&two));
    // deep recursion safety
    {
        let c = chain(100_000);
        println!("depth 100000: {:?}", validate_doc(&c));
        std::mem::forget(c);
    }

    println!("## find_unknown_types");
    let d = node(
        json!({"type":"doc","content":[{"type":"zeta"},{"type":"alpha","content":[{"type":"text","text":"x","marks":[{"type":"wobble"},{"type":"bold"},{"type":"aaa"}]},{"type":"zeta"}]},{"type":"paragraph"}]}),
    );
    println!("{:?}", find_unknown_types(&d));
    println!(
        "{:?}",
        find_unknown_types(&node(
            json!({"type":"nope","content":[{"type":"paragraph"}]})
        ))
    );
    println!(
        "{:?}",
        find_unknown_types(&node(
            json!({"type":"doc","content":[{"type":"Paragraph"}]})
        ))
    );
    println!(
        "all known: {:?}",
        find_unknown_types(
            &DocNode::new("doc")
                .with_content(KNOWN_NODE_TYPES.iter().map(|k| DocNode::new(*k)).collect())
        )
    );

    println!("## walk");
    let d = node(
        json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]},{"type":"heading"}]}),
    );
    let mut order = vec![];
    walk(&d, &mut |n, p| {
        order.push(format!("{}<{}", n.kind, p.map_or("-", |p| p.kind.as_str())));
        true
    });
    println!("preorder: {:?}", order);
    let mut order = vec![];
    walk(&d, &mut |n, _| {
        order.push(n.kind.clone());
        n.kind != "paragraph"
    });
    println!("false skips children?: {:?}", order);
    let mut order = vec![];
    walk(&d, &mut |n, _| {
        order.push(n.kind.clone());
        false
    });
    println!("false at root: {:?}", order);

    println!("## readable_date");
    for k in [
        "2026-01-05",
        "2026-12-31",
        "2026-02-31",
        "2026-13-01",
        "0001-01-01",
        "9999-12-31",
        "2026-1-5",
        "",
        "2026-01-05T10:00",
        "2026-01-05 ",
        "abcd-ef-gh",
        "２０２６-01-05",
        "2026-00-10",
        "2026-01-00",
        "2026-01-5x",
        "2026-02-29",
        "2024-02-29",
        "2026-01-32",
        "10000-01-01",
        "2026-01-05/2026-01-06",
    ] {
        println!("{k:?} -> {:?}", readable_date(k));
    }

    println!("## inline_text");
    for (l, v) in [
        ("text", json!({"type":"text","text":"hello"})),
        ("text none", json!({"type":"text"})),
        ("hardBreak", json!({"type":"hardBreak"})),
        (
            "pageLink alias",
            json!({"type":"pageLink","attrs":{"alias":"A","label":"L","id":"x"}}),
        ),
        (
            "pageLink label",
            json!({"type":"pageLink","attrs":{"label":"L","id":"x"}}),
        ),
        (
            "pageLink empty alias",
            json!({"type":"pageLink","attrs":{"alias":"","label":"L"}}),
        ),
        (
            "pageLink none",
            json!({"type":"pageLink","attrs":{"id":"x"}}),
        ),
        ("pageLink no attrs", json!({"type":"pageLink"})),
        (
            "pageLink title",
            json!({"type":"pageLink","attrs":{"title":"T"}}),
        ),
        (
            "pageLink nonstring",
            json!({"type":"pageLink","attrs":{"alias":5,"label":"L"}}),
        ),
        (
            "dateMention",
            json!({"type":"dateMention","attrs":{"date":"2026-03-04"}}),
        ),
        (
            "dateMention bad",
            json!({"type":"dateMention","attrs":{"date":"soon"}}),
        ),
        ("dateMention none", json!({"type":"dateMention"})),
        (
            "inlineMath",
            json!({"type":"inlineMath","attrs":{"latex":"x^2"}}),
        ),
        ("inlineMath none", json!({"type":"inlineMath"})),
        (
            "image",
            json!({"type":"image","attrs":{"src":"a.png","alt":"A"}}),
        ),
        (
            "htmlInline",
            json!({"type":"htmlInline","attrs":{"html":"<b>"}}),
        ),
        (
            "footnoteRef",
            json!({"type":"footnoteRef","attrs":{"label":"1"}}),
        ),
        (
            "paragraph w/ children",
            json!({"type":"paragraph","content":[{"type":"text","text":"a"},{"type":"hardBreak"},{"type":"text","text":"b"},{"type":"pageLink","attrs":{"alias":"L"}}]}),
        ),
        (
            "nested no text",
            json!({"type":"paragraph","content":[{"type":"paragraph","content":[{"type":"text","text":"deep"}]}]}),
        ),
        (
            "heading",
            json!({"type":"heading","content":[{"type":"text","text":"H"}]}),
        ),
        ("unknown", json!({"type":"mystery","attrs":{"alias":"x"}})),
        (
            "text with content",
            json!({"type":"text","text":"a","content":[{"type":"text","text":"b"}]}),
        ),
        (
            "pageLink with content",
            json!({"type":"pageLink","attrs":{"alias":"A"},"content":[{"type":"text","text":"b"}]}),
        ),
        (
            "mathblock",
            json!({"type":"blockMath","attrs":{"latex":"E=mc"}}),
        ),
    ] {
        println!("{l}: {:?}", inline_text(&node(v)));
    }

    println!("## doc_to_plain_text");
    let cases = [
        (
            "simple",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"one"}]},{"type":"paragraph","content":[{"type":"text","text":"two"}]}]}),
        ),
        ("empty", json!({"type":"doc"})),
        (
            "empty paragraphs",
            json!({"type":"doc","content":[{"type":"paragraph"},{"type":"paragraph","content":[{"type":"text","text":"x"}]},{"type":"paragraph"}]}),
        ),
        (
            "list",
            json!({"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]}]},{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"b"}]}]}]}]}),
        ),
        (
            "heading+br",
            json!({"type":"doc","content":[{"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"T"},{"type":"hardBreak"},{"type":"text","text":"U"}]}]}),
        ),
        (
            "codeBlock",
            json!({"type":"doc","content":[{"type":"codeBlock","attrs":{"language":"rs"},"content":[{"type":"text","text":"a\nb"}]}]}),
        ),
        (
            "table",
            json!({"type":"doc","content":[{"type":"table","content":[{"type":"tableRow","content":[{"type":"tableHeader","content":[{"type":"paragraph","content":[{"type":"text","text":"h1"}]}]},{"type":"tableHeader","content":[{"type":"paragraph","content":[{"type":"text","text":"h2"}]}]}]},{"type":"tableRow","content":[{"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"c1"}]}]},{"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"c2"}]}]}]}]}]}),
        ),
        (
            "image",
            json!({"type":"doc","content":[{"type":"image","attrs":{"src":"a.png","alt":"cat","title":"T"}}]}),
        ),
        (
            "image no alt",
            json!({"type":"doc","content":[{"type":"image","attrs":{"src":"a.png"}}]}),
        ),
        (
            "fileAttachment",
            json!({"type":"doc","content":[{"type":"fileAttachment","attrs":{"fileId":"f1","name":"a.pdf"}}]}),
        ),
        (
            "callout",
            json!({"type":"doc","content":[{"type":"callout","attrs":{"tone":"tip","title":"Heads"},"content":[{"type":"paragraph","content":[{"type":"text","text":"body"}]}]}]}),
        ),
        (
            "details",
            json!({"type":"doc","content":[{"type":"details","content":[{"type":"detailsSummary","content":[{"type":"text","text":"sum"}]},{"type":"detailsContent","content":[{"type":"paragraph","content":[{"type":"text","text":"inner"}]}]}]}]}),
        ),
        (
            "blockMath",
            json!({"type":"doc","content":[{"type":"blockMath","attrs":{"latex":"x=1"}}]}),
        ),
        (
            "rawBlock",
            json!({"type":"doc","content":[{"type":"rawBlock","attrs":{"html":"<hr>","text":"zzz"}}]}),
        ),
        (
            "button",
            json!({"type":"doc","content":[{"type":"button","attrs":{"label":"Go"}}]}),
        ),
        (
            "columns",
            json!({"type":"doc","content":[{"type":"columns","content":[{"type":"column","content":[{"type":"paragraph","content":[{"type":"text","text":"L"}]}]},{"type":"column","content":[{"type":"paragraph","content":[{"type":"text","text":"R"}]}]}]}]}),
        ),
        (
            "toc",
            json!({"type":"doc","content":[{"type":"tableOfContents"}]}),
        ),
        (
            "hr",
            json!({"type":"doc","content":[{"type":"horizontalRule"},{"type":"paragraph","content":[{"type":"text","text":"a"}]}]}),
        ),
        (
            "figure",
            json!({"type":"doc","content":[{"type":"figure","content":[{"type":"image","attrs":{"src":"x"}},{"type":"figcaption","content":[{"type":"text","text":"cap"}]}]}]}),
        ),
        (
            "htmlEmbed",
            json!({"type":"doc","content":[{"type":"htmlEmbed","attrs":{"html":"<iframe>","src":"u"}}]}),
        ),
        (
            "task",
            json!({"type":"doc","content":[{"type":"taskList","content":[{"type":"taskItem","attrs":{"checked":true},"content":[{"type":"paragraph","content":[{"type":"text","text":"done"}]}]}]}]}),
        ),
        (
            "pagelink inline",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"see "},{"type":"pageLink","attrs":{"id":"x","label":"Other"}}]}]}),
        ),
        (
            "whitespace para",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"  "}]},{"type":"paragraph","content":[{"type":"text","text":" a "}]}]}),
        ),
        (
            "blockquote nested",
            json!({"type":"doc","content":[{"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"q1"}]},{"type":"paragraph","content":[{"type":"text","text":"q2"}]}]}]}),
        ),
        (
            "not doc root",
            json!({"type":"paragraph","content":[{"type":"text","text":"x"}]}),
        ),
        ("text root", json!({"type":"text","text":"bare"})),
        (
            "empty text nodes",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":""}]}]}),
        ),
    ];
    for (l, v) in cases {
        println!("{l}: {:?}", doc_to_plain_text(&node(v)));
    }

    println!("## is_doc_empty");
    for (l, v) in [
        ("no content", json!({"type":"doc"})),
        ("empty content", json!({"type":"doc","content":[]})),
        (
            "one empty paragraph",
            json!({"type":"doc","content":[{"type":"paragraph"}]}),
        ),
        (
            "empty para content",
            json!({"type":"doc","content":[{"type":"paragraph","content":[]}]}),
        ),
        (
            "para empty text",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":""}]}]}),
        ),
        (
            "para blank text",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":" "}]}]}),
        ),
        (
            "two empty paragraphs",
            json!({"type":"doc","content":[{"type":"paragraph"},{"type":"paragraph"}]}),
        ),
        (
            "para with text",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"a"}]}]}),
        ),
        (
            "heading empty",
            json!({"type":"doc","content":[{"type":"heading"}]}),
        ),
        (
            "hr",
            json!({"type":"doc","content":[{"type":"horizontalRule"}]}),
        ),
        (
            "empty para w/ attrs",
            json!({"type":"doc","content":[{"type":"paragraph","attrs":{"blockId":"x"}}]}),
        ),
        (
            "hardBreak para",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"hardBreak"}]}]}),
        ),
        (
            "image",
            json!({"type":"doc","content":[{"type":"image","attrs":{"src":"a"}}]}),
        ),
        (
            "empty bullet",
            json!({"type":"doc","content":[{"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph"}]}]}]}),
        ),
        ("not a doc: paragraph", json!({"type":"paragraph"})),
        (
            "para w/ pageLink",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"pageLink","attrs":{"id":"x"}}]}]}),
        ),
        (
            "para w/ math",
            json!({"type":"doc","content":[{"type":"paragraph","content":[{"type":"inlineMath","attrs":{"latex":"x"}}]}]}),
        ),
        (
            "para text then empty para",
            json!({"type":"doc","content":[{"type":"paragraph"},{"type":"heading"}]}),
        ),
    ] {
        println!("{l}: {}", is_doc_empty(&node(v)));
    }

    println!("## file_ids_in_doc / remap_file_ids");
    let d = node(json!({"type":"doc","content":[
        {"type":"image","attrs":{"fileId":"f1","src":"basa://files/f1"}},
        {"type":"paragraph","content":[{"type":"text","text":"x"},{"type":"image","attrs":{"fileId":"f2"}}]},
        {"type":"fileAttachment","attrs":{"fileId":"f1","name":"a"}},
        {"type":"fileAttachment","attrs":{"fileId":"","name":"b"}},
        {"type":"fileAttachment","attrs":{"fileId":5}},
        {"type":"image","attrs":{"src":"x.png"}},
        {"type":"htmlEmbed","attrs":{"fileId":"f3"}},
        {"type":"paragraph","attrs":{"fileId":"f4"}},
        {"type":"fileAttachment","attrs":{"fileId":null}},
        {"type":"image","attrs":{"fileId":"f0"}}
    ]}));
    println!("{:?}", file_ids_in_doc(&d));
    let mut m = std::collections::BTreeMap::new();
    m.insert("f1".to_string(), "g1".to_string());
    m.insert("f4".to_string(), "g4".to_string());
    let r = remap_file_ids(&d, &m);
    println!("{}", serde_json::to_string(&r).unwrap());
    println!(
        "unchanged when map empty: {}",
        remap_file_ids(&d, &std::collections::BTreeMap::default()) == d
    );
}
