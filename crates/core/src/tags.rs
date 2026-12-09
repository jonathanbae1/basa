use crate::{
    doc::walk,
    model::{DocNode, PageId, PageMeta, WorkspaceState},
    tree::active_pages,
};
use std::collections::{BTreeMap, HashSet};

fn tag_tokens(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('#').filter_map(|(offset, _)| {
        if !text[..offset]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || c == '(')
        {
            return None;
        }
        let suffix = &text[offset + 1..];
        let end = suffix
            .find(|c: char| !c.is_alphanumeric() && !"-_/".contains(c))
            .unwrap_or(suffix.len());
        let tag = &suffix[..end];
        tag.chars().any(|c| !c.is_numeric()).then_some(tag)
    })
}

pub fn inline_tags(doc: Option<&DocNode>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut tags = Vec::new();
    if let Some(doc) = doc {
        walk(doc, &mut |node, _| {
            if matches!(node.kind.as_str(), "codeBlock" | "pageLink" | "image") {
                return false;
            }
            if node.kind == "text"
                && !node
                    .marks
                    .iter()
                    .flatten()
                    .any(|mark| matches!(mark.kind.as_str(), "link" | "code"))
                && let Some(text) = &node.text
            {
                for tag in tag_tokens(text) {
                    if seen.insert(tag) {
                        tags.push(tag.to_owned());
                    }
                }
            }
            true
        });
    }
    tags
}

pub fn tags_of(page: &PageMeta, doc: Option<&DocNode>) -> Vec<String> {
    let mut tags = page.tags.clone();
    tags.extend(
        inline_tags(doc)
            .into_iter()
            .filter(|tag| !page.tags.contains(tag)),
    );
    tags
}

pub(crate) fn matches_key(tag: &str, wanted: &str) -> bool {
    tag == wanted
        || tag
            .strip_prefix(wanted)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

pub fn tag_matches(tag: &str, wanted: &str) -> bool {
    matches_key(&tag.to_lowercase(), &wanted.to_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagSummary {
    pub tag: String,
    pub pages: Vec<PageId>,
}

pub fn collect_tags(state: &WorkspaceState) -> Vec<TagSummary> {
    let mut groups = BTreeMap::new();
    for page in active_pages(&state.pages) {
        for tag in tags_of(page, state.docs.get(&page.id)) {
            let TagSummary { pages, .. } =
                groups
                    .entry(tag.to_lowercase())
                    .or_insert_with(|| TagSummary {
                        tag,
                        pages: Vec::new(),
                    });
            if pages.last() != Some(&page.id) {
                pages.push(page.id.clone());
            }
        }
    }
    groups.into_values().collect()
}

pub fn pages_with_tag<'a>(state: &'a WorkspaceState, wanted: &str) -> Vec<&'a PageMeta> {
    let wanted = wanted.to_lowercase();
    active_pages(&state.pages)
        .into_iter()
        .filter(|page| {
            tags_of(page, state.docs.get(&page.id))
                .into_iter()
                .any(|tag| matches_key(&tag.to_lowercase(), &wanted))
        })
        .collect()
}

pub fn tag_color(tag: &str) -> &'static str {
    let root = tag.split('/').next().unwrap_or_default().to_lowercase();
    let color = root.chars().fold(0, |hash, c| {
        let mut units = [0; 2];
        (hash * 31 + usize::from(c.encode_utf16(&mut units)[0])) % 8
    });
    crate::model::COLORS[color + 1]
}
