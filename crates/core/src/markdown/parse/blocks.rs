use super::{
    Mapper, Unit, at, attrs, line_end, next_line, offset, parser, piece_start, source_start,
};
use super::{
    inline::{extract_id, lift},
    layout::{Event, Tag, events},
    rules::{BlockMath, FootDefinition},
    support::{callout_tone, empty_paragraph, hard_break, item, list_runs, nonempty_body},
};
use crate::{
    doc::inline_text,
    envelope::GroupConstruct,
    markdown::{js_space, valid_id},
    model::DocNode,
};
use markdown_it::{
    Node,
    plugins::{
        cmark::block::{
            blockquote::Blockquote,
            code::CodeBlock,
            fence::CodeFence,
            heading::ATXHeading,
            hr::ThematicBreak,
            lheading::SetextHeader,
            list::{BulletList, OrderedList},
            paragraph::Paragraph,
            reference::Definition,
        },
        extra::tables::{ColumnAlignment, Table},
        html::html_inline::HtmlInline,
    },
};
use serde_json::{Value, json};
use std::iter::Peekable;

impl Mapper<'_> {
    pub(super) fn blocks(&self, tokens: &[Node], root: bool) -> Vec<Unit> {
        self.events(&events(tokens, self.source), root)
    }

    pub(super) fn events(&self, tokens: &[Event<'_>], root: bool) -> Vec<Unit> {
        const HEADER: &str = "<!-- header-column -->";
        let mut output: Vec<Unit> = Vec::new();
        let mut i = 0;
        let mut header = false;
        let mut marker_start = None;
        while i < tokens.len() {
            let event = &tokens[i];
            let raw_start = event.start();
            let start = source_start(self.source, raw_start);
            let mut width = None;
            let mut table_token = None;
            if let Some(html) = event.html() {
                let raw = html.trim_matches(js_space);
                if raw == HEADER {
                    header = true;
                    marker_start.get_or_insert(start);
                    i += 1;
                    continue;
                }
                if let Some(widths) = widths(raw) {
                    let mut next = i + 1;
                    let next_header = tokens
                        .get(next)
                        .and_then(Event::html)
                        .is_some_and(|s| s.trim_matches(js_space) == HEADER);
                    next += usize::from(next_header);
                    if let Some(t) = tokens.get(next).and_then(Event::token).filter(|t| {
                        t.cast::<Table>()
                            .is_some_and(|n| n.alignments.len() == widths.len())
                    }) {
                        width = Some(widths);
                        table_token = Some(t);
                        header |= next_header;
                        marker_start.get_or_insert(start);
                        i = next;
                    }
                }
            }
            if let Some(token) = table_token.or_else(|| event.token().filter(|t| t.is::<Table>())) {
                let mut table = self.table(token, header);
                if let Some(widths) = width {
                    at(&mut table, "widths", json!(widths));
                }
                output.push(single(marker_start.take().unwrap_or(start), table));
                header = false;
                i += 1;
                continue;
            }
            let consumed = if let Some((node, count)) = self.layout(&tokens[i..]) {
                output.push(single(start, node));
                header = false;
                count
            } else if let Some(html) = event.html() {
                let raw = html.strip_suffix('\n').unwrap_or(html);
                let media = !root
                    && !raw.contains('\n')
                    && Tag::parse(raw)
                        .is_some_and(|tag| !tag.close && (tag.is("audio") || tag.is("video")));
                if media {
                    let inline = self
                        .inline_fragment(raw, false)
                        .into_iter()
                        .map(|piece| piece.node)
                        .collect();
                    output.push(single(
                        start,
                        DocNode::new("paragraph").with_content(inline),
                    ));
                } else if let Some(node) = html_block(html) {
                    output.push(single(start, node));
                }
                // Unrelated comments preserve a pending column marker but do not belong to its table span.
                marker_start = None;
                1
            } else if let Some(token) = event
                .token()
                .filter(|t| !t.is::<Definition>() && !t.is::<FootDefinition>())
            {
                let attached = if root
                    && token.is::<Paragraph>()
                    && let Some(id) = self.marker(raw_start, offset(token).1)
                    && let Some(owner) = output.last().map(|unit| unit.owner)
                {
                    let previous = output
                        .iter_mut()
                        .rev()
                        .take_while(|unit| unit.owner == owner)
                        .last()
                        .unwrap();
                    if previous.nodes[0].attr("blockId").is_none() {
                        at(&mut previous.nodes[0], "blockId", json!(id));
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !attached {
                    self.block(token, start, root, &mut output);
                }
                header = false;
                marker_start = None;
                1
            } else {
                1
            };
            i += consumed;
        }
        output
    }

    fn marker(&self, start: usize, end: usize) -> Option<&str> {
        if start == 0 || source_start(self.source, start) != start {
            return None;
        }
        let before = self.source[..start]
            .strip_suffix("\r\n")
            .or_else(|| self.source[..start].strip_suffix(['\r', '\n']))?;
        let blank_start = before.rfind(['\r', '\n']).map_or(0, |i| i + 1);
        if !before[blank_start..]
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t'))
        {
            return None;
        }
        self.source
            .get(start..end)?
            .trim_end_matches([' ', '\t'])
            .strip_prefix('^')
            .filter(|id| valid_id(id))
    }

    fn block(&self, token: &Node, start: usize, root: bool, out: &mut Vec<Unit>) {
        if token.is::<Paragraph>() {
            let (_, end) = offset(token);
            if let Some(source) = self.source.get(start..end)
                && let Some(rest) = source
                    .strip_prefix('\u{feff}')
                    .filter(|s| s.starts_with('<'))
                && parser().parse(rest).children.first().is_some_and(
                    markdown_it::Node::is::<markdown_it::plugins::html::html_block::HtmlBlock>,
                )
            {
                out.push(single(
                    start,
                    attrs("rawBlock", json!({"text":super::lf(source)})),
                ));
                return;
            }
            if token.children.len() == 1
                && token.children[0]
                    .cast::<HtmlInline>()
                    .is_some_and(|h| hard_break(&h.content))
            {
                out.push(single(start, empty_paragraph()));
                return;
            }
            let mut spans = self.inlines(&token.children, false);
            let id = extract_id(&mut spans);
            let (parts, grouped) = lift(spans, id, start);
            if grouped && root {
                out.push(Unit {
                    start,
                    owner: start,
                    nodes: parts.into_iter().map(|(_, n)| n).collect(),
                    group: Some(GroupConstruct::MediaParagraph),
                });
            } else {
                for (i, (pos, node)) in parts.into_iter().enumerate() {
                    let mut piece = single(
                        if i == 0 || !root {
                            start
                        } else {
                            piece_start(self.source, pos)
                        },
                        node,
                    );
                    piece.owner = start;
                    out.push(piece);
                }
            }
        } else if let Some(level) = token
            .cast::<ATXHeading>()
            .map(|h| h.level)
            .or_else(|| token.cast::<SetextHeader>().map(|h| h.level))
        {
            let mut inline = self.inlines(&token.children, false);
            let id = extract_id(&mut inline);
            let mut heading = attrs("heading", json!({"level":level}))
                .with_content(inline.into_iter().map(|p| p.node).collect());
            if let Some(id) = id {
                at(&mut heading, "blockId", json!(id));
            }
            out.push(single(start, heading));
        } else if token.is::<ThematicBreak>() {
            out.push(single(start, DocNode::new("horizontalRule")));
        } else if let Some(fence) = token.cast::<CodeFence>() {
            out.push(single(start, code(&fence.content, &fence.info)));
        } else if let Some(codeblock) = token.cast::<CodeBlock>() {
            out.push(single(start, code(&codeblock.content, "")));
        } else if let Some(math) = token.cast::<BlockMath>() {
            out.push(single(start, attrs("blockMath", json!({"latex":math.0}))));
        } else if token.is::<Blockquote>() {
            out.push(single(start, self.quote(token)));
        } else if token.is::<BulletList>() || token.is::<OrderedList>() {
            let items = token
                .children
                .iter()
                .map(|child| item(self.children(&child.children)));
            let ordered = token.cast::<OrderedList>().map(|l| u64::from(l.start));
            let checklist = token
                .cast::<BulletList>()
                .is_some_and(|list| list.marker == '+');
            let nodes = list_runs(items, ordered, false, checklist);
            let group = (root && nodes.len() > 1).then_some(GroupConstruct::List);
            out.push(Unit {
                start,
                owner: start,
                nodes,
                group,
            });
        }
    }

    pub(super) fn children(&self, tokens: &[Node]) -> Vec<DocNode> {
        self.blocks(tokens, false)
            .into_iter()
            .flat_map(|u| u.nodes)
            .collect()
    }

    pub(super) fn fragment(&self, source: &str) -> Vec<DocNode> {
        if source.trim_matches(js_space).is_empty() {
            return Vec::new();
        }
        let node = parser().parse(source);
        Mapper {
            source,
            resolver: self.resolver,
        }
        .children(&node.children)
    }

    fn quote(&self, token: &Node) -> DocNode {
        if let Some(first) = token.children.first().filter(|n| n.is::<Paragraph>()) {
            let (start, end) = offset(first);
            let title_end = line_end(self.source, start);
            let header = &self.source[start..title_end];
            if let Some((kind, meta, fold, title)) = callout_header(header) {
                let kind = kind.to_ascii_lowercase();
                let mut callout = attrs("callout", json!({"tone":callout_tone(&kind),"kind":kind}));
                let mut icon = None;
                let mut fields = Vec::new();
                for field in meta.into_iter().flat_map(|m| m.split('|')) {
                    if icon.is_none()
                        && let Some(value) = field.strip_prefix("icon:")
                    {
                        icon = Some(value.trim_matches(js_space));
                    } else {
                        fields.push(field);
                    }
                }
                let title_source = if title_end < end {
                    title
                        .strip_suffix('\\')
                        .filter(|s| !s.ends_with('\\'))
                        .unwrap_or(title)
                } else {
                    title
                };
                let title = self
                    .inline_fragment(title_source, false)
                    .into_iter()
                    .map(|piece| piece.node)
                    .map(|n| {
                        if n.kind == "htmlInline" {
                            n.attr("html")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned()
                        } else if n.kind == "footnoteRef" {
                            format!(
                                "[^{}]",
                                n.attr("label").and_then(Value::as_str).unwrap_or("")
                            )
                        } else {
                            inline_text(&n)
                        }
                    })
                    .collect::<String>();
                if !title.is_empty() {
                    at(&mut callout, "title", json!(title));
                }
                if let Some(fold) = fold {
                    at(&mut callout, "fold", json!(fold));
                }
                let content_start = next_line(self.source, title_end);
                if let Some(icon) = icon.filter(|s| !s.is_empty()) {
                    at(&mut callout, "icon", json!(icon));
                }
                let meta = fields.join("|");
                if !meta.is_empty() {
                    at(&mut callout, "meta", json!(meta));
                }
                let mut body = Vec::new();
                if content_start < end
                    && let Some(next) = first
                        .children
                        .iter()
                        .position(|child| offset(child).0 >= content_start)
                {
                    let mut inline = self.inlines(&first.children[next..], false);
                    let id = extract_id(&mut inline);
                    body.extend(
                        lift(inline, id, content_start)
                            .0
                            .into_iter()
                            .map(|(_, n)| n),
                    );
                }
                body.extend(self.children(&token.children[1..]));
                return callout.with_content(nonempty_body(body));
            }
        }
        DocNode::new("blockquote").with_content(nonempty_body(self.children(&token.children)))
    }

    fn table(&self, token: &Node, header_column: bool) -> DocNode {
        let data = token.cast::<Table>().unwrap();
        let mut rows = Vec::new();
        for row in token
            .children
            .iter()
            .flat_map(|section| section.children.iter())
        {
            let header = rows.is_empty();
            let cells = row
                .children
                .iter()
                .enumerate()
                .map(|(index, cell)| {
                    let kind = if header || header_column && index == 0 {
                        "tableHeader"
                    } else {
                        "tableCell"
                    };
                    DocNode::new(kind).with_content(self.cell(&cell.children))
                })
                .collect();
            rows.push(DocNode::new("tableRow").with_content(cells));
        }
        let mut table = DocNode::new("table").with_content(rows);
        if data
            .alignments
            .iter()
            .any(|a| !matches!(a, ColumnAlignment::None))
        {
            at(
                &mut table,
                "align",
                Value::Array(
                    data.alignments
                        .iter()
                        .map(|a| match a {
                            ColumnAlignment::None => Value::Null,
                            ColumnAlignment::Left => json!("left"),
                            ColumnAlignment::Center => json!("center"),
                            ColumnAlignment::Right => json!("right"),
                        })
                        .collect(),
                ),
            );
        }
        table
    }

    fn cell(&self, tokens: &[Node]) -> Vec<DocNode> {
        if tokens.is_empty() {
            return vec![empty_paragraph()];
        }
        self.cell_sequence(&mut tokens.iter().peekable(), false)
    }

    fn flush_cell(&self, rest: &mut Vec<&Node>, out: &mut Vec<DocNode>) {
        if rest.is_empty() {
            return;
        }
        let inline = self.inline_refs(rest.drain(..));
        out.extend(lift(inline, None, 0).0.into_iter().map(|(_, n)| n));
    }

    fn cell_sequence<'a>(
        &self,
        input: &mut Peekable<impl Iterator<Item = &'a Node>>,
        inside_item: bool,
    ) -> Vec<DocNode> {
        let mut result = Vec::new();
        let mut inline = Vec::new();
        while let Some(token) = input.peek() {
            if let Some(tag) = html_tag(token) {
                if inside_item && tag.close && (tag.is("li") || tag.is("ul") || tag.is("ol")) {
                    break;
                }
                if !tag.close && (tag.is("ul") || tag.is("ol")) {
                    input.next();
                    self.flush_cell(&mut inline, &mut result);
                    result.extend(self.cell_list(tag, input));
                    continue;
                }
                if inside_item && !tag.close && tag.is("li") {
                    input.next();
                    self.flush_cell(&mut inline, &mut result);
                    result.push(item(self.cell_sequence(input, true)));
                    if input
                        .peek()
                        .and_then(|next| html_tag(next))
                        .is_some_and(|tag| tag.close && tag.is("li"))
                    {
                        input.next();
                    }
                    continue;
                }
            }
            inline.push(input.next().unwrap());
        }
        self.flush_cell(&mut inline, &mut result);
        result
    }

    fn cell_list<'a>(
        &self,
        open: Tag<'_>,
        input: &mut Peekable<impl Iterator<Item = &'a Node>>,
    ) -> Vec<DocNode> {
        let mut items = Vec::new();
        let mut inline = Vec::new();
        let task_html = open.value("data-type") == Some("taskList");
        let checklist = task_html && open.value("data-checklist") == Some("true");
        let ordered = open.is("ol").then(|| {
            open.value("start")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1)
        });
        while let Some(token) = input.next() {
            let tag = html_tag(token);
            if tag
                .as_ref()
                .is_some_and(|tag| tag.close && tag.is(open.name))
            {
                break;
            }
            if let Some(tag) = tag.filter(|tag| !tag.close && tag.is("li")) {
                self.flush_cell(&mut inline, &mut items);
                let mut li = item(self.cell_sequence(input, true));
                if task_html {
                    li.kind = "taskItem".into();
                    at(
                        &mut li,
                        "checked",
                        json!(tag.value("data-checked") == Some("true")),
                    );
                }
                items.push(li);
                if input
                    .peek()
                    .and_then(|n| html_tag(n))
                    .is_some_and(|tag| tag.close && tag.is("li"))
                {
                    input.next();
                }
            } else {
                inline.push(token);
            }
        }
        self.flush_cell(&mut inline, &mut items);
        if items.is_empty() {
            Vec::new()
        } else {
            list_runs(items, ordered, task_html, checklist)
        }
    }
}

