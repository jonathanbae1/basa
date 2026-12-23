//! Block addressing (`spec/AGENT-API.md` section 3.4): an `Address` names a top-level block
//! of a base revision, by its `^id` or by the headings that enclose it and its position among
//! that section's own blocks. The heading text, path and
//! occurrence rules are the ones reads and searches use to hand addresses out (`locations`),
//! so an address copied from a read resolves to the block it was copied from.

use crate::doc::inline_text;
use crate::envelope::{BlockIdx, Page, SpanKind};
use crate::model::DocNode;
use crate::ops::Address;
use serde::Serialize;
use std::collections::BTreeMap;

/// One block a path-form address may name, when several sections share the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The section's ordinal among the sections with this heading path; `None` for blocks that
    /// share one `^id` (BID-7), which are told apart by `block_index` alone.
    pub occurrence: Option<usize>,
    pub block_index: BlockIdx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressError {
    /// `block_not_found`.
    NotFound,
    /// `ambiguous`: more than one block matches and the address cannot tell them apart.
    Ambiguous(Vec<Candidate>),
    /// `append` was given an address that is not a heading address without `index`.
    NotASection,
}

/// A heading's text as addresses see it: plain text with inline marks removed, whitespace
/// collapsed, and the heading's own trailing ` ^id` left out (BID-2).
pub fn heading_text(node: &DocNode) -> String {
    let text = inline_text(node)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match text.rsplit_once(' ') {
        Some((head, last)) if is_block_id_token(last) => head.to_string(),
        None if is_block_id_token(&text) => String::new(),
        _ => text,
    }
}

fn is_block_id_token(token: &str) -> bool {
    token.strip_prefix('^').is_some_and(is_block_id)
}

/// `[A-Za-z0-9-]{1,64}` (BID-1).
pub fn is_block_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The `^id` a top-level block carries, if the mapping read one.
pub fn block_id_of(node: &DocNode) -> Option<&str> {
    node.attr("blockId").and_then(|v| v.as_str())
}

/// A heading and the blocks after it up to the next heading of any level; the blocks before the
/// first heading form the section with the empty path and no heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub path: Vec<String>,
    pub heading: Option<BlockIdx>,
    pub own: Vec<BlockIdx>,
}

/// The sections of a body in document order.
pub fn sections(blocks: &[DocNode]) -> Vec<Section> {
    let mut out = vec![Section {
        path: Vec::new(),
        heading: None,
        own: Vec::new(),
    }];
    let mut stack: Vec<(u64, String)> = Vec::new();
    for (i, node) in blocks.iter().enumerate() {
        if node.kind == "heading" {
            let level = node
                .attr("level")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1);
            while stack.last().is_some_and(|(l, _)| *l >= level) {
                stack.pop();
            }
            stack.push((level, heading_text(node)));
            out.push(Section {
                path: stack.iter().map(|(_, t)| t.clone()).collect(),
                heading: Some(i),
                own: Vec::new(),
            });
        } else if let Some(last) = out.last_mut() {
            last.own.push(i);
        }
    }
    out
}

/// The heading address of a block, which `resolve` leads back to it. Serialized as an `Address` without its empty
/// fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Location<'a> {
    pub heading_path: &'a [String],
    /// `None` for a heading, which stands for its section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Only when several sections share the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
}

impl Location<'_> {
    pub fn to_address(self) -> Address {
        Address::HeadingPath {
            heading_path: self.heading_path.to_vec(),
            index: self.index,
            occurrence: self.occurrence,
        }
    }
}

/// Every top-level block with its location, in document order.
pub fn locations(sections: &[Section]) -> impl Iterator<Item = (BlockIdx, Location<'_>)> {
    let mut counts: BTreeMap<&[String], (usize, usize)> = BTreeMap::new();
    for section in sections {
        counts.entry(&section.path).or_default().0 += 1;
    }
    sections.iter().flat_map(move |section| {
        let (total, next) = counts.get_mut(section.path.as_slice()).unwrap();
        let occurrence = (*total > 1).then_some(*next);
        *next += 1;
        let location = Location {
            heading_path: &section.path,
            index: None,
            occurrence,
        };
        section
            .heading
            .into_iter()
            .map(move |heading| (heading, location))
            .chain(section.own.iter().enumerate().map(move |(index, &block)| {
                (
                    block,
                    Location {
                        index: Some(index),
                        ..location
                    },
                )
            }))
    })
}

/// Byte offset where the body starts: after the byte-order mark and the frontmatter.
pub fn body_start(page: &Page) -> usize {
    page.spans
        .iter()
        .take_while(|s| matches!(s.kind, SpanKind::Bom | SpanKind::Frontmatter))
        .map(|s| s.range.end)
        .last()
        .unwrap_or(0)
}

fn blocks_of(page: &Page) -> &[DocNode] {
    page.doc
        .as_ref()
        .map_or(&[][..], super::model::DocNode::children)
}

/// The sections that share `path`, with their ordinals, in document order.
fn matching<'a>(sections: &'a [Section], path: &[String]) -> Vec<(usize, &'a Section)> {
    sections
        .iter()
        .filter(|s| s.path == path && (path.is_empty() == s.heading.is_none()))
        .enumerate()
        .collect()
}

