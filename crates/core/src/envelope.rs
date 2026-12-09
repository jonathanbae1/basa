//! The page envelope: a page file as a partition of byte spans (`spec/FORMAT.md` ENV-1 to
//! ENV-11, UTF-1 to UTF-4).

use crate::markdown::{Limits, Resolver};
use crate::model::DocNode;
use crate::report::ReadOnlyReason;
use std::ops::Range;

/// `MAX_PAGE_BYTES` (LIM-1): a page file over this many bytes opens read-only.
pub const MAX_PAGE_BYTES: usize = 4_000_000;
/// `MAX_INPUT_BYTES` (LIM-2): a Markdown string over this many bytes is rejected by the mapping.
pub const MAX_INPUT_BYTES: usize = 4_000_000;
/// `MAX_SCAN_BYTES` (LIM-3): a file over this many bytes is never read.
pub const MAX_SCAN_BYTES: usize = 32 * 1024 * 1024;

pub const LIMITS: Limits = Limits {
    max_input_bytes: MAX_INPUT_BYTES,
};

/// Index of a top-level block in `Page::doc.content`.
pub type BlockIdx = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanKind {
    /// `EF BB BF` at offset 0 (ENV-2).
    Bom,
    /// The YAML block with its delimiters (ENV-3).
    Frontmatter,
    /// One top-level block (ENV-4, ENV-5, ENV-6).
    Block(BlockIdx),
    /// Consecutive blocks from one allowlisted construct (ENV-7).
    Group(Vec<BlockIdx>),
    /// Bytes the mapping did not read (ENV-9).
    Opaque,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Byte range in the file as stored (ENV-11).
    pub range: Range<usize>,
    pub kind: SpanKind,
}

/// Which construct a `Group` came from; the allowlist of ENV-7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupConstruct {
    List,
    Table,
    /// A media paragraph.
    MediaParagraph,
}

/// A parsed page file. `doc` is `None` only for the over-limit shape of ENV-9.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub spans: Vec<Span>,
    pub doc: Option<DocNode>,
    /// The parsed frontmatter mapping, when there is a frontmatter span and it parsed.
    pub frontmatter: Option<serde_json::Map<String, serde_json::Value>>,
    /// The first reason by LIM-6 precedence, if any.
    pub read_only: Option<ReadOnlyReason>,
    /// The construct each `Group` span came from, in span order (for the ENV-10 checker).
    pub groups: Vec<GroupConstruct>,
}

/// One replacement made while decoding invalid UTF-8 (UTF-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replacement {
    pub decoded_start: usize,
    pub original_start: usize,
    pub original_len: usize,
}

/// Decoded-to-original offset map; empty for valid UTF-8 (UTF-3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OffsetMap {
    pub replacements: Vec<Replacement>,
}

const REPLACEMENT_LEN: usize = 3;

impl OffsetMap {
    /// UTF-3: `d` plus `original_len - 3` for each replacement ending at or before `d`; a `d`
    /// inside a replacement maps to its `original_start`.
    pub fn to_original(&self, d: usize) -> usize {
        let mut shift: isize = 0;
        for r in &self.replacements {
            let end = r.decoded_start + REPLACEMENT_LEN;
            if end <= d {
                shift += r.original_len as isize - REPLACEMENT_LEN as isize;
            } else if d > r.decoded_start {
                return r.original_start;
            } else {
                break;
            }
        }
        (d as isize + shift) as usize
    }
}

/// UTF-1 and UTF-2: borrow valid UTF-8 as is; otherwise decode lossily with an offset map.
/// Returns `(text, map, valid)`.
pub fn decode(bytes: &[u8]) -> (std::borrow::Cow<'_, str>, OffsetMap, bool) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (std::borrow::Cow::Borrowed(s), OffsetMap::default(), true);
    }
    let mut out = String::with_capacity(bytes.len() + 8);
    let mut map = OffsetMap::default();
    for chunk in bytes.utf8_chunks() {
        let original_start = chunk.valid().as_ptr() as usize - bytes.as_ptr() as usize;
        out.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            map.replacements.push(Replacement {
                decoded_start: out.len(),
                original_start: original_start + chunk.valid().len(),
                original_len: chunk.invalid().len(),
            });
            out.push('\u{FFFD}');
        }
    }
    (std::borrow::Cow::Owned(out), map, false)
}

/// Parse a page file's bytes into spans, block tree and read-only reason (ENV-1..ENV-11).
pub fn parse_page(bytes: &[u8], resolver: &dyn Resolver, limits: Limits) -> Page {
    crate::markdown::parse::parse_page_impl(bytes, resolver, limits)
}

