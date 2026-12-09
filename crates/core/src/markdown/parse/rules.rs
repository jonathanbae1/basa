//! Token rules that extend the baseline parser without changing its public link/image types.

use crate::markdown::js_space;
use markdown_it::parser::{
    block::{BlockRule, BlockState},
    inline::{InlineRule, InlineState},
};
use markdown_it::plugins::{cmark, extra, html};
use markdown_it::{MarkdownIt, Node, NodeValue, Renderer};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WikiLink {
    pub target: String,
    pub anchor: Option<String>,
    pub alias: Option<String>,
    pub embed: bool,
}

#[derive(Debug)]
pub struct WikiLinkNode {
    pub link: WikiLink,
    pub markup: String,
}

impl NodeValue for WikiLinkNode {
    fn render(&self, _: &Node, out: &mut dyn Renderer) {
        out.text(&self.markup);
    }
}

pub fn parse_wiki_link(inner: &str, embed: bool) -> WikiLink {
    let trim = |s: &str| s.trim_matches(js_space).to_owned();
    let (target, alias) = inner
        .split_once('|')
        .map_or((inner, None), |(before, after)| {
            (
                before.strip_suffix('\\').unwrap_or(before),
                Some(trim(after)),
            )
        });
    let (target, anchor) = target
        .split_once('#')
        .map_or((target, None), |(a, b)| (a, Some(trim(b))));
    WikiLink {
        target: trim(target),
        anchor,
        alias,
        embed,
    }
}

struct Wiki<const M: char>;
impl<const M: char> InlineRule for Wiki<M> {
    const MARKER: char = M;
    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        let embed = M == '!';
        let s = &state.src[state.pos..state.pos_max];
        let rest = s.strip_prefix(if embed { "![[" } else { "[[" })?;
        let end = rest.find(['[', ']', '\n', '\r'])?;
        let inner = &rest[..end];
        if !rest[end..].starts_with("]]") || inner.encode_utf16().count() > 400 {
            return None;
        }
        let len = end + if embed { 5 } else { 4 };
        Some((
            Node::new(WikiLinkNode {
                link: parse_wiki_link(inner, embed),
                markup: s[..len].to_owned(),
            }),
            len,
        ))
    }
}

#[derive(Debug)]
pub(super) struct InlineMath(pub String);
impl NodeValue for InlineMath {}
struct Math;
impl InlineRule for Math {
    const MARKER: char = '$';
    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        let s = &state.src[state.pos..state.pos_max];
        let marker = if s.starts_with("$$") { "$$" } else { "$" };
        let body = s.strip_prefix(marker)?;
        if body.starts_with(js_space) || marker == "$$" && body.starts_with('$') {
            return None;
        }
        let (end, _) = body
            .match_indices(marker)
            .find(|(i, _)| *i == 0 || body.as_bytes()[i - 1] != b'\\')?;
        if end == 0
            || body[..end].ends_with(js_space)
            || body
                .as_bytes()
                .get(end + marker.len())
                .is_some_and(u8::is_ascii_digit)
        {
            return None;
        }
        Some((
            Node::new(InlineMath(body[..end].to_owned())),
            end + 2 * marker.len(),
        ))
    }
}

#[derive(Debug)]
pub(super) struct Highlight;
impl NodeValue for Highlight {}
struct HighlightRule;
impl InlineRule for HighlightRule {
    const MARKER: char = '=';
    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        let s = &state.src[state.pos..state.pos_max];
        let body = s.strip_prefix("==")?;
        if body.starts_with(['=', ' ', '\t', '\n']) || body.starts_with(js_space) {
            return None;
        }
        let mut end = body.find("==")?;
        if end == 0 || body[..end].ends_with(js_space) {
            return None;
        }
        // Use the first pair in a closing run; the remainder is ordinary text.
        end += 2;
        let start = state.pos;
        let previous_max = state.pos_max;
        let previous_node = std::mem::replace(&mut state.node, Node::new(Highlight));
        state.pos = start + 2;
        state.pos_max = start + end;
        state.level += 1;
        state.md.inline.tokenize(state);
        state.level -= 1;
        state.pos = start;
        state.pos_max = previous_max;
        Some((std::mem::replace(&mut state.node, previous_node), end + 2))
    }
}

