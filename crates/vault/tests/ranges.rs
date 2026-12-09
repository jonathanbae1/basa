mod support;
use basa_core::{
    envelope::{GroupConstruct, Page, Span, SpanKind, check_spans},
    report::ReadOnlyReason,
};
use basa_vault::session::PageRef;
#[test]
fn env10_fixture_partitions_and_invalid_utf8() {
    for name in [
        "obsidian-small",
        "older-layout",
        "encoding-bom",
        "encoding-crlf",
        "encoding-invalid-utf8",
        "encoding-no-eol",
    ] {
        let temp = support::Temp::new(name);
        let vault = temp.open();
        let expected = if name.starts_with("encoding-") {
            support::expected(name, "readonly.json")
        } else {
            serde_json::json!({})
        };
        for meta in vault.index().state.pages.values() {
            if !temp.root.join(&meta.path).is_file() {
                continue;
            }
            let read = vault.read_page(&PageRef::Path(meta.path.clone())).unwrap();
            check_spans(
                &read.page,
                read.bytes.len(),
                &[GroupConstruct::List, GroupConstruct::Table],
            )
            .unwrap_or_else(|e| panic!("{name}/{}: {e}", meta.path));
            let joined: Vec<_> = read
                .page
                .spans
                .iter()
                .flat_map(|s| read.bytes[s.range.clone()].iter().copied())
                .collect();
            assert_eq!(joined, read.bytes, "{name}/{} span bytes differ", meta.path);
            if expected.get(&meta.path).is_some() {
                assert_eq!(
                    read.read_only,
                    Some(ReadOnlyReason::InvalidUtf8),
                    "{name}/{} reason differs",
                    meta.path
                );
            } else if name.starts_with("encoding-") {
                assert_ne!(
                    read.read_only,
                    Some(ReadOnlyReason::InvalidUtf8),
                    "{name}/{} unexpectedly invalid",
                    meta.path
                );
            }
        }
    }
}
fn page(spans: Vec<Span>, groups: Vec<GroupConstruct>) -> Page {
    Page {
        spans,
        doc: Some(basa_core::model::DocNode::new("doc").with_content(vec![
            basa_core::model::DocNode::new("paragraph"),
            basa_core::model::DocNode::new("paragraph"),
        ])),
        frontmatter: None,
        read_only: None,
        groups,
    }
}
#[test]
fn env10_rejects_gap_overlap_and_unapproved_group() {
    let span = |range, kind| Span { range, kind };
    let gap = page(
        vec![
            span(0..1, SpanKind::Block(0)),
            span(2..3, SpanKind::Block(1)),
        ],
        vec![],
    );
    let overlap = page(
        vec![
            span(0..2, SpanKind::Block(0)),
            span(1..3, SpanKind::Block(1)),
        ],
        vec![],
    );
    let group = page(
        vec![span(0..3, SpanKind::Group(vec![0, 1]))],
        vec![GroupConstruct::MediaParagraph],
    );
    for (label, p) in [
        ("gap", gap),
        ("overlap", overlap),
        ("unapproved group", group),
    ] {
        assert!(
            check_spans(&p, 3, &[GroupConstruct::List, GroupConstruct::Table]).is_err(),
            "ENV-10 accepted {label}"
        );
    }
}
