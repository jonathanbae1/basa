use crate::{
    doc::{MarkedBlock, doc_to_plain_text, doc_to_plain_text_marked},
    model::{DocNode, PageMeta, WorkspaceState},
    rich_blocks,
    tags::{matches_key, tags_of},
    title_match::matches_title,
    tree::{ancestors_of, live_pages},
};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSnippet {
    pub before: String,
    pub r#match: String,
    pub after: String,
}

#[derive(Debug, Clone)]
pub struct SearchResult<'a> {
    pub page: &'a PageMeta,
    pub score: f64,
    pub title_match: bool,
    pub snippet: Option<SearchSnippet>,
    pub snippets: Vec<SearchSnippet>,
    pub first_match: Option<String>,
    pub path: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub excluded: Vec<String>,
    pub tags: Vec<String>,
}

/// Decomposes, drops the combining diacritics U+0300–U+036F only, and lowercases the whole
/// string, so a final capital sigma becomes `ς`.
pub fn fold_text(text: &str) -> String {
    // ASCII has no decomposition and no diacritics, and its lowercase is the ASCII one.
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .collect::<String>()
        .to_lowercase()
}

pub fn tokenize(query: &str) -> Vec<String> {
    fold_text(query)
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

pub fn parse_query(query: &str) -> ParsedQuery {
    let mut rest = query;
    let mut parsed = ParsedQuery::default();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let negative = rest
            .strip_prefix('-')
            .is_some_and(|tail| tail.chars().next().is_some_and(|c| !c.is_whitespace()));
        if negative {
            rest = &rest[1..];
        }
        let token;
        let quoted = rest.starts_with('"');
        if quoted {
            let inner = &rest[1..];
            let (phrase, next) = inner.split_once('"').unwrap_or((inner, ""));
            token = fold_text(phrase)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            rest = next;
        } else {
            let split = rest.find(char::is_whitespace).unwrap_or(rest.len());
            token = fold_text(&rest[..split]);
            rest = &rest[split..];
        }
        if token.is_empty() {
            continue;
        }
        if negative {
            parsed.excluded.push(token);
        } else if !quoted
            && let Some(tag) = token
                .strip_prefix('#')
                .filter(|t| !t.is_empty() && !t.starts_with('#'))
        {
            parsed.tags.push(tag.to_owned());
        } else {
            parsed.terms.push(token);
        }
    }
    parsed
}

struct Score {
    value: f64,
    title: bool,
}

fn score(query: &ParsedQuery, phrase: &str, title: &str, body: &str, age: f64) -> Option<Score> {
    if query
        .excluded
        .iter()
        .any(|term| title.contains(term) || body.contains(term))
    {
        return None;
    }
    let mut points = 0.0;
    let mut title_match = true;
    let phrase_in_body = !phrase.is_empty() && body.contains(phrase);
    if !phrase.is_empty() {
        points += if title == phrase {
            30.0
        } else if title.starts_with(phrase) {
            15.0
        } else {
            0.0
        };
    }
    if phrase_in_body {
        points += 6.0;
    }
    for term in &query.terms {
        let count = body.matches(term).take(5).count();
        if title.contains(term) {
            points += if title.starts_with(term) { 12.0 } else { 8.0 };
        } else if count > 0 {
            // The body makes the hit eligible, but the title may still match without a bonus.
            title_match = title_match && matches_title(title, term);
        } else if matches_title(title, term) {
            points += 7.5;
        } else {
            return None;
        }
        points += count as f64;
    }
    Some(Score {
        value: points + (2.0 - age / 2_592_000_000.0).max(0.0),
        title: title_match,
    })
}

const CONTEXT_BYTES: usize = 60;

/// A display block of the plain text, in the bytes of the folded text, with its summary.
type FoldedBlock<'a> = (Range<usize>, &'a str);

/// Where each marked block lies in the folded text. A block starts and ends at a line break, which no
/// folding crosses.
fn folded_blocks<'a>(text: &str, blocks: &'a [MarkedBlock]) -> Vec<FoldedBlock<'a>> {
    let (mut at, mut folded) = (0, 0);
    blocks
        .iter()
        .map(|block| {
            folded += fold_text(&text[at..block.range.start]).len();
            let start = folded;
            folded += fold_text(&text[block.range.clone()]).len();
            at = block.range.end;
            (start..folded, block.mark.as_str())
        })
        .collect()
}

/// For each byte of the folded text, where the character it came from starts in `text`, and `text`'s end. A syllable
/// that folds into several letters is the origin of all of them.
fn folded_offsets(text: &str, folded_len: usize) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(folded_len + 1);
    for (original, c) in text.char_indices() {
        let length = std::iter::once(c)
            .nfd()
            .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
            .flat_map(char::to_lowercase)
            .map(char::len_utf8)
            .sum::<usize>();
        offsets.extend(std::iter::repeat_n(original, length));
    }
    offsets.push(text.len());
    offsets
}

