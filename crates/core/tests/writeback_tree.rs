use basa_core::envelope::{LIMITS, Page, SpanKind, parse_page};
use basa_core::markdown::{
    Namer, NoNamer, NoResolver,
    writeback::{WriteBackError, write_back},
};
use basa_core::model::DocNode;
use serde_json::{Value, json};
use std::{fs, ops::Range, path::PathBuf};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures")
}

fn parse(bytes: &[u8]) -> Page {
    parse_page(bytes, &NoResolver, LIMITS)
}
fn write(bytes: &[u8], page: &Page, doc: &DocNode) -> Result<Vec<u8>, WriteBackError> {
    write_back(bytes, page, doc, &NoNamer, &NoResolver)
}
fn range(page: &Page, idx: usize) -> Range<usize> {
    page.spans
        .iter()
        .find(|span| match &span.kind {
            SpanKind::Block(i) => *i == idx,
            SpanKind::Group(ids) => ids.contains(&idx),
            _ => false,
        })
        .unwrap()
        .range
        .clone()
}

// Modify actual tree content, not Markdown supplied to the writer.
fn edit_text(node: &mut DocNode) -> bool {
    if let Some(children) = &mut node.content {
        for child in children.iter_mut().rev() {
            if edit_text(child) {
                return true;
            }
        }
    }
    if let Some(text) = &mut node.text {
        text.push_str(" EDITED");
        return true;
    }
    if let Some(attrs) = &mut node.attrs {
        let key = match node.kind.as_str() {
            "rawBlock" => "text",
            "image" => "alt",
            "mathBlock" | "mathInline" => "latex",
            _ => return false,
        };
        if let Some(Value::String(text)) = attrs.get_mut(key) {
            if node.kind == "rawBlock"
                && text.starts_with('<')
                && let Some(pos) = text.find('>')
            {
                text.insert_str(pos, " title=\"EDITED\"");
                return true;
            }
            text.push_str(" EDITED");
            return true;
        }
    }
    false
}

fn probe_variant(variant: &str, ordered_list_only: bool) {
    let dir = fixtures().join("probes");
    let bytes = fs::read(dir.join(format!("probe-{variant}.md"))).unwrap();
    let cases: Vec<Value> =
        serde_json::from_slice(&fs::read(dir.join(format!("probe-{variant}-index.json"))).unwrap())
            .unwrap();
    let edits: Vec<Value> =
        serde_json::from_slice(&fs::read(dir.join("edits.json")).unwrap()).unwrap();
    assert_eq!(cases.len(), 50);
    let page = parse(&bytes);
    let original = page.doc.as_ref().unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let id = case["id"].as_u64().unwrap();
        if (id == 8) != ordered_list_only {
            continue;
        }
        let start = case["start"].as_u64().unwrap() as usize;
        let end = case["end"].as_u64().unwrap() as usize;
        let find = edits.iter().find(|e| e["case_id"] == id).unwrap()["find"]
            .as_str()
            .unwrap();
        let found = original.children().iter().enumerate().find(|(i, _)| {
            let r = range(&page, *i);
            r.start < end && r.end > start && String::from_utf8_lossy(&bytes[r]).contains(find)
        });
        let Some((idx, _)) = found else {
            failures.push(format!("{id}: block not found"));
            continue;
        };
        let r = range(&page, idx);
        let mut edited = original.clone();
        if !edit_text(&mut edited.content.as_mut().unwrap()[idx]) {
            failures.push(format!("{id}: no editable text"));
            continue;
        }
        match write(&bytes, &page, &edited) {
            Ok(out) => {
                let suffix = bytes.len() - r.end;
                if out.len() < r.start + suffix
                    || out[..r.start] != bytes[..r.start]
                    || out[out.len() - suffix..] != bytes[r.end..]
                {
                    failures.push(format!("{id}: outside span changed"));
                    continue;
                }
                let after = parse(&out).doc.unwrap();
                if after.children() != edited.children() {
                    failures.push(format!("{id}: tree differs"));
                }
            }
            Err(e) => failures.push(format!("{id}: {e:?}")),
        }
    }
    assert!(failures.is_empty(), "{variant}: {}", failures.join(", "));
}

