use super::rules::{Delimiter, Footnote, Highlight, InlineMath, WikiLinkNode};
use super::{Mapper, at, attrs, offset, support::hard_break};
use crate::{
    markdown::{FileRef, PALETTE, js_space, valid_id},
    model::{DocMark, DocNode},
};
use markdown_it::{
    Node,
    parser::inline::{Text, TextSpecial},
    plugins::{
        cmark::inline::{
            autolink::Autolink,
            backticks::CodeInline,
            emphasis::{Em, Strong},
            image::Image,
            link::Link,
            newline::{Hardbreak, Softbreak},
        },
        extra::strikethrough::Strikethrough,
        html::html_inline::HtmlInline,
    },
};
use serde_json::{Map, Value, json};

pub(super) struct Piece {
    pub node: DocNode,
    pub start: usize,
    wrapped: bool,
    soft: Option<usize>,
    owner: Option<usize>,
    empty_file_image: bool,
}

impl Piece {
    fn atom(node: DocNode, start: usize, wrapped: bool) -> Self {
        Self {
            node,
            start,
            wrapped,
            soft: None,
            owner: None,
            empty_file_image: false,
        }
    }
}

fn with_marks(mut node: DocNode, marks: &[DocMark]) -> DocNode {
    if !marks.is_empty() {
        node.marks = Some(marks.to_vec());
    }
    node
}

#[derive(Default)]
struct Inline {
    out: Vec<Piece>,
    marks: Vec<(DocMark, bool)>,
    wrapper: usize,
    file_owner: Option<usize>,
    lexical_start: Option<usize>,
    cell: bool,
    summary: bool,
}

impl Inline {
    fn marked(&self, mut node: DocNode) -> DocNode {
        if !self.marks.is_empty() {
            node.marks = Some(self.marks.iter().map(|(mark, _)| mark.clone()).collect());
        }
        node
    }

    fn atom(&mut self, node: DocNode, start: usize, marked: bool) {
        let start = self.lexical_start.take().unwrap_or(start);
        let node = if marked { self.marked(node) } else { node };
        self.out.push(Piece::atom(node, start, self.wrapper > 0));
    }

    fn text(&mut self, data: &str, start: usize, soft: bool) {
        if data.is_empty() {
            return;
        }
        self.lexical_start = None;
        let mut piece = Piece::atom(
            if soft {
                DocNode::text(data)
            } else {
                self.marked(DocNode::text(data))
            },
            start,
            self.wrapper > 0,
        );
        if soft {
            piece.soft = Some(0);
        }
        piece.owner = self.file_owner;
        push_text(&mut self.out, piece);
    }
}

fn push_text(out: &mut Vec<Piece>, piece: Piece) {
    if let Some(last) = out.last_mut()
        && last.node.kind == "text"
        && piece.node.kind == "text"
        && last.node.marks == piece.node.marks
        && last.owner == piece.owner
        && !last.empty_file_image
        && !piece.empty_file_image
        && let Some(text) = last.node.text.as_mut()
    {
        if last.soft == Some(0) && text == " " && piece.soft.is_none() {
            last.start = piece.start;
        }
        if let Some(soft) = piece.soft {
            last.soft = Some(soft + text.len());
        }
        text.push_str(piece.node.text.as_deref().unwrap_or(""));
    } else {
        out.push(piece);
    }
}

fn mark(kind: &str, data: Option<Map<String, Value>>) -> DocMark {
    DocMark {
        kind: kind.to_owned(),
        attrs: data,
    }
}