/// The whole characters that a match, not empty, in the folded text came from.
fn original_range(offsets: &[usize], folded: Range<usize>) -> Range<usize> {
    let last = offsets[folded.end - 1];
    let mut to = folded.end;
    while offsets[to] == last {
        to += 1;
    }
    offsets[folded.start]..offsets[to]
}

/// Where in `text` the first match of `term` is. Both `term` and `folded` come from `fold_text`, `folded` from `text`.
pub fn find_folded(text: &str, folded: &str, term: &str) -> Option<Range<usize>> {
    if term.is_empty() {
        return None;
    }
    let start = folded.find(term)?;
    let offsets = folded_offsets(text, folded.len());
    Some(original_range(&offsets, start..start + term.len()))
}

/// The excerpts of the hits, each with the text it matched. A hit inside a display block is one excerpt
/// for the whole block: its summary is `before`, and `match` and `after` are empty.
fn snippets(
    text: &str,
    folded: &str,
    blocks: &[FoldedBlock<'_>],
    phrase: &str,
    terms: &[String],
    count: usize,
) -> Vec<(SearchSnippet, String)> {
    // The folded start, the folded end and the block of each hit.
    let mut selected = Vec::<(usize, usize, Option<usize>)>::new();
    let phrases = (terms.len() > 1).then_some(phrase);
    let needles = phrases.into_iter().chain(terms.iter().map(String::as_str));
    // Reserve nearby hits in phrase/query order, then present the selections in body order.
    'needles: for needle in needles {
        for (start, _) in folded.match_indices(needle) {
            let block = blocks.iter().position(|(range, _)| range.contains(&start));
            let taken = if block.is_some() {
                selected.iter().any(|hit| hit.2 == block)
            } else {
                selected.iter().any(|&(left, right, hit)| {
                    hit.is_none()
                        && (left.saturating_sub(CONTEXT_BYTES)..=right + CONTEXT_BYTES)
                            .contains(&start)
                })
            };
            if taken {
                continue;
            }
            selected.push((start, start + needle.len(), block));
            if selected.len() == count.max(1) {
                break 'needles;
            }
        }
    }
    if selected.is_empty() {
        return Vec::new();
    }
    selected.sort_unstable();
    let offsets = folded_offsets(text, folded.len());
    let mut result = Vec::with_capacity(selected.len());
    for (start, end, block) in selected {
        if let Some(block) = block {
            let snippet = SearchSnippet {
                before: blocks[block].1.to_owned(),
                r#match: String::new(),
                after: String::new(),
            };
            result.push((snippet, folded[start..end].to_owned()));
            continue;
        }
        let Range {
            start: from,
            end: to,
        } = original_range(&offsets, start..end);
        let line_start = text[..from].rfind('\n').map_or(0, |index| index + 1);
        let line_end = text[to..]
            .find('\n')
            .map_or(text.len(), |offset| to + offset);
        let left = text.ceil_char_boundary(line_start.max(from.saturating_sub(CONTEXT_BYTES)));
        let right = text.floor_char_boundary(line_end.min(to + CONTEXT_BYTES));
        let mut before = String::new();
        if left != line_start {
            before.push('…');
        }
        before.push_str(text[left..from].trim_start());
        let mut after = text[to..right].trim_end().to_owned();
        if right != line_end {
            after.push('…');
        }
        let matched = text[from..to].to_owned();
        let snippet = SearchSnippet {
            before,
            r#match: matched.clone(),
            after,
        };
        result.push((snippet, matched));
    }
    result
}

/// The text the terms are matched against; a tag-only query reads no body.
fn plain_text(query: &ParsedQuery, doc: Option<&DocNode>) -> String {
    if query.terms.is_empty() && query.excluded.is_empty() {
        String::new()
    } else {
        doc.map(doc_to_plain_text).unwrap_or_default()
    }
}

/// [`plain_text`] with the display blocks that stand for their summaries.
fn plain_text_marked(query: &ParsedQuery, doc: Option<&DocNode>) -> (String, Vec<MarkedBlock>) {
    if query.terms.is_empty() && query.excluded.is_empty() {
        Default::default()
    } else {
        doc.map(|doc| doc_to_plain_text_marked(doc, rich_blocks::node_summary))
            .unwrap_or_default()
    }
}

pub fn search_workspace<'a>(
    state: &'a WorkspaceState,
    query: &str,
    limit: usize,
    snippet_count: usize,
    now: f64,
) -> Vec<SearchResult<'a>> {
    search_workspace_where(state, query, limit, snippet_count, now, |_| true)
}

/// A page that a query matches.
#[derive(Debug, Clone, Copy)]
pub struct Ranked<'a> {
    pub page: &'a PageMeta,
    pub score: f64,
    pub title_match: bool,
}