/// The top-level block an address names in the base `page` (`spec/AGENT-API.md` 3.4).
pub fn resolve(page: &Page, address: &Address) -> Result<BlockIdx, AddressError> {
    let blocks = blocks_of(page);
    match address {
        Address::BlockId { block_id } => {
            let hits: Vec<BlockIdx> = blocks
                .iter()
                .enumerate()
                .filter(|(_, n)| block_id_of(n) == Some(block_id.as_str()))
                .map(|(i, _)| i)
                .collect();
            match hits.as_slice() {
                [] => Err(AddressError::NotFound),
                [one] => Ok(*one),
                _ => Err(AddressError::Ambiguous(
                    hits.into_iter()
                        .map(|block_index| Candidate {
                            occurrence: None,
                            block_index,
                        })
                        .collect(),
                )),
            }
        }
        Address::HeadingPath {
            heading_path,
            index,
            occurrence,
        } => {
            let all = sections(blocks);
            let candidates: Vec<(usize, BlockIdx)> = matching(&all, heading_path)
                .into_iter()
                .filter_map(|(ordinal, s)| {
                    let target = match index {
                        None => s.heading,
                        Some(i) => s.own.get(*i).copied(),
                    };
                    target.map(|t| (ordinal, t))
                })
                .collect();
            match occurrence {
                Some(k) => candidates
                    .iter()
                    .find(|(ordinal, _)| ordinal == k)
                    .map(|(_, t)| *t)
                    .ok_or(AddressError::NotFound),
                None => match candidates.as_slice() {
                    [] => Err(AddressError::NotFound),
                    [(_, t)] => Ok(*t),
                    _ => Err(AddressError::Ambiguous(
                        candidates
                            .into_iter()
                            .map(|(ordinal, block_index)| Candidate {
                                occurrence: Some(ordinal),
                                block_index,
                            })
                            .collect(),
                    )),
                },
            }
        }
    }
}

