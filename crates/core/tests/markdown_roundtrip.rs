use basa_core::{
    envelope::{GroupConstruct, LIMITS, SpanKind, parse_page},
    markdown::{
        Limits, NoNamer, NoResolver, parse,
        parse::{code_block_lines, markdown_to_page},
        serialize,
        serialize::{callout_icon, page_to_markdown},
        writeback::write_back,
    },
    model::DocNode,
    report::{ReadOnlyReason, Report},
};
use serde_json::json;

#[test]
fn bid_fixtures_read_and_regenerate() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/e2");
    let mut cases: Vec<_> = root
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("bid-")
        })
        .collect();
    cases.sort();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let md = std::fs::read_to_string(case.join("input.md")).unwrap();
        let expected: DocNode =
            serde_json::from_slice(&std::fs::read(case.join("expected.json")).unwrap()).unwrap();
        assert_eq!(
            parse(&md, &NoResolver, LIMITS).unwrap(),
            expected,
            "{}",
            case.display()
        );
        assert_eq!(
            serialize(&expected, &NoNamer),
            std::fs::read_to_string(case.join("expected.md")).unwrap(),
            "{}",
            case.display()
        );
    }
}

#[test]
fn marked_quote_header_does_not_open_callout_or_panic() {
    let doc = parse("> **[!tip] Title**\n> body", &NoResolver, LIMITS).unwrap();
    assert_eq!(
        serde_json::to_value(doc).unwrap(),
        json!({"type":"doc","content":[{"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","marks":[{"type":"bold"}],"text":"[!tip] Title"},{"type":"text","text":" body"}]}]}]})
    );
}

#[test]
fn a_paragraph_of_only_a_list_marker_reads_back_as_that_paragraph() {
    for marker in ["-", "+", "1.", "2)"] {
        let doc: DocNode = serde_json::from_value(json!({"type":"doc","content":[
            {"type":"paragraph","content":[{"type":"text","text":"ff"}]},
            {"type":"paragraph","content":[{"type":"text","text":marker}]}
        ]}))
        .unwrap();
        let written = serialize(&doc, &NoNamer);
        assert_eq!(
            parse(&written, &NoResolver, LIMITS).unwrap(),
            doc,
            "{written}"
        );
    }
}

#[test]
fn literal_bullet_after_a_quoted_break_stays_in_the_paragraph() {
    let doc = parse("> intro  \n+\n> `code`", &NoResolver, LIMITS).unwrap();
    let written = serialize(&doc, &NoNamer);
    assert_eq!(
        parse(&written, &NoResolver, LIMITS).unwrap(),
        doc,
        "{written}"
    );
}

#[test]
fn body_and_envelope_use_distinct_byte_limits() {
    let limits = Limits { max_input_bytes: 1 };
    let report = parse("é", &NoResolver, limits).unwrap_err();
    assert_eq!(
        report,
        Report::InputTooLarge {
            source: "markdown".into(),
            limit: 1,
            actual: 2
        }
    );
    let page = parse_page(b"\xef\xbb\xbf\xff", &NoResolver, limits);
    assert_eq!(page.read_only, Some(ReadOnlyReason::InvalidUtf8));
    assert_eq!(
        page.spans
            .iter()
            .map(|s| (&s.kind, s.range.clone()))
            .collect::<Vec<_>>(),
        [(&SpanKind::Bom, 0..3), (&SpanKind::Block(0), 3..4)]
    );
    assert_eq!(
        page.doc.unwrap().children()[0].children()[0]
            .text
            .as_deref(),
        Some("�")
    );
    let (title, doc) = markdown_to_page("#\n\nBody", "fallback", &NoResolver, LIMITS).unwrap();
    assert_eq!(title, "fallback");
    assert_eq!(serialize(&doc, &NoNamer), "Body\n");
}

#[test]
fn grouped_media_and_literal_code_use_original_byte_spans() {
    let source = "**é ![a](x) after**\r\n\r\n> ```\r\n> x\r\n> ```\r\n\r\nend";
    let page = parse_page(source.as_bytes(), &NoResolver, LIMITS);
    assert_eq!(page.groups, [GroupConstruct::MediaParagraph]);
    assert_eq!(page.spans[0].kind, SpanKind::Group(vec![0, 1, 2]));
    let start = source.find("> ```").unwrap();
    let end = source.find("\r\n\r\nend").unwrap() + 2;
    assert_eq!(page.spans[0].range, 0..start);
    assert_eq!(code_block_lines(source), vec![start..end]);
}

#[test]
fn a_split_paragraph_piece_starts_at_its_own_token() {
    // EN-5: a code span at its backtick, emphasised text after its delimiter, even at a line start.
    for (source, piece) in [
        ("x ![l](img/a.png) `c`\n", "`c`"),
        ("x ![l](img/a.png \"t\")\n*em* launch\n", "em* launch"),
    ] {
        let page = parse_page(source.as_bytes(), &NoResolver, LIMITS);
        assert_eq!(
            page.spans[2].range.start,
            source.find(piece).unwrap(),
            "{source:?}"
        );
    }
}

#[test]
fn page_heading_and_icon_follow_js_boundaries() {
    let doc = parse("# Original", &NoResolver, LIMITS).unwrap();
    assert_eq!(
        page_to_markdown("\u{feff}A\nB\u{a0}", &doc, &NoNamer),
        "# A\nB\n\n# Original\n"
    );
    assert_eq!(
        callout_icon(&format!(" {} ", "🦀".repeat(8))),
        Some("🦀".repeat(8))
    );
    assert_eq!(callout_icon(&"🦀".repeat(9)), None);
}

#[test]
fn write_back_uses_an_order_preserving_unit_match() {
    let bytes = b"* One  \n\n_Second_\n\nThird";
    let base = parse_page(bytes, &NoResolver, LIMITS);
    let mut new = base.doc.clone().unwrap();
    new.content.as_mut().unwrap().rotate_right(1);
    assert_eq!(
        write_back(bytes, &base, &new, &NoNamer, &NoResolver).unwrap(),
        b"Third\n\n* One  \n\n_Second_\n\n"
    );
}