#[test]
fn probes_lf() {
    probe_variant("lf", false);
}
#[test]
fn probes_crlf() {
    probe_variant("crlf", false);
}
#[test]
fn probes_bom() {
    probe_variant("bom", false);
}
#[test]
fn probes_no_final_newline() {
    probe_variant("noeol", false);
}

#[test]
fn ordered_list_probe_all_variants() {
    for variant in ["lf", "crlf", "bom", "noeol"] {
        probe_variant(variant, true);
    }
}

fn e2(name: &str) {
    let dir = fixtures();
    let bytes = fs::read(dir.join(format!("e2/{name}/input.md"))).unwrap();
    let expected =
        fs::read(dir.join(format!("vaults/m4-edit/expected-after-edit/{name}.md"))).unwrap();
    let page = parse(&bytes);
    let mut doc = page.doc.clone().unwrap();
    let block = &mut doc.content.as_mut().unwrap()[0];
    match name {
        "e2-footnote" | "e2-link-title" | "e2-reference-link" => block
            .content
            .as_mut()
            .unwrap()
            .push(DocNode::text(" M4EDIT")),
        "e2-video" => {
            let text = block
                .attrs
                .as_mut()
                .unwrap()
                .get_mut("text")
                .unwrap()
                .as_str()
                .unwrap()
                .replacen('>', " title=\"M4EDIT\">", 1);
            block
                .attrs
                .as_mut()
                .unwrap()
                .insert("text".into(), json!(text));
        }
        "e2-image-title" => {
            let image = block.clone();
            *block = serde_json::from_value(json!({
                "type": "figure", "attrs": {"align": "left"},
                "content": [image, {"type": "figcaption", "content": []}]
            }))
            .unwrap();
        }
        _ => {
            assert!(edit_m4(block));
        }
    }
    let out = write(&bytes, &page, &doc).unwrap();
    assert_eq!(out, expected, "{name}: bytes");
    assert_eq!(parse(&out).doc.unwrap(), doc, "{name}: tree");
}
fn edit_m4(node: &mut DocNode) -> bool {
    if let Some(children) = &mut node.content {
        for child in children.iter_mut().rev() {
            if edit_m4(child) {
                return true;
            }
        }
    }
    if let Some(text) = &mut node.text {
        text.push_str(" M4EDIT");
        return true;
    }
    false
}
#[test]
fn preserves_footnote() {
    e2("e2-footnote");
}
#[test]
fn preserves_image_title() {
    e2("e2-image-title");
}
#[test]
fn preserves_inline_html() {
    e2("e2-inline-html");
}
#[test]
fn preserves_link_title() {
    e2("e2-link-title");
}
#[test]
fn preserves_reference_link() {
    e2("e2-reference-link");
}
#[test]
fn preserves_table_alignment() {
    e2("e2-table-alignment");
}
#[test]
fn preserves_task_state() {
    e2("e2-task-state");
}
#[test]
fn preserves_video() {
    e2("e2-video");
}

#[test]
fn changed_sequences_are_written_or_refused() {
    let bytes = b"Alpha\n\nBeta\n\nGamma\n";
    let page = parse(bytes);
    for operation in ["insert", "delete", "move"] {
        let mut doc = page.doc.clone().unwrap();
        let blocks = doc.content.as_mut().unwrap();
        match operation {
            "insert" => blocks.insert(
                1,
                DocNode::new("paragraph").with_content(vec![DocNode::text("Inserted")]),
            ),
            "delete" => {
                blocks.remove(1);
            }
            _ => {
                let b = blocks.remove(0);
                blocks.push(b);
            }
        }
        match write(bytes, &page, &doc) {
            Ok(out) => assert_eq!(parse(&out).doc.unwrap(), doc, "{operation}"),
            Err(WriteBackError::BlockSequence) => {}
            Err(err) => panic!("{operation}: {err:?}"),
        }
    }
}