#[derive(Debug)]
pub(super) struct Footnote(pub String);
impl NodeValue for Footnote {}
fn footnote_label(s: &str) -> Option<(&str, &str)> {
    let after = s.strip_prefix("[^")?;
    let close = after.find(']')?;
    let label = &after[..close];
    (!label.is_empty() && !label.contains('[') && !label.chars().any(js_space))
        .then_some((label, &after[close + 1..]))
}

struct FootnoteInline;
impl InlineRule for FootnoteInline {
    const MARKER: char = '[';
    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        let (label, _) = footnote_label(&state.src[state.pos..state.pos_max])?;
        Some((Node::new(Footnote(label.to_owned())), label.len() + 3))
    }
}

#[derive(Debug)]
pub(super) struct FootDefinition {
    pub label: String,
    pub source: String,
}
impl NodeValue for FootDefinition {}

struct FootnoteBlock;
impl BlockRule for FootnoteBlock {
    fn check(_: &mut BlockState) -> Option<()> {
        None
    }
    fn run(state: &mut BlockState) -> Option<(Node, usize)> {
        let start = state.line;
        let (label, _) =
            footnote_label(state.get_line(start)).filter(|(_, rest)| rest.starts_with(':'))?;
        let label = label.to_owned();
        let mut end = start + 1;
        while end < state.line_max {
            if state.is_empty(end) {
                let next = state.skip_empty_lines(end);
                if next == state.line_max || state.line_indent(next) < 4 {
                    break;
                }
                end = next + 1;
                continue;
            }
            let line = state.get_line(end);
            if state.line_indent(end) < 4
                && (footnote_label(line).is_some_and(|(_, rest)| rest.starts_with(':'))
                    || interrupt_footnote(line)
                    || (line.contains('|') && table_separator(state.get_line(end + 1))))
            {
                break;
            }
            if state.line_indent(end) < 0 {
                break;
            }
            end += 1;
        }
        let (source, _) = state.get_lines(start, end, state.blk_indent, false);
        Some((
            Node::new(FootDefinition {
                label,
                source: source.trim_matches(js_space).to_owned(),
            }),
            end - start,
        ))
    }
}

fn table_separator(line: &str) -> bool {
    !line.is_empty()
        && line.contains('-')
        && line
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'|' | b':' | b'-'))
}