fn html_tag(token: &Node) -> Option<Tag<'_>> {
    Tag::parse(&token.cast::<HtmlInline>()?.content)
}

pub(super) fn single(start: usize, node: DocNode) -> Unit {
    Unit {
        start,
        owner: start,
        nodes: vec![node],
        group: None,
    }
}

fn code(body: &str, info: &str) -> DocNode {
    let body = body.strip_suffix('\n').unwrap_or(body);
    match info.trim_matches(js_space) {
        "html embed" => attrs("htmlEmbed", json!({"html":body})),
        "button" => attrs(
            "button",
            json!({"json":body,"valid":crate::button::parse_button(body).is_ok()}),
        ),
        info => attrs(
            "codeBlock",
            json!({"language":info.split_whitespace().next()}),
        )
        .with_content(if body.is_empty() {
            Vec::new()
        } else {
            vec![DocNode::text(body)]
        }),
    }
}

fn html_block(html: &str) -> Option<DocNode> {
    let text = html.strip_suffix('\n').unwrap_or(html);
    let trim = text.trim_matches(js_space);
    if trim.eq_ignore_ascii_case("</details>") || trim.eq_ignore_ascii_case("</aside>") {
        return None;
    }
    if hard_break(trim) {
        return Some(empty_paragraph());
    }
    if trim
        .strip_prefix("<!--")
        .and_then(|s| s.strip_suffix("-->"))
        .is_some_and(|s| s.trim_matches(js_space).eq_ignore_ascii_case("toc"))
    {
        return Some(DocNode::new("tableOfContents"));
    }
    Some(attrs("rawBlock", json!({"text":text})))
}

fn widths(s: &str) -> Option<Vec<u64>> {
    s.strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim_matches(js_space)
        .strip_prefix("table-widths:")?
        .split(',')
        .map(|n| {
            let n = n.trim_matches(js_space);
            if !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            n.parse::<u64>()
                .ok()
                .filter(|n| (1..=9_007_199_254_740_991).contains(n))
        })
        .collect()
}

fn callout_header(s: &str) -> Option<(&str, Option<&str>, Option<char>, &str)> {
    let (inside, tail) = s.strip_prefix("[!")?.split_once(']')?;
    let (kind, meta) = inside
        .split_once('|')
        .map_or((inside, None), |(k, m)| (k, Some(m)));
    if !kind.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || !kind
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let fold = tail.chars().next().filter(|c| matches!(c, '+' | '-'));
    Some((
        kind,
        meta,
        fold,
        tail[usize::from(fold.is_some())..].trim_matches(js_space),
    ))
}