#[test]
fn document_definitions_are_written() {
    let bytes = b"See [link][ref].\n\n[ref]: https://old.example\n";
    let page = parse(bytes);
    let mut doc = page.doc.clone().unwrap();
    doc.attrs.as_mut().unwrap().get_mut("definitions").unwrap()[0]["source"] =
        json!("[ref]: https://new.example");
    let out = write(bytes, &page, &doc).unwrap();
    assert_eq!(
        parse(&out).doc.unwrap().attr("definitions"),
        doc.attr("definitions")
    );
}

// The layout fixture is written back by the app. The tree goes through JSON as it does between the
// editor and the host.
fn layout_fixture() -> Vec<u8> {
    fs::read(fixtures().join("vaults/m4b-layout/Layout.md")).unwrap()
}

fn through_json(doc: &DocNode) -> DocNode {
    serde_json::from_value(serde_json::to_value(doc).unwrap()).unwrap()
}

#[test]
fn layout_fixture_writes_back_byte_identically() {
    let bytes = layout_fixture();
    let page = parse(&bytes);
    let doc = through_json(page.doc.as_ref().unwrap());
    assert_eq!(&doc, page.doc.as_ref().unwrap());
    assert_eq!(write(&bytes, &page, &doc).unwrap(), bytes);
}

#[test]
fn layout_edits_change_only_their_own_constructs() {
    let bytes = layout_fixture();
    let page = parse(&bytes);
    let mut value = serde_json::to_value(page.doc.as_ref().unwrap()).unwrap();
    // what the `layout-reopen` scenario does in the app: resize the columns, right-align the figure,
    // add a bold word to its caption, widen the first table column
    value["content"][0]["content"][0]["attrs"]["width"] = json!(2.5);
    value["content"][0]["content"][1]["attrs"]["width"] = json!(0.5);
    value["content"][1]["attrs"]["align"] = json!("right");
    // the typed space stays plain text: a bold run with a leading space would be written with the space
    // outside the marks, and the reread tree would differ from the one the editor holds
    let caption = value["content"][1]["content"][1]["content"]
        .as_array_mut()
        .unwrap();
    caption[2]["text"] = json!(" caption. ");
    caption.push(json!({"type": "text", "marks": [{"type": "bold"}], "text": "added"}));
    value["content"][2]["attrs"]["widths"] = json!([170, 200, 80]);
    // the editor holds the image as the vault read it (a file id) and the host's namer turns it back into a path
    value["content"][1]["content"][0]["attrs"] =
        json!({"fileId": "test-image.png", "alt": "Fixture image"});
    let doc: DocNode = serde_json::from_value(value).unwrap();
    struct DirNamer;
    impl Namer for DirNamer {
        fn file_path(&self, id: &str) -> Option<String> {
            Some(basa_core::vault_paths::relative_path("", id))
        }
    }
    let out = write_back(&bytes, &page, &doc, &DirNamer, &NoResolver).unwrap();
    let text = String::from_utf8(out.clone()).unwrap();
    assert!(text.contains("data-width=\"2.5\""), "{text}");
    assert!(
        text.contains("\n![Fixture image](test-image.png)\n"),
        "{text}"
    );
    assert!(text.contains("data-width=\"0.5\""), "{text}");
    assert!(text.contains("<figure data-align=\"right\">"), "{text}");
    assert!(text.contains("\nA **bold** caption. **added**\n"), "{text}");
    assert!(text.contains("<!-- table-widths: 170,200,80 -->"), "{text}");
    let original = String::from_utf8(bytes.clone()).unwrap();
    let tail = &original[original.find("![M0 probe video]").unwrap()..];
    assert!(
        text.ends_with(tail),
        "bytes after the table changed:\n{text}"
    );
    // read back with the same image spelling the editor holds, the tree is the edited one
    let mut reread = serde_json::to_value(parse(&out).doc.unwrap()).unwrap();
    reread["content"][1]["content"][0]["attrs"] =
        json!({"fileId": "test-image.png", "alt": "Fixture image"});
    assert_eq!(serde_json::from_value::<DocNode>(reread).unwrap(), doc);
}