fn brackets(s: &str) -> Option<(&str, &str)> {
    let payload = s.strip_prefix('[')?;
    let mut depth = 0;
    let mut escape = false;
    for (i, char) in payload.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        match char {
            '\\' => escape = true,
            '[' => depth += 1,
            ']' if depth == 0 => return Some((&payload[..i], &payload[i + 1..])),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn link_source(s: &str) -> (&str, Option<&str>, bool) {
    let Some((label, tail)) = brackets(s.strip_prefix('!').unwrap_or(s)) else {
        return ("", None, false);
    };
    if tail.starts_with('(') {
        (label, None, false)
    } else if let Some((reference, _)) = brackets(tail) {
        (label, Some(reference), false)
    } else {
        (label, Some(label), true)
    }
}

fn link_attrs(
    base: (&str, Value),
    title: Option<&str>,
    reference: Option<&str>,
    shortcut: bool,
) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert(base.0.to_owned(), base.1);
    if let Some(title) = title {
        data.insert("title".into(), json!(title));
    }
    if let Some(reference) = reference {
        data.insert("ref".into(), json!(reference));
    }
    if shortcut {
        data.insert("shortcut".into(), json!(true));
    }
    data
}

fn width(s: &str) -> Option<u16> {
    let decimal = |s: &str| (2..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let w = match s.split_once('x') {
        Some((w, h)) if decimal(h) => w,
        Some(_) => return None,
        None => s,
    };
    if !decimal(w) {
        return None;
    }
    w.parse().ok().filter(|n| (40..=4000).contains(n))
}

fn attachment(file: &FileRef) -> DocNode {
    attrs(
        "fileAttachment",
        json!({"fileId":file.file_id,"name":file.name}),
    )
}

fn file_image(file: &FileRef, alt: &str, width: Option<u16>) -> DocNode {
    let mut n = attrs("image", json!({"fileId":file.file_id,"alt":alt}));
    if let Some(width) = width {
        at(&mut n, "width", json!(width));
    }
    n
}

fn color_mark(raw: &str) -> Option<DocMark> {
    let inner = raw.strip_prefix('<')?.strip_suffix('>')?;
    let space = inner.find([' ', '\t', '\n'])?;
    let tag = &inner[..space];
    let highlight = tag.eq_ignore_ascii_case("mark");
    if !highlight && !tag.eq_ignore_ascii_case("span") {
        return None;
    }
    let (key, value) = inner[space..].split_once('=')?;
    if !key.trim().eq_ignore_ascii_case("style") {
        return None;
    }
    let value = value.trim();
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let value = value[1..]
        .strip_suffix(quote)?
        .trim()
        .trim_end_matches(';')
        .trim();
    let (property, hex) = value.split_once(':')?;
    let property = property.trim();
    let background = highlight
        && (property.eq_ignore_ascii_case("background")
            || property.eq_ignore_ascii_case("background-color"));
    if !background && !property.eq_ignore_ascii_case("color") {
        return None;
    }
    let hex = hex.trim().strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    let n = match hex.len() {
        3 => ((((n >> 8) & 15) * 17) << 16) | ((((n >> 4) & 15) * 17) << 8) | ((n & 15) * 17),
        6 => n,
        _ => return None,
    };
    let nearest = PALETTE.iter().min_by_key(|(_, fg, bg)| {
        let other = u32::from_str_radix(if background { bg } else { fg }, 16).unwrap();
        [0, 8, 16]
            .into_iter()
            .map(|shift| (((n >> shift) & 255) as i32 - ((other >> shift) & 255) as i32).pow(2))
            .sum::<i32>()
    })?;
    Some(mark(
        if highlight { "highlight" } else { "textColor" },
        Some(Map::from_iter([("color".into(), json!(nearest.0))])),
    ))
}

impl Mapper<'_> {
    pub(super) fn inlines(&self, nodes: &[Node], cell: bool) -> Vec<Piece> {
        let mut sink = Inline {
            cell,
            ..Inline::default()
        };
        self.inline_walk(nodes.iter(), &mut sink);
        sink.out
    }

    pub(super) fn inline_fragment(&self, source: &str, summary: bool) -> Vec<Piece> {
        use markdown_it::parser::extset::{InlineRootExtSet, RootExtSet};
        let parser = super::parser();
        let root = parser.inline.parse(
            source.to_owned(),
            vec![(0, 0)],
            Node::default(),
            parser,
            &mut RootExtSet::new(),
            &mut InlineRootExtSet::new(),
        );
        let mapper = Mapper {
            source,
            resolver: self.resolver,
        };
        let mut sink = Inline {
            summary,
            ..Inline::default()
        };
        mapper.inline_walk(&root.children, &mut sink);
        sink.out
    }

    pub(super) fn inline_refs<'a>(&self, nodes: impl IntoIterator<Item = &'a Node>) -> Vec<Piece> {
        let mut sink = Inline {
            cell: true,
            ..Inline::default()
        };
        self.inline_walk(nodes, &mut sink);
        sink.out
    }

    fn inline_walk<'a>(&self, nodes: impl IntoIterator<Item = &'a Node>, sink: &mut Inline) {
        for node in nodes {
            let (start, end) = offset(node);
            let raw = self.source.get(start..end).unwrap_or("");
            // A piece begins at its own token (EN-5): text after any opening delimiter, a code
            // span at its opening backtick.
            let kind = if node.is::<Strong>() {
                Some("bold")
            } else if node.is::<Em>() {
                Some("italic")
            } else if node.is::<Strikethrough>() {
                Some("strike")
            } else if node.is::<Highlight>() {
                Some("highlight")
            } else if node.is::<CodeInline>() {
                Some("code")
            } else {
                None
            };
            if let Some(kind) = kind {
                let seen = sink.out.len();
                self.marked_children(node, sink, mark(kind, None), start);
                if kind == "code"
                    && let Some(piece) = sink.out.get_mut(seen)
                {
                    piece.start = start;
                }
            } else if let Some(value) = node.cast::<Text>() {
                sink.text(&value.content, start, false);
            } else if let Some(value) = node.cast::<TextSpecial>() {
                sink.text(&value.content, start, false);
            } else if let Some(d) = node.cast::<Delimiter>() {
                if !sink.summary {
                    sink.text(&d.marker.to_string().repeat(d.left), start, false);
                }
            } else if node.is::<Softbreak>() {
                sink.text(" ", start, true);
            } else if node.is::<Hardbreak>() {
                sink.atom(DocNode::new("hardBreak"), start, false);
            } else if let Some(w) = node.cast::<WikiLinkNode>() {
                self.wiki(w, start, sink);
            } else if let Some(m) = node.cast::<InlineMath>() {
                sink.atom(attrs("inlineMath", json!({"latex":m.0})), start, false);
            } else if let Some(f) = node.cast::<Footnote>() {
                sink.atom(attrs("footnoteRef", json!({"label":f.0})), start, true);
            } else if let Some(html) = node.cast::<HtmlInline>() {
                self.inline_html(&html.content, start, sink);
            } else if let Some(image) = node.cast::<Image>() {
                self.image(image, raw, start, sink);
            } else if let Some(link) = node.cast::<Link>() {
                self.link(node, &link.url, link.title.as_deref(), raw, sink);
            } else if let Some(link) = node.cast::<Autolink>() {
                self.link(node, &link.url, None, "", sink);
            } else if !node.children.is_empty() {
                self.inline_walk(&node.children, sink);
            }
        }
    }

    fn marked_children(&self, node: &Node, sink: &mut Inline, mark: DocMark, start: usize) {
        let old_start = sink.lexical_start;
        let seen = sink.out.len();
        sink.lexical_start = Some(old_start.unwrap_or(start));
        sink.marks.push((mark, false));
        let mark_index = sink.marks.len() - 1;
        sink.wrapper += 1;
        self.inline_walk(&node.children, sink);
        sink.wrapper -= 1;
        if let Some(index) = sink
            .marks
            .iter()
            .enumerate()
            .skip(mark_index)
            .find_map(|(i, (_, html))| (!*html).then_some(i))
        {
            sink.marks.remove(index);
        }
        if sink.out.len() == seen && sink.lexical_start.is_some() {
            sink.lexical_start = old_start;
        }
    }

    fn inline_html(&self, html: &str, start: usize, sink: &mut Inline) {
        if hard_break(html) {
            sink.atom(DocNode::new("hardBreak"), start, false);
            return;
        }
        let open = if html.eq_ignore_ascii_case("<u>") {
            Some(mark("underline", None))
        } else if html.eq_ignore_ascii_case("<mark>") {
            Some(mark("highlight", None))
        } else {
            color_mark(html)
        };
        if let Some(mark) = open {
            sink.marks.push((mark, true));
            sink.lexical_start.get_or_insert(start);
            return;
        }
        let close = if html.eq_ignore_ascii_case("</u>") {
            "underline"
        } else if html.eq_ignore_ascii_case("</mark>") {
            "highlight"
        } else if html.eq_ignore_ascii_case("</span>") {
            "textColor"
        } else {
            ""
        };
        if let Some(index) = sink
            .marks
            .iter()
            .rposition(|(mark, html)| *html && mark.kind == close)
        {
            sink.marks.remove(index);
        } else if !matches!(close, "highlight" | "underline") {
            sink.atom(attrs("htmlInline", json!({"html":html})), start, true);
        }
    }

    fn wiki(&self, w: &WikiLinkNode, start: usize, sink: &mut Inline) {
        let link = &w.link;
        let name = link.target.as_str();
        if link.embed
            && !name.is_empty()
            && let Some(file) = self.resolver.resolve_file(name)
        {
            let alias = link.alias.as_deref().unwrap_or("");
            let size = width(alias);
            let node = if file.image {
                file_image(&file, if size.is_some() { "" } else { alias }, size)
            } else {
                attachment(&file)
            };
            sink.atom(node, start, false);
            return;
        }
        let id = (!name.is_empty())
            .then(|| self.resolver.resolve_page(name))
            .flatten();
        if id.is_none()
            && !link.embed
            && link.anchor.is_none()
            && link.alias.is_none()
            && crate::daily::parse_date_key(name).is_some()
        {
            sink.atom(attrs("dateMention", json!({"date":name})), start, false);
            return;
        }
        if id.is_none() && !self.resolver.keep_unresolved() {
            sink.text(&w.markup, start, false);
            return;
        }
        let label = link.alias.as_deref().unwrap_or_else(|| {
            if name.ends_with('/') {
                name
            } else {
                name.rsplit('/').next().unwrap_or(name)
            }
        });
        let mut node = attrs("pageLink", json!({"id":id,"label":label}));
        if id.is_none() {
            at(&mut node, "target", json!(name));
        }
        if let Some(anchor) = &link.anchor {
            at(&mut node, "anchor", json!(anchor));
        }
        if let Some(alias) = &link.alias {
            at(&mut node, "alias", json!(alias));
        }
        if link.embed {
            at(&mut node, "embed", json!(true));
        }
        sink.atom(node, start, false);
    }

    fn link(&self, token: &Node, href: &str, title: Option<&str>, raw: &str, sink: &mut Inline) {
        let (start, _) = offset(token);
        if let Some(id) = self.resolver.resolve_link(href) {
            let nodes = self.inlines(&token.children, sink.cell);
            let label = nodes
                .iter()
                .map(|p| crate::doc::inline_text(&p.node))
                .collect::<String>();
            sink.atom(
                attrs("pageLink", json!({"id":id,"label":label})),
                start,
                false,
            );
            return;
        }
        let owner = sink.file_owner;
        let attrs = if let Some(file) = self.resolver.resolve_file(href) {
            sink.file_owner = Some(start);
            Map::from_iter([
                ("href".into(), json!(href)),
                (
                    "fileRef".into(),
                    json!({"fileId":file.file_id,"name":file.name,"image":file.image}),
                ),
            ])
        } else {
            let (_, reference, shortcut) = link_source(raw);
            link_attrs(("href", json!(href)), title, reference, shortcut)
        };
        self.marked_children(token, sink, mark("link", Some(attrs)), start);
        sink.file_owner = owner;
    }

    fn image(&self, token: &Image, raw: &str, start: usize, sink: &mut Inline) {
        let (alt, reference, shortcut) = link_source(raw);
        let unescaped;
        let alt = if sink.cell && alt.contains("\\|") {
            unescaped = alt.replace("\\|", "|");
            &unescaped
        } else {
            alt
        };
        let (alt, size) = alt
            .split_once('|')
            .and_then(|(label, size)| {
                width(size.trim_end_matches(js_space))
                    .map(|w| (label.trim_matches(js_space), Some(w)))
            })
            .unwrap_or((alt, None));
        let file = self.resolver.resolve_file(&token.url);
        if let Some(file) = &file
            && !file.image
        {
            let mut node = sink.marked(DocNode::text(alt));
            let data = Map::from_iter([
                ("href".into(), json!(token.url)),
                (
                    "fileRef".into(),
                    json!({"fileId":file.file_id,"name":file.name,"image":false}),
                ),
            ]);
            node.marks
                .get_or_insert_with(Vec::new)
                .push(mark("link", Some(data)));
            let mut piece = Piece::atom(
                node,
                sink.lexical_start.take().unwrap_or(start),
                sink.wrapper > 0,
            );
            piece.owner = Some(start);
            piece.empty_file_image = alt.is_empty();
            sink.out.push(piece);
            return;
        }
        let mut data = Map::new();
        data.insert(
            "fileId".into(),
            file.as_ref().map_or(Value::Null, |f| json!(f.file_id)),
        );
        if file.is_none() {
            data.insert("src".into(), json!(token.url));
        }
        data.insert("alt".into(), json!(alt));
        if let Some(size) = size {
            data.insert("width".into(), json!(size));
        }
        if let Some(title) = &token.title {
            data.insert("title".into(), json!(title));
        }
        if let Some(label) = reference {
            data.insert("ref".into(), json!(label));
        }
        if shortcut {
            data.insert("shortcut".into(), json!(true));
        }
        sink.atom(DocNode::new("image").with_attrs(data), start, false);
    }
}

