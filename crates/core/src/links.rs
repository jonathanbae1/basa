use crate::{
    doc::{attr_text, inline_text, readable_date, walk},
    model::{DocNode, PageMeta, WorkspaceState},
    tree::live_pages,
};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkOccurrence {
    pub target_id: String,
    pub context: String,
}

#[derive(Debug, Clone)]
pub struct Backlink<'a> {
    pub source: &'a PageMeta,
    pub contexts: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Mention<'a> {
    pub source: &'a PageMeta,
    pub snippet: String,
    /// Byte offset of the occurrence's title in the source page's plain text.
    pub offset: usize,
}

pub fn page_id_from_href(href: &str) -> Option<&str> {
    let tail = href.strip_prefix("#/page/")?;
    let end = tail
        .find(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c))
        .unwrap_or(tail.len());
    (end > 0).then_some(&tail[..end])
}

fn visit_targets<'a>(node: &'a DocNode, visit: &mut impl FnMut(&'a str)) {
    walk(node, &mut |node, _| {
        if node.kind == "codeBlock" {
            return false;
        }
        if node.kind == "pageLink"
            && let Some(id) = node.attr("id").and_then(Value::as_str)
        {
            visit(id);
        }
        for mark in node
            .marks
            .iter()
            .flatten()
            .filter(|mark| mark.kind == "link")
        {
            if let Some(id) = mark
                .attrs
                .as_ref()
                .and_then(|a| a.get("href"))
                .and_then(Value::as_str)
                .and_then(page_id_from_href)
            {
                visit(id);
            }
        }
        true
    });
}

fn link_blocks(doc: &DocNode, mut visit: impl FnMut(&DocNode)) {
    walk(doc, &mut |node, _| match node.kind.as_str() {
        "paragraph" | "heading" | "detailsSummary" => {
            visit(node);
            false
        }
        "codeBlock" => false,
        _ => true,
    });
}

pub fn links_in_doc(doc: &DocNode) -> Vec<LinkOccurrence> {
    let mut result = Vec::new();
    link_blocks(doc, |block| {
        let mut seen = HashSet::new();
        let mut context = None;
        visit_targets(block, &mut |id| {
            if seen.insert(id) {
                result.push(LinkOccurrence {
                    target_id: id.to_owned(),
                    context: context.get_or_insert_with(|| inline_text(block)).clone(),
                });
            }
        });
    });
    result
}

fn links_to(block: &DocNode, target: &str) -> bool {
    let mut found = false;
    visit_targets(block, &mut |id| found |= id == target);
    found
}

pub fn backlinks_to<'a>(state: &'a WorkspaceState, target_id: &str) -> Vec<Backlink<'a>> {
    live_pages(&state.pages)
        .into_iter()
        .filter_map(|source| {
            if source.id == target_id {
                return None;
            }
            let doc = state.docs.get(&source.id)?;
            let mut contexts = Vec::new();
            link_blocks(doc, |block| {
                if links_to(block, target_id) {
                    contexts.push(inline_text(block));
                }
            });
            (!contexts.is_empty()).then_some(Backlink { source, contexts })
        })
        .collect()
}

pub fn refresh_link_labels(doc: &DocNode, title_of: &dyn Fn(&str) -> Option<String>) -> DocNode {
    fn update(node: &mut DocNode, title_of: &dyn Fn(&str) -> Option<String>) {
        if node.kind == "pageLink"
            && let Some(attrs) = node.attrs.as_mut()
            && let Some(title) = attrs.get("id").and_then(Value::as_str).and_then(title_of)
        {
            attrs.insert("label".into(), Value::String(title));
        }
        for child in node.content.iter_mut().flatten() {
            update(child, title_of);
        }
    }
    let mut result = doc.clone();
    update(&mut result, title_of);
    result
}

fn is_hangul(c: char) -> bool {
    matches!(
        c,
        '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}'
    )
}

const KOREAN_PARTICLES: &[&str] = &[
    "에서", "으로", "은", "는", "이", "가", "을", "를", "의", "에", "로", "와", "과", "도", "만",
];

const MENTION_CONTEXT_BYTES: usize = 60;

/// The text lowercased for comparison, with the original byte offset of every folded byte.
fn folded_with_offsets(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (original, c) in text.char_indices() {
        let before = folded.len();
        if c.is_ascii() {
            folded.push(c.to_ascii_lowercase());
        } else {
            folded.extend(c.to_lowercase());
        }
        offsets.extend(std::iter::repeat_n(original, folded.len() - before));
    }
    offsets.push(text.len());
    (folded, offsets)
}