/// Every live page that matches, best first. `include` is asked once for each page, before its body is read.
pub fn rank_workspace<'a>(
    state: &'a WorkspaceState,
    query: &ParsedQuery,
    now: f64,
    include: impl Fn(&str) -> bool,
) -> Vec<Ranked<'a>> {
    if query.terms.is_empty() && query.tags.is_empty() {
        return Vec::new();
    }
    let phrase = query.terms.join(" ");
    let mut hits = Vec::new();
    for page in live_pages(&state.pages) {
        if !include(&page.id) {
            continue;
        }
        let doc = state.docs.get(&page.id);
        if !query.tags.is_empty() {
            let tags: Vec<_> = tags_of(page, doc)
                .into_iter()
                .map(|tag| fold_text(&tag))
                .collect();
            if !query
                .tags
                .iter()
                .all(|wanted| tags.iter().any(|tag| matches_key(tag, wanted)))
            {
                continue;
            }
        }
        let folded = fold_text(&plain_text(query, doc));
        let title = fold_text(page.display_title());
        if let Some(score) = score(query, &phrase, &title, &folded, now - page.updated_at) {
            hits.push(Ranked {
                page,
                score: score.value,
                title_match: score.title,
            });
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.page.updated_at.total_cmp(&a.page.updated_at))
    });
    hits
}

/// Apply the caller's scope before reading document bodies, ranking and truncation.
pub fn search_workspace_where<'a>(
    state: &'a WorkspaceState,
    query: &str,
    limit: usize,
    snippet_count: usize,
    now: f64,
    include: impl Fn(&str) -> bool,
) -> Vec<SearchResult<'a>> {
    if limit == 0 {
        return Vec::new();
    }
    let query = parse_query(query);
    let phrase = query.terms.join(" ");
    rank_workspace(state, &query, now, include)
        .into_iter()
        .take(limit)
        .map(
            |Ranked {
                 page,
                 score,
                 title_match,
             }| {
                let (text, blocks) = plain_text_marked(&query, state.docs.get(&page.id));
                let folded = fold_text(&text);
                let blocks = folded_blocks(&text, &blocks);
                let found = snippets(
                    &text,
                    &folded,
                    &blocks,
                    &phrase,
                    &query.terms,
                    snippet_count,
                );
                let first_match = found.first().map(|(_, matched)| matched.clone());
                let snippets: Vec<_> = found.into_iter().map(|(snippet, _)| snippet).collect();
                let path = ancestors_of(&state.pages, &page.id)
                    .into_iter()
                    .rev()
                    .map(|p| p.display_title().to_owned())
                    .collect();
                SearchResult {
                    page,
                    score,
                    title_match,
                    snippet: snippets.first().cloned(),
                    first_match,
                    snippets,
                    path,
                }
            },
        )
        .collect()
}

pub fn find_pages_by_title<'a>(
    state: &'a WorkspaceState,
    query: &str,
    limit: usize,
) -> Vec<&'a PageMeta> {
    if limit == 0 {
        return Vec::new();
    }
    let query = fold_text(query.trim());
    let mut pages = live_pages(&state.pages);
    if !query.is_empty() {
        let mut ranked: Vec<_> = pages
            .into_iter()
            .filter_map(|page| {
                let title = fold_text(page.display_title());
                let position = title.find(&query)?;
                let bucket = if title == query {
                    0
                } else if position == 0 {
                    1
                } else {
                    2
                };
                Some(((bucket, title.len()), page))
            })
            .collect();
        ranked.sort_by_key(|&(rank, _)| rank);
        pages = ranked
            .into_iter()
            .take(limit)
            .map(|(_, page)| page)
            .collect();
    }
    pages.truncate(limit);
    pages
}

pub fn page_id_by_title(state: &WorkspaceState, title: &str) -> Option<String> {
    let title = fold_text(title.trim());
    for candidate in live_pages(&state.pages) {
        if fold_text(candidate.display_title()) == title {
            return Some(candidate.id.clone());
        }
    }
    None
}

pub fn resolve_link_target(state: &WorkspaceState, target: &str) -> Option<String> {
    let target = target.trim();
    let ext = crate::vault_paths::extension(target);
    let target = if matches!(ext.as_str(), "md" | "canvas") {
        crate::vault_paths::strip_extension(target)
    } else {
        target
    };
    page_id_by_title(state, target).or_else(|| {
        target
            .rsplit_once('/')
            .and_then(|(_, name)| page_id_by_title(state, name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_covers_whole_characters_of_the_original() {
        let find = |text: &str, term: &str| {
            find_folded(text, &fold_text(text), &fold_text(term))
                .map(|range| text[range].to_owned())
        };
        assert_eq!(find("지난 회의록 정리", "회의"), Some("회의".into()));
        // a syllable being typed matches the one it starts
        assert_eq!(find("오늘 한국", "하"), Some("한".into()));
        assert_eq!(find("Un CAFÉ noir", "café"), Some("CAFÉ".into()));
        assert_eq!(find("plain", "x"), None);
        assert_eq!(find("plain", ""), None);
    }
}