pub(super) fn extract_id(pieces: &mut Vec<Piece>) -> Option<String> {
    let piece = pieces.last_mut()?;
    let text = piece.node.text.as_mut()?;
    let trimmed = text.trim_end_matches([' ', '\t']);
    let (left, id) = trimmed.rsplit_once('^')?;
    let delimiter = left.len().checked_sub(1)?;
    if !matches!(left.as_bytes()[delimiter], b' ' | b'\t')
        || piece.soft == Some(delimiter)
        || !valid_id(id)
    {
        return None;
    }
    let id = id.to_owned();
    text.truncate(delimiter);
    if text.is_empty() {
        pieces.pop();
    }
    Some(id)
}

fn file_link(node: &DocNode) -> Option<FileRef> {
    let file = node
        .marks
        .as_ref()?
        .iter()
        .find_map(|m| m.attrs.as_ref()?.get("fileRef"))?;
    Some(FileRef {
        file_id: file.get("fileId")?.as_str()?.to_owned(),
        name: file.get("name")?.as_str()?.to_owned(),
        image: file.get("image")?.as_bool()?,
    })
}

fn meaningful(piece: &Piece) -> bool {
    piece.node.kind != "hardBreak"
        && (piece.node.kind != "text"
            || !piece
                .node
                .text
                .as_deref()
                .unwrap_or("")
                .trim_matches(js_space)
                .is_empty()
            || piece.empty_file_image)
}