/// The ENV-10 checker: `Ok` iff the spans partition `[0, len)`, every top-level block of `doc`
/// is covered by exactly one `Block` or `Group` span, and every group is on `allowed`.
pub fn check_spans(page: &Page, len: usize, allowed: &[GroupConstruct]) -> Result<(), String> {
    let mut at = 0usize;
    for (i, s) in page.spans.iter().enumerate() {
        if s.range.start != at {
            return Err(format!(
                "span {i} starts at {} but the previous ended at {at}",
                s.range.start
            ));
        }
        if s.range.end < s.range.start {
            return Err(format!("span {i} is reversed"));
        }
        let empty_ok = matches!(s.kind, SpanKind::Block(0)) && page.spans.len() <= 3;
        if s.range.is_empty() && !empty_ok {
            return Err(format!("span {i} is empty"));
        }
        at = s.range.end;
    }
    if at != len {
        return Err(format!("spans end at {at}, file length is {len}"));
    }
    let blocks = page.doc.as_ref().map_or(0, |d| d.children().len());
    let mut covered = vec![0u32; blocks];
    let mut group_no = 0usize;
    for s in &page.spans {
        match &s.kind {
            SpanKind::Block(i) => {
                *covered
                    .get_mut(*i)
                    .ok_or(format!("block {i} out of range"))? += 1;
            }
            SpanKind::Group(ix) => {
                let construct = page.groups.get(group_no).ok_or("group without construct")?;
                group_no += 1;
                if !allowed.contains(construct) {
                    return Err(format!("group {construct:?} not on the allowlist"));
                }
                if ix.len() < 2 || ix.windows(2).any(|w| w[1] != w[0] + 1) {
                    return Err(format!("group {ix:?} is not consecutive"));
                }
                for i in ix {
                    *covered
                        .get_mut(*i)
                        .ok_or(format!("block {i} out of range"))? += 1;
                }
            }
            _ => {}
        }
    }
    let opaque = page.spans.iter().any(|s| s.kind == SpanKind::Opaque);
    if !opaque && let Some(i) = covered.iter().position(|c| *c != 1) {
        return Err(format!("block {i} is covered {} times", covered[i]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf3_example_maps_offsets() {
        let bytes = b"a\n\n\xFFb\n\nc\n";
        let (text, map, valid) = decode(bytes);
        assert!(!valid);
        assert_eq!(text, "a\n\n\u{FFFD}b\n\nc\n");
        assert_eq!(
            map.replacements,
            vec![Replacement {
                decoded_start: 3,
                original_start: 3,
                original_len: 1
            }]
        );
        assert_eq!(map.to_original(3), 3);
        assert_eq!(map.to_original(9), 7);
        assert_eq!(map.to_original(11), 9);
        assert_eq!(map.to_original(4), 3);
    }

    fn page(
        spans: Vec<(Range<usize>, SpanKind)>,
        blocks: usize,
        groups: Vec<GroupConstruct>,
    ) -> Page {
        let doc = DocNode::new("doc")
            .with_content((0..blocks).map(|_| DocNode::new("paragraph")).collect());
        Page {
            spans: spans
                .into_iter()
                .map(|(range, kind)| Span { range, kind })
                .collect(),
            doc: Some(doc),
            frontmatter: None,
            read_only: None,
            groups,
        }
    }

    const ALLOWED: &[GroupConstruct] = &[GroupConstruct::List, GroupConstruct::Table];

    #[test]
    fn env10_accepts_example_1() {
        let p = page(
            vec![
                (0..16, SpanKind::Frontmatter),
                (16..22, SpanKind::Block(0)),
                (22..32, SpanKind::Block(1)),
                (32..45, SpanKind::Group(vec![2, 3])),
                (45..62, SpanKind::Block(4)),
            ],
            5,
            vec![GroupConstruct::List],
        );
        assert_eq!(check_spans(&p, 62, ALLOWED), Ok(()));
    }

    #[test]
    fn env10_negative_controls_fail() {
        let gap = page(
            vec![(0..5, SpanKind::Block(0)), (6..10, SpanKind::Block(1))],
            2,
            vec![],
        );
        assert!(check_spans(&gap, 10, ALLOWED).is_err());
        let overlap = page(
            vec![(0..6, SpanKind::Block(0)), (5..10, SpanKind::Block(1))],
            2,
            vec![],
        );
        assert!(check_spans(&overlap, 10, ALLOWED).is_err());
        let bad_group = page(
            vec![(0..10, SpanKind::Group(vec![0, 1]))],
            2,
            vec![GroupConstruct::MediaParagraph],
        );
        assert!(check_spans(&bad_group, 10, ALLOWED).is_err());
        let whole_file_one_span = page(vec![(0..10, SpanKind::Block(0))], 3, vec![]);
        assert!(check_spans(&whole_file_one_span, 10, ALLOWED).is_err());
    }

    #[test]
    fn env8_empty_file_is_one_empty_block() {
        let p = page(vec![(0..0, SpanKind::Block(0))], 1, vec![]);
        assert_eq!(check_spans(&p, 0, ALLOWED), Ok(()));
    }
}