fn interrupt_footnote(line: &str) -> bool {
    if line.starts_with(['>']) || line.starts_with("```") || line.starts_with("~~~") {
        return true;
    }
    let hash = line.bytes().take_while(|c| *c == b'#').count();
    if (1..=6).contains(&hash) && (line[hash..].is_empty() || line[hash..].starts_with([' ', '\t']))
    {
        return true;
    }
    if line
        .strip_prefix(['-', '+', '*'])
        .is_some_and(|s| s.is_empty() || s.starts_with([' ', '\t']))
    {
        return true;
    }
    if ['*', '-', '_'].into_iter().any(|c| {
        line.chars().filter(|ch| *ch == c).count() >= 3
            && line.chars().all(|ch| ch == c || matches!(ch, ' ' | '\t'))
    }) {
        return true;
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0
        && line[digits..]
            .strip_prefix(['.', ')'])
            .is_some_and(|s| s.is_empty() || s.starts_with([' ', '\t']))
}

#[derive(Debug)]
pub(super) struct BlockMath(pub String);
impl NodeValue for BlockMath {}
struct DisplayMath;
impl BlockRule for DisplayMath {
    fn run(state: &mut BlockState) -> Option<(Node, usize)> {
        let start = state.line;
        if !(0..4).contains(&state.line_indent(start)) {
            return None;
        }
        let first = state
            .get_line(start)
            .strip_prefix("$$")?
            .trim_matches(js_space);
        if let Some(body) = first.strip_suffix("$$") {
            return Some((
                Node::new(BlockMath(body.trim_matches(js_space).to_owned())),
                1,
            ));
        }
        // A pair already closed on its opening line with trailing prose is inline math.
        if first.contains("$$") {
            return None;
        }
        for line in start + 1..state.line_max {
            if !state.is_empty(line) && state.line_indent(line) < 0 {
                break;
            }
            if state
                .get_line(line)
                .trim_end_matches(js_space)
                .ends_with("$$")
            {
                let (lines, _) = state.get_lines(start, line + 1, state.blk_indent, false);
                let body = lines
                    .trim_start_matches(js_space)
                    .strip_prefix("$$")?
                    .trim_end_matches(js_space)
                    .strip_suffix("$$")?;
                let (a, middle) = body.split_once('\n')?;
                let mut latex = a.trim_matches(js_space).to_owned();
                let closing = middle.rfind('\n').map_or(0, |i| i + 1);
                latex.push('\n');
                latex.push_str(&middle[..closing]);
                latex.push_str(middle[closing..].trim_matches(js_space));
                let body = latex.trim_matches(js_space).to_owned();
                return Some((Node::new(BlockMath(body)), line + 1 - start));
            }
        }
        None
    }
}

#[derive(Debug)]
pub(super) struct Delimiter {
    pub marker: char,
    pub left: usize,
    length: usize,
    start: usize,
    open: bool,
    close: bool,
}
impl NodeValue for Delimiter {
    fn render(&self, _: &Node, out: &mut dyn Renderer) {
        out.text(&self.marker.to_string().repeat(self.left));
    }
}

#[derive(Debug, Default)]
struct SearchFloor<const M: char>([usize; 6]);
impl<const M: char> markdown_it::parser::extset::NodeExt for SearchFloor<M> {}

// Pair delimiters in the inline buffer's coordinates. Original byte positions can include
// CRLF and container prefixes; subtracting that distance from the inline cursor underflows.
struct Emphasis<const M: char>;
impl<const M: char> InlineRule for Emphasis<M> {
    const MARKER: char = M;
    fn check(_: &mut InlineState) -> Option<usize> {
        None
    }
    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        if !state.src[state.pos..state.pos_max].starts_with(M) {
            return None;
        }
        let scan = state.scan_delims(state.pos, M != '_');
        let end = state.pos + scan.length;
        let mut start = state.pos;
        let mut remaining = scan.length;
        let key = 3 * usize::from(scan.can_open) + scan.length % 3;
        let minimum = if M == '~' { 2 } else { 1 };
        if scan.can_close && remaining >= minimum {
            let mut cursor = state.node.children.len();
            let floor = state.node.ext.get_or_insert_default::<SearchFloor<M>>().0[key];
            let mut paired = false;
            while cursor > floor && remaining >= minimum {
                cursor -= 1;
                let Some(open) = state.node.children[cursor].cast::<Delimiter>() else {
                    continue;
                };
                if open.marker != M || !open.open || open.left < minimum {
                    continue;
                }
                if (open.close || scan.can_open)
                    && (open.length + scan.length).is_multiple_of(3)
                    && !(open.length.is_multiple_of(3) && scan.length.is_multiple_of(3))
                {
                    continue;
                }
                let count = open.left.min(remaining).min(2);
                let local_start = open.start + open.left - count;
                let opener_left = open.left - count;
                let content = state.node.children.split_off(cursor + 1);
                if opener_left == 0 {
                    state.node.children.pop();
                } else {
                    let marker = &mut state.node.children[cursor];
                    marker.cast_mut::<Delimiter>().unwrap().left = opener_left;
                }
                let mut wrap = if M == '~' {
                    Node::new(extra::strikethrough::Strikethrough { marker: M })
                } else if count == 2 {
                    Node::new(cmark::inline::emphasis::Strong { marker: M })
                } else {
                    Node::new(cmark::inline::emphasis::Em { marker: M })
                };
                wrap.children = content;
                start += count;
                remaining -= count;
                paired = true;
                if remaining == 0 {
                    state.pos = local_start;
                    return Some((wrap, end - local_start));
                }
                wrap.srcmap = state.get_map(local_start, start);
                state.node.children.push(wrap);
                if opener_left >= minimum {
                    cursor += 1;
                }
            }
            if paired {
                // Pairing may remove earlier children; stale floors must not hide new openers.
                state.node.ext.get_or_insert_default::<SearchFloor<'*'>>().0 = [0; 6];
                state.node.ext.get_or_insert_default::<SearchFloor<'_'>>().0 = [0; 6];
                state.node.ext.get_or_insert_default::<SearchFloor<'~'>>().0 = [0; 6];
            } else {
                state.node.ext.get_or_insert_default::<SearchFloor<M>>().0[key] =
                    state.node.children.len();
            }
        }
        state.pos = start;
        Some((
            Node::new(Delimiter {
                marker: M,
                left: remaining,
                length: scan.length,
                start,
                open: scan.can_open,
                close: scan.can_close,
            }),
            remaining,
        ))
    }
}