pub(super) fn lift(
    mut input: Vec<Piece>,
    id: Option<String>,
    empty_start: usize,
) -> (Vec<(usize, DocNode)>, bool) {
    // A single resolved file link can be represented as a block, but a mixed run remains linked text.
    if let Some(first) = input.iter().find(|p| meaningful(p))
        && let Some(owner) = first.owner
        && input
            .iter()
            .filter(|p| meaningful(p))
            .all(|p| p.owner == Some(owner))
        && let Some(file) = file_link(&first.node)
    {
        let mut node = if file.image {
            file_image(&file, "", None)
        } else {
            attachment(&file)
        };
        if let Some(id) = id {
            at(&mut node, "blockId", json!(id));
        }
        return (vec![(empty_start, node)], false);
    }
    let mut merged = Vec::with_capacity(input.len());
    for mut piece in input.drain(..) {
        if let Some(marks) = &mut piece.node.marks {
            for mark in marks {
                if let Some(attrs) = &mut mark.attrs {
                    attrs.shift_remove("fileRef");
                }
            }
        }
        piece.owner = None;
        if !piece.empty_file_image {
            push_text(&mut merged, piece);
        }
    }
    let mut blocks = Vec::new();
    let mut run = Vec::new();
    let mut wrapped_media = false;
    let mut split = false;
    for piece in merged {
        if matches!(piece.node.kind.as_str(), "image" | "fileAttachment") {
            flush(&mut run, &mut blocks, true, split);
            wrapped_media |= piece.wrapped;
            blocks.push((piece.start, piece.node));
            split = true;
        } else {
            run.push(piece);
        }
    }
    flush(&mut run, &mut blocks, split && id.is_some(), split);
    if blocks.is_empty() {
        blocks.push((
            empty_start,
            DocNode::new("paragraph").with_content(Vec::new()),
        ));
    }
    if let Some(id) = id {
        at(&mut blocks[0].1, "blockId", json!(id));
    }
    let group = wrapped_media && blocks.len() > 1;
    (blocks, group)
}