fn mention_boundary(
    folded: &str,
    start: usize,
    end: usize,
    title_ends_hangul: bool,
    particles: &[String],
) -> bool {
    if folded[..start]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return false;
    }
    let mut rest = &folded[end..];
    if !rest.chars().next().is_some_and(char::is_alphanumeric) {
        return true;
    }
    if !title_ends_hangul {
        return false;
    }
    loop {
        let Some(particle) = particles.iter().find(|p| rest.starts_with(p.as_str())) else {
            return false;
        };
        rest = &rest[particle.len()..];
        if !rest.chars().next().is_some_and(char::is_alphanumeric) {
            return true;
        }
    }
}

fn find_mention(
    text: &str,
    excluded: &[(usize, usize)],
    folded_title: &str,
    title_ends_hangul: bool,
    particles: &[String],
) -> Option<(usize, usize)> {
    if folded_title.is_empty() {
        return None;
    }
    let mut masked = text.as_bytes().to_vec();
    for &(start, end) in excluded {
        for byte in &mut masked[start..end] {
            *byte = b' ';
        }
    }
    let masked = String::from_utf8(masked).ok()?;
    let (folded, offsets) = folded_with_offsets(&masked);
    for (start, _) in folded.match_indices(folded_title) {
        let end = start + folded_title.len();
        if !mention_boundary(&folded, start, end, title_ends_hangul, particles) {
            continue;
        }
        let from = offsets[start];
        let last = offsets[end - 1];
        let length = masked[last..].chars().next().map_or(0, char::len_utf8);
        return Some((from, last + length));
    }
    None
}

fn mention_snippet(text: &str, from: usize, to: usize) -> String {
    let line_start = text[..from].rfind('\n').map_or(0, |index| index + 1);
    let line_end = text[to..]
        .find('\n')
        .map_or(text.len(), |offset| to + offset);
    let left = text.ceil_char_boundary(line_start.max(from.saturating_sub(MENTION_CONTEXT_BYTES)));
    let right = text.floor_char_boundary(line_end.min(to + MENTION_CONTEXT_BYTES));
    let mut snippet = String::new();
    if left != line_start {
        snippet.push('…');
    }
    snippet.push_str(text[left..from].trim_start());
    snippet.push_str(&text[from..to]);
    snippet.push_str(text[to..right].trim_end());
    if right != line_end {
        snippet.push('…');
    }
    snippet
}

#[derive(Default)]
struct MentionText {
    text: String,
    excluded: Vec<(usize, usize)>,
}

impl MentionText {
    fn push_line(&mut self, line: String, ranges: Vec<(usize, usize)>, whole: bool) {
        if line.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        let base = self.text.len();
        if whole {
            self.excluded.push((base, base + line.len()));
        } else {
            self.excluded.extend(
                ranges
                    .into_iter()
                    .map(|(start, end)| (base + start, base + end)),
            );
        }
        self.text.push_str(&line);
    }

    fn push_attr(&mut self, node: &DocNode, key: &str) {
        if let Some(text) = attr_text(node, key).filter(|text| !text.is_empty()) {
            self.push_line(text, Vec::new(), false);
        }
    }
}

fn inline_mention_text(
    node: &DocNode,
    target_id: &str,
    out: &mut String,
    excluded: &mut Vec<(usize, usize)>,
) {
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        match current.kind.as_str() {
            "text" => {
                let text = current.text.as_deref().unwrap_or("");
                let skip = current.marks.as_ref().is_some_and(|marks| {
                    marks.iter().any(|mark| match mark.kind.as_str() {
                        "code" => true,
                        "link" => {
                            mark.attrs
                                .as_ref()
                                .and_then(|attrs| attrs.get("href"))
                                .and_then(Value::as_str)
                                .and_then(page_id_from_href)
                                == Some(target_id)
                        }
                        _ => false,
                    })
                });
                let start = out.len();
                out.push_str(text);
                if skip && !text.is_empty() {
                    excluded.push((start, out.len()));
                }
            }
            "hardBreak" => out.push('\n'),
            "pageLink" => {
                let skip = current.attr("id").and_then(Value::as_str) == Some(target_id);
                if let Some(text) =
                    attr_text(current, "alias").or_else(|| attr_text(current, "label"))
                {
                    let start = out.len();
                    out.push_str(&text);
                    if skip && !text.is_empty() {
                        excluded.push((start, out.len()));
                    }
                }
            }
            "dateMention" => {
                if let Some(date) = attr_text(current, "date") {
                    out.push_str(&readable_date(&date));
                }
            }
            "inlineMath" => {
                if let Some(latex) = attr_text(current, "latex") {
                    out.push_str(&latex);
                }
            }
            _ => pending.extend(current.children().iter().rev()),
        }
    }
}

