use crate::{
    doc::{doc_to_plain_text, inline_text, walk},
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
    pub context: String,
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

fn contains_word(text: &str, word: &str) -> bool {
    // Advance on character boundaries even when a rejected match overlaps the next one.
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find(word) {
        let start = cursor + offset;
        let end = start + word.len();
        if !text[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
            && !text[end..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
        {
            return true;
        }
        cursor = start + text[start..].chars().next().unwrap().len_utf8();
    }
    false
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
    let title = target.display_title().to_lowercase();
    // Single-character titles produce too many coincidental references to be useful.
    if title.chars().nth(1).is_none() {
        return Vec::new();
    }
    live_pages(&state.pages)
        .into_iter()
        .filter_map(|source| {
            if source.id == target_id {
                return None;
            }
            let doc = state.docs.get(&source.id)?;
            if links_to(doc, target_id) {
                return None;
            }
            let text = doc_to_plain_text(doc);
            let line = text
                .lines()
                .find(|line| contains_word(&line.to_lowercase(), &title))?;
            Some(Mention {
                source,
                context: line.chars().take(200).collect(),
            })
        })
        .take(limit)
        .collect()
}