#[test]
fn layout_page_edit_of_the_unrelated_paragraph_leaves_the_constructs() {
    let bytes = layout_fixture();
    let page = parse(&bytes);
    let mut doc = page.doc.clone().unwrap();
    let last = doc.content.as_mut().unwrap().last_mut().unwrap();
    last.content.as_mut().unwrap().push(DocNode::text(" extra"));
    let out = write(&bytes, &page, &doc).unwrap();
    let split = bytes
        .windows(b"This unrelated".len())
        .position(|w| w == b"This unrelated")
        .unwrap();
    assert_eq!(&out[..split], &bytes[..split]);
    assert_eq!(
        &out[split..],
        b"This unrelated paragraph is available for editing. extra\n".as_slice()
    );
}

#[test]
fn inline_breaks_cannot_start_markdown_blocks() {
    let bytes = b"Original\n";
    let page = parse(bytes);
    for next in [
        "1. First",
        "1) First",
        "10. Tenth",
        "- item",
        "+ item",
        "* item",
        "> quote",
        "# Title",
        "---",
        "===",
        "```rust",
        "~~~",
        "    indented",
        "[ref]: /url",
        "한글",
    ] {
        for count in 1..=2 {
            let mut children = vec![DocNode::text("Intro")];
            children.extend((0..count).map(|_| DocNode::new("hardBreak")));
            children.push(DocNode::text(next));
            let mut edited = page.doc.clone().unwrap();
            edited.content.as_mut().unwrap()[0].content = Some(children);
            let out = write(bytes, &page, &edited).unwrap();
            assert_eq!(
                parse(&out).doc.unwrap(),
                edited,
                "{next:?} after {count} break(s)"
            );
        }
    }
}

#[test]
fn a_literal_plus_after_a_break_in_a_quote_preserves_inline_marks() {
    let bytes = b"> Before\n";
    let page = parse(bytes);
    let mut edited = page.doc.clone().unwrap();
    let quote = &mut edited.content.as_mut().unwrap()[0];
    quote.content.as_mut().unwrap()[0].content = Some(
        serde_json::from_value(json!([
            {"type":"text","text":"Intro"},
            {"type":"hardBreak"},
            {"type":"text","text":"+ "},
            {"type":"text","text":"code","marks":[{"type":"code"}]},
            {"type":"text","text":" "},
            {"type":"text","text":"link","marks":[{"type":"link","attrs":{"href":"/doc"}}]},
            {"type":"text","text":" and "},
            {"type":"text","text":"bold","marks":[{"type":"bold"}]}
        ]))
        .unwrap(),
    );

    let out = write(bytes, &page, &edited).unwrap();
    assert_eq!(out, b"> Intro<br>+ `code` [link](/doc) and **bold**\n");
    let reopened = parse(&out);
    assert_eq!(reopened.doc.as_ref(), Some(&edited));
    assert_eq!(write(&out, &reopened, &edited).unwrap(), out);
}

#[test]
fn a_marker_split_across_text_styles_stays_literal() {
    for marker in ["1.", "1)", "-", "+", "##"] {
        let doc: DocNode = serde_json::from_value(json!({"type":"doc","content":[
            {"type":"paragraph","content":[
                {"type":"text","text":"Intro"}, {"type":"hardBreak"},
                {"type":"text","text":marker},
                {"type":"text","text":" Item","marks":[{"type":"bold"}]}
            ]}
        ]}))
        .unwrap();
        let out = write(b"", &parse(b""), &doc).unwrap();
        let reopened = parse(&out).doc.unwrap();
        let children = reopened.children();
        assert_eq!(
            children.len(),
            1,
            "{marker}: {}",
            String::from_utf8_lossy(&out)
        );
        let line = children[0].children();
        assert_eq!(line[1].kind, "hardBreak");
        assert_eq!(line[2].text.as_deref(), Some(format!("{marker} ").as_str()));
        assert_eq!(line[3].text.as_deref(), Some("Item"));
        assert_eq!(line[3].marks.as_ref().unwrap()[0].kind, "bold");
    }
}