/// The plain text of `doc`, with the byte ranges of code blocks, inline code and links to
/// `target_id` marked, in the same layout as [`doc::doc_to_plain_text`].
fn mention_text(doc: &DocNode, target_id: &str) -> MentionText {
    let mut result = MentionText::default();
    let mut pending = vec![doc];
    while let Some(node) = pending.pop() {
        match node.kind.as_str() {
            "paragraph" | "heading" | "detailsSummary" => {
                let mut line = String::new();
                let mut ranges = Vec::new();
                inline_mention_text(node, target_id, &mut line, &mut ranges);
                result.push_line(line, ranges, false);
                continue;
            }
            "codeBlock" => {
                result.push_line(inline_text(node), Vec::new(), true);
                continue;
            }
            "image" => result.push_attr(node, "alt"),
            "fileAttachment" => result.push_attr(node, "name"),
            "blockMath" => result.push_attr(node, "latex"),
            "rawBlock" => result.push_attr(node, "text"),
            _ => {}
        }
        pending.extend(node.children().iter().rev());
    }
    result
}

pub fn unlinked_mentions<'a>(
    state: &'a WorkspaceState,
    target_id: &str,
    limit: usize,
) -> Vec<Mention<'a>> {
    if limit == 0 {
        return Vec::new();
    }
    let Some(target) = state.pages.get(target_id) else {
        return Vec::new();
    };
    let title = target.display_title();
    let minimum = if title.chars().any(is_hangul) { 2 } else { 3 };
    if title.chars().count() < minimum {
        return Vec::new();
    }
    let folded_title = folded_with_offsets(title).0;
    let title_ends_hangul = title.chars().next_back().is_some_and(is_hangul);
    let particles: Vec<String> = KOREAN_PARTICLES
        .iter()
        .map(|particle| folded_with_offsets(particle).0)
        .collect();
    live_pages(&state.pages)
        .into_iter()
        .filter_map(|source| {
            if source.id == target_id {
                return None;
            }
            let doc = state.docs.get(&source.id)?;
            let mention = mention_text(doc, target_id);
            let (from, to) = find_mention(
                &mention.text,
                &mention.excluded,
                &folded_title,
                title_ends_hangul,
                &particles,
            )?;
            Some(Mention {
                source,
                snippet: mention_snippet(&mention.text, from, to),
                offset: from,
            })
        })
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::doc_to_plain_text;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn page(id: &str, title: &str) -> PageMeta {
        let mut page = PageMeta::new(id.to_owned(), None, format!("{id}.md"));
        page.title = title.to_owned();
        page
    }

    fn para(text: &str) -> Value {
        json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
    }

    fn bare_para(content: Value) -> Value {
        json!({"type": "paragraph", "content": content})
    }

    fn doc(blocks: Vec<Value>) -> Value {
        json!({"type": "doc", "content": blocks})
    }

    fn workspace(pages: Vec<PageMeta>, docs: Vec<(&str, Value)>) -> WorkspaceState {
        WorkspaceState {
            pages: pages
                .into_iter()
                .map(|page| (page.id.clone(), page))
                .collect::<BTreeMap<_, _>>(),
            docs: docs
                .into_iter()
                .map(|(id, doc)| (id.to_owned(), serde_json::from_value(doc).unwrap()))
                .collect(),
        }
    }

    #[test]
    fn finds_whole_words_case_insensitively_with_the_offset() {
        let state = workspace(
            vec![
                page("target", "Note"),
                page("source", "Source"),
                page("other", "Other"),
            ],
            vec![
                (
                    "source",
                    doc(vec![para("Read the NOTE and a notebook, or notes.")]),
                ),
                ("other", doc(vec![para("notebook notes noted")])),
            ],
        );
        let hits = unlinked_mentions(&state, "target", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source.id, "source");
        let text = doc_to_plain_text(&state.docs["source"]);
        assert_eq!(&text[hits[0].offset..hits[0].offset + "NOTE".len()], "NOTE");
        assert_eq!(hits[0].snippet, "Read the NOTE and a notebook, or notes.");
    }

    #[test]
    fn matches_a_hangul_title_followed_by_a_particle() {
        let particles = [
            "은", "는", "이", "가", "을", "를", "의", "에", "에서", "로", "으로", "와", "과", "도",
            "만",
        ];
        for particle in particles {
            let text = format!("이 페이지{particle} 좋다");
            let state = workspace(
                vec![page("target", "페이지"), page("source", "Source")],
                vec![("source", doc(vec![para(&text)]))],
            );
            let hits = unlinked_mentions(&state, "target", 10);
            assert_eq!(hits.len(), 1, "particle {particle}");
            assert_eq!(hits[0].snippet, text);
        }
        for text in ["페이지입니다", "페이지가나", "페이지도우미"] {
            let state = workspace(
                vec![page("target", "페이지"), page("source", "Source")],
                vec![("source", doc(vec![para(text)]))],
            );
            assert!(unlinked_mentions(&state, "target", 10).is_empty(), "{text}");
        }
    }

    #[test]
    fn excludes_code_and_code_blocks_but_keeps_offsets_aligned() {
        let linked =
            bare_para(json!([{"type": "text", "text": "Note", "marks": [{"type": "code"}]}]));
        let code_block =
            json!({"type": "codeBlock", "content": [{"type": "text", "text": "Note"}]});
        let state = workspace(
            vec![
                page("target", "Note"),
                page("inline", "Inline"),
                page("block", "Block"),
                page("mixed", "Mixed"),
            ],
            vec![
                ("inline", doc(vec![linked])),
                ("block", doc(vec![code_block])),
                (
                    "mixed",
                    doc(vec![
                        json!({"type": "codeBlock", "content": [{"type": "text", "text": "Note"}]}),
                        para("Then Note here."),
                    ]),
                ),
            ],
        );
        let hits = unlinked_mentions(&state, "target", 10);
        assert_eq!(
            hits.iter()
                .map(|hit| hit.source.id.as_str())
                .collect::<Vec<_>>(),
            vec!["mixed"]
        );
        let text = doc_to_plain_text(&state.docs["mixed"]);
        assert_eq!(&text[hits[0].offset..hits[0].offset + 4], "Note");
        assert_eq!(hits[0].snippet, "Then Note here.");
    }

    #[test]
    fn excludes_text_inside_links_to_the_page_and_the_page_itself() {
        let page_link =
            bare_para(json!([{"type": "pageLink", "attrs": {"id": "target", "label": "Note"}}]));
        let link_mark = bare_para(json!([{
            "type": "text",
            "text": "Note",
            "marks": [{"type": "link", "attrs": {"href": "#/page/target"}}],
        }]));
        let state = workspace(
            vec![
                page("target", "Note"),
                page("linked", "Linked"),
                page("marked", "Marked"),
                page("mixed", "Mixed"),
            ],
            vec![
                ("target", doc(vec![para("This is Note itself.")])),
                ("linked", doc(vec![page_link])),
                ("marked", doc(vec![link_mark])),
                (
                    "mixed",
                    doc(vec![
                        bare_para(
                            json!([{"type": "pageLink", "attrs": {"id": "target", "label": "Note"}}]),
                        ),
                        para("But Note is mentioned here."),
                    ]),
                ),
            ],
        );
        let hits = unlinked_mentions(&state, "target", 10);
        assert_eq!(
            hits.iter()
                .map(|hit| hit.source.id.as_str())
                .collect::<Vec<_>>(),
            vec!["mixed"]
        );
        assert_eq!(hits[0].snippet, "But Note is mentioned here.");
    }

    #[test]
    fn skips_titles_shorter_than_three_characters_or_two_hangul_syllables() {
        let state = workspace(
            vec![
                page("latin", "AI"),
                page("letter", "A"),
                page("hangul", "노트"),
                page("short-hangul", "책"),
                page("source", "Source"),
            ],
            vec![("source", doc(vec![para("AI A 노트에서 책")]))],
        );
        assert!(unlinked_mentions(&state, "latin", 10).is_empty());
        assert!(unlinked_mentions(&state, "letter", 10).is_empty());
        assert!(unlinked_mentions(&state, "short-hangul", 10).is_empty());
        let hits = unlinked_mentions(&state, "hangul", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].snippet, "AI A 노트에서 책");
    }

    #[test]
    fn clip_a_long_snippet_around_the_match() {
        let long = format!("{} Note {}", "a".repeat(120), "b".repeat(120));
        let state = workspace(
            vec![page("target", "Note"), page("source", "Source")],
            vec![("source", doc(vec![para(&long)]))],
        );
        let hits = unlinked_mentions(&state, "target", 10);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.starts_with('…'));
        assert!(hits[0].snippet.ends_with('…'));
        assert!(hits[0].snippet.contains("Note"));
        assert!(hits[0].snippet.len() < long.len());
    }
}