fn flush(run: &mut Vec<Piece>, blocks: &mut Vec<(usize, DocNode)>, before: bool, after: bool) {
    if before {
        while let Some(last) = run.last_mut() {
            if last.node.kind == "hardBreak" {
                run.pop();
                continue;
            }
            if let Some(value) = &mut last.node.text {
                value.truncate(value.trim_end_matches(js_space).len());
                if value.is_empty() {
                    run.pop();
                    continue;
                }
            }
            break;
        }
    }
    if before || after {
        let leading_empty = run.iter().take_while(|piece| !meaningful(piece)).count();
        run.drain(..leading_empty);
    }
    if !run.is_empty() && (!(before || after) || run.iter().any(meaningful)) {
        blocks.push((
            run[0].start,
            DocNode::new("paragraph").with_content(run.drain(..).map(|p| p.node).collect()),
        ));
    } else {
        run.clear();
    }
}

pub(super) fn summary_nodes(pieces: Vec<Piece>) -> Vec<DocNode> {
    let mut out = Vec::new();
    for mut piece in pieces {
        let data = match piece.node.kind.as_str() {
            "text" => {
                push_text(&mut out, piece);
                continue;
            }
            "pageLink" | "inlineMath" => crate::doc::inline_text(&piece.node),
            "footnoteRef" => format!(
                "[^{}]",
                piece
                    .node
                    .attr("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
            ),
            _ => continue,
        };
        piece.node = with_marks(
            DocNode::text(data),
            piece.node.marks.as_deref().unwrap_or(&[]),
        );
        push_text(&mut out, piece);
    }
    out.into_iter().map(|p| p.node).collect()
}