#[test]
fn pasted_link_lines_stay_inline_on_save_reopen_and_edit() {
    let bytes = b"---\nid: abc\n---\n";
    let page = parse(bytes);
    let mut content = vec![json!({"type":"text", "text":"Resources"})];
    for number in 1..=10 {
        let url = format!("http://example.com/{number}");
        content.extend([
            json!({"type":"hardBreak"}),
            json!({"type":"hardBreak"}),
            json!({"type":"text","text":format!("{number}. Item")}),
            json!({"type":"hardBreak"}),
            json!({"type":"text","text":url,"marks":[
                {"type":"link","attrs":{"href":url}},{"type":"underline"}
            ]}),
        ]);
    }
    let doc: DocNode = serde_json::from_value(json!({"type":"doc","content":[
        {"type":"paragraph","content":content}
    ]}))
    .unwrap();
    let written = write(bytes, &page, &doc).unwrap();
    let reopened = parse(&written);
    assert_eq!(reopened.doc.as_ref(), Some(&doc));
    let mut edited = doc.clone();
    edited.content.as_mut().unwrap()[0]
        .content
        .as_mut()
        .unwrap()
        .extend([
            DocNode::new("hardBreak"),
            DocNode::text("11. Another item"),
            DocNode::new("hardBreak"),
        ]);
    let saved = write(&written, &reopened, &edited).unwrap();
    assert_eq!(parse(&saved).doc.unwrap(), edited);
}

#[test]
fn list_boundary_keeps_the_unedited_neighbours_spelling() {
    for bytes in [
        b"- __keep__\n\n* edit\n".as_slice(),
        b"1) __keep__\n\n1. edit\n",
    ] {
        let page = parse(bytes);
        let mut doc = page.doc.clone().unwrap();
        assert!(edit_text(&mut doc.content.as_mut().unwrap()[1]));
        let saved = write(bytes, &page, &doc).unwrap();
        let prefix = range(&page, 0);
        assert_eq!(saved[prefix.clone()], bytes[prefix]);
        assert_eq!(parse(&saved).doc.unwrap(), doc);
    }
}

// Deleting the empty line between two lists leaves two lists of one kind in a row, which Markdown
// would read as one list. Each pair is written with the other marker and reads back as two lists.
#[test]
fn lists_of_one_kind_in_a_row_stay_apart() {
    for (bytes, marker) in [
        (b"- a\n\n<br>\n\n- b\n\nEnd\n".as_slice(), "* b"),
        (b"- [ ] a\n\n<br>\n\n- [ ] b\n".as_slice(), "* [ ] b"),
        (b"1. a\n\n<br>\n\n1. b\n".as_slice(), "1) b"),
        (b"1) a\n\n<br>\n\n1) b\n".as_slice(), "1. b"),
    ] {
        let page = parse(bytes);
        let mut doc = page.doc.clone().unwrap();
        doc.content.as_mut().unwrap().remove(1);
        let out = write(bytes, &page, &doc).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains(marker), "{text}");
        assert_eq!(parse(&out).doc.unwrap(), doc, "{text}");
        // an edit to the second list keeps it apart from the first one, now written with `*` or `)`
        let page = parse(&out);
        let mut edited = doc.clone();
        edited.content.as_mut().unwrap()[1]
            .content
            .as_mut()
            .unwrap()[0] = page.doc.as_ref().unwrap().children()[0].children()[0].clone();
        let out = write(&out, &page, &edited).unwrap();
        assert_eq!(
            parse(&out).doc.unwrap(),
            edited,
            "{}",
            String::from_utf8_lossy(&out)
        );
    }
}