// The renderer removes tight-list paragraph wrappers before inline tokenization.
// Restore those boundaries for the editor's list items and checkbox mapping.
struct ListParagraphs;
impl markdown_it::parser::core::CoreRule for ListParagraphs {
    fn run(root: &mut Node, _: &MarkdownIt) {
        use markdown_it::{
            parser::inline::InlineRoot,
            plugins::cmark::block::{list::ListItem, paragraph::Paragraph},
        };
        root.walk_mut(|node, _| {
            if node.is::<ListItem>() {
                for child in &mut node.children {
                    if let Some(inline) = child.cast::<InlineRoot>() {
                        let mut paragraph = Node::new(Paragraph);
                        if let (Some(&(_, start)), Some(&(local, end))) =
                            (inline.mapping.first(), inline.mapping.last())
                        {
                            paragraph.srcmap =
                                Some(markdown_it::common::sourcemap::SourcePos::new(
                                    start,
                                    end + inline.content.len() - local,
                                ));
                        }
                        let inline = std::mem::replace(child, paragraph);
                        child.children.push(inline);
                    }
                }
            }
        });
    }
}

struct AttributedMediaHtml;
impl BlockRule for AttributedMediaHtml {
    fn check(state: &mut BlockState) -> Option<()> {
        let line = state.get_line(state.line);
        let tag = super::layout::Tag::parse(line)?;
        ((0..4).contains(&state.line_indent(state.line))
            && !tag.close
            && (tag.is("video") || tag.is("audio"))
            && line
                .as_bytes()
                .get(tag.name.len() + 1)
                .is_some_and(u8::is_ascii_whitespace))
        .then_some(())
    }

    fn run(state: &mut BlockState) -> Option<(Node, usize)> {
        Self::check(state)?;
        let start = state.line;
        let mut end = start + 1;
        while end < state.line_max && !state.is_empty(end) && state.line_indent(end) >= 0 {
            end += 1;
        }
        let (content, _) = state.get_lines(start, end, state.blk_indent, true);
        Some((
            Node::new(html::html_block::HtmlBlock { content }),
            end - start,
        ))
    }
}

pub fn build_parser() -> MarkdownIt {
    use markdown_it::{
        generics::inline::{
            emph_pair::{EmphPairScanner, FragmentsJoin},
            full_link::{LinkPrefixScanner, LinkScanner},
        },
        plugins::cmark::block::{code::CodeScanner, reference::ReferenceScanner},
    };
    let mut parser = MarkdownIt::new();
    cmark::add(&mut parser);
    html::add(&mut parser);
    extra::tables::add(&mut parser);
    use markdown_it::parser::{block::builtin::BlockParserRule, inline::builtin::InlineParserRule};
    parser
        .add_rule::<ListParagraphs>()
        .after::<BlockParserRule>()
        .before::<InlineParserRule>()
        .before_all();
    parser
        .block
        .add_rule::<AttributedMediaHtml>()
        .before::<html::html_block::HtmlBlockScanner>();
    parser.inline.remove_rule::<EmphPairScanner<'*', true>>();
    parser.inline.remove_rule::<EmphPairScanner<'_', false>>();
    parser.remove_rule::<FragmentsJoin>();
    parser.inline.add_rule::<Emphasis<'*'>>();
    parser.inline.add_rule::<Emphasis<'_'>>();
    parser.inline.add_rule::<Emphasis<'~'>>();
    parser
        .inline
        .add_rule::<Wiki<'['>>()
        .before::<LinkScanner<false>>();
    parser
        .inline
        .add_rule::<Wiki<'!'>>()
        .before::<LinkPrefixScanner<'!', true>>();
    parser
        .inline
        .add_rule::<FootnoteInline>()
        .before::<LinkScanner<false>>();
    parser.inline.add_rule::<Math>();
    parser.inline.add_rule::<HighlightRule>();
    parser
        .block
        .add_rule::<FootnoteBlock>()
        .before::<ReferenceScanner>();
    parser
        .block
        .add_rule::<DisplayMath>()
        .after::<CodeScanner>()
        .before::<ReferenceScanner>();
    parser
}