/// Where `append` puts its blocks, as the index of the block they go before (`blocks.len()` is
/// the end of the body). No target: after the last block. A heading address without `index`:
/// after the last own block of that section, or right after the heading when it has none.
pub fn resolve_append(page: &Page, target: Option<&Address>) -> Result<usize, AddressError> {
    let blocks = blocks_of(page);
    let Some(target) = target else {
        return Ok(blocks.len());
    };
    let Address::HeadingPath {
        heading_path,
        index: None,
        occurrence,
    } = target
    else {
        return Err(AddressError::NotASection);
    };
    if heading_path.is_empty() {
        return Err(AddressError::NotASection);
    }
    let all = sections(blocks);
    let found: Vec<(usize, usize)> = matching(&all, heading_path)
        .into_iter()
        .filter_map(|(ordinal, s)| {
            let heading = s.heading?;
            Some((ordinal, s.own.last().copied().unwrap_or(heading) + 1))
        })
        .collect();
    match occurrence {
        Some(k) => found
            .iter()
            .find(|(ordinal, _)| ordinal == k)
            .map(|(_, gap)| *gap)
            .ok_or(AddressError::NotFound),
        None => match found.as_slice() {
            [] => Err(AddressError::NotFound),
            [(_, gap)] => Ok(*gap),
            _ => Err(AddressError::Ambiguous(
                found
                    .into_iter()
                    .map(|(ordinal, gap)| Candidate {
                        occurrence: Some(ordinal),
                        block_index: gap - 1,
                    })
                    .collect(),
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{LIMITS, parse_page};
    use crate::markdown::NoResolver;

    fn page(text: &str) -> Page {
        parse_page(text.as_bytes(), &NoResolver, LIMITS)
    }

    fn path(parts: &[&str], index: Option<usize>, occurrence: Option<usize>) -> Address {
        Address::HeadingPath {
            heading_path: parts.iter().map(std::string::ToString::to_string).collect(),
            index,
            occurrence,
        }
    }

    const PLAN: &str = "# Plan\n\nKickoff is on Monday. ^a1b2\n\n## Week 1\n\n- Draft the spec\n- Review the spec\n\n## Week 2\n\nShip the CLI.\n";

    #[test]
    fn heading_path_and_index_resolve() {
        let p = page(PLAN);
        // blocks: 0 Plan, 1 Kickoff, 2 Week 1, 3 list, 4 Week 2, 5 Ship
        assert_eq!(resolve(&p, &path(&["Plan"], None, None)), Ok(0));
        assert_eq!(resolve(&p, &path(&["Plan"], Some(0), None)), Ok(1));
        assert_eq!(resolve(&p, &path(&["Plan", "Week 1"], None, None)), Ok(2));
        assert_eq!(
            resolve(&p, &path(&["Plan", "Week 1"], Some(0), None)),
            Ok(3)
        );
        assert_eq!(
            resolve(&p, &path(&["Plan", "Week 2"], Some(0), None)),
            Ok(5)
        );
    }

    #[test]
    fn a_later_subsection_does_not_shift_the_index() {
        let p = page(PLAN);
        // Kickoff is the only own block of Plan: the section stops at "Week 1"
        assert_eq!(
            resolve(&p, &path(&["Plan"], Some(1), None)),
            Err(AddressError::NotFound)
        );
    }

    #[test]
    fn empty_path_names_the_blocks_before_the_first_heading() {
        let p = page("intro\n\nmore\n\n# H\n\nbody\n");
        assert_eq!(resolve(&p, &path(&[], Some(1), None)), Ok(1));
        assert_eq!(
            resolve(&p, &path(&[], None, None)),
            Err(AddressError::NotFound)
        );
        assert_eq!(
            resolve(&p, &path(&[], Some(2), None)),
            Err(AddressError::NotFound)
        );
    }

    #[test]
    fn block_id_resolves_and_missing_id_is_not_found() {
        let p = page(PLAN);
        assert_eq!(
            resolve(
                &p,
                &Address::BlockId {
                    block_id: "a1b2".into()
                }
            ),
            Ok(1)
        );
        assert_eq!(
            resolve(
                &p,
                &Address::BlockId {
                    block_id: "zzzz".into()
                }
            ),
            Err(AddressError::NotFound)
        );
    }

    #[test]
    fn a_block_id_carried_twice_is_ambiguous_and_names_both_blocks() {
        let p = page("one ^dup\n\ntwo ^dup\n");
        assert_eq!(
            resolve(
                &p,
                &Address::BlockId {
                    block_id: "dup".into()
                }
            ),
            Err(AddressError::Ambiguous(vec![
                Candidate {
                    occurrence: None,
                    block_index: 0
                },
                Candidate {
                    occurrence: None,
                    block_index: 1
                }
            ]))
        );
    }

    const TWICE: &str = "# Log\n\n## Day\n\nfirst\n\n## Day\n\nsecond\n\nthird\n";

    #[test]
    fn repeated_path_is_ambiguous_without_an_occurrence() {
        let p = page(TWICE);
        // blocks: 0 Log, 1 Day, 2 first, 3 Day, 4 second, 5 third
        let err = resolve(&p, &path(&["Log", "Day"], Some(0), None)).unwrap_err();
        assert_eq!(
            err,
            AddressError::Ambiguous(vec![
                Candidate {
                    occurrence: Some(0),
                    block_index: 2
                },
                Candidate {
                    occurrence: Some(1),
                    block_index: 4
                }
            ])
        );
        assert_eq!(resolve(&p, &path(&["Log", "Day"], Some(0), Some(1))), Ok(4));
        assert_eq!(resolve(&p, &path(&["Log", "Day"], None, Some(1))), Ok(3));
    }

    #[test]
    fn only_one_section_with_the_target_is_not_ambiguous() {
        let p = page(TWICE);
        // only the second "Day" has an own block at index 1
        assert_eq!(resolve(&p, &path(&["Log", "Day"], Some(1), None)), Ok(5));
        // the ordinal still counts every section with the path
        assert_eq!(
            resolve(&p, &path(&["Log", "Day"], Some(1), Some(0))),
            Err(AddressError::NotFound)
        );
        assert_eq!(resolve(&p, &path(&["Log", "Day"], Some(1), Some(1))), Ok(5));
    }

    #[test]
    fn heading_text_ignores_marks_whitespace_and_its_own_id() {
        let p = page("## **Bold**   and  `code` ^goals\n\nx\n");
        assert_eq!(resolve(&p, &path(&["Bold and code"], Some(0), None)), Ok(1));
    }

    #[test]
    fn append_gap_follows_the_section() {
        let p = page(PLAN);
        assert_eq!(resolve_append(&p, None), Ok(6));
        assert_eq!(
            resolve_append(&p, Some(&path(&["Plan", "Week 1"], None, None))),
            Ok(4)
        );
        // Plan's own blocks end at Kickoff (index 1): the gap is right after it
        assert_eq!(
            resolve_append(&p, Some(&path(&["Plan"], None, None))),
            Ok(2)
        );
        let q = page("# A\n\n# B\n\nb\n");
        assert_eq!(resolve_append(&q, Some(&path(&["A"], None, None))), Ok(1));
        assert_eq!(
            resolve_append(&p, Some(&path(&["Nope"], None, None))),
            Err(AddressError::NotFound)
        );
        assert_eq!(
            resolve_append(&p, Some(&path(&["Plan"], Some(0), None))),
            Err(AddressError::NotASection)
        );
        assert_eq!(
            resolve_append(
                &p,
                Some(&Address::BlockId {
                    block_id: "a1b2".into()
                })
            ),
            Err(AddressError::NotASection)
        );
    }

    #[test]
    fn append_to_a_repeated_heading_is_ambiguous() {
        let p = page(TWICE);
        assert!(matches!(
            resolve_append(&p, Some(&path(&["Log", "Day"], None, None))),
            Err(AddressError::Ambiguous(c)) if c.len() == 2
        ));
        assert_eq!(
            resolve_append(&p, Some(&path(&["Log", "Day"], None, Some(1)))),
            Ok(6)
        );
    }
}
