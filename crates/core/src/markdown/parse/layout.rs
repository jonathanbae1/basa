use super::{Mapper, at, attrs, inline::summary_nodes, offset, support::nonempty_body};
use crate::{markdown::js_space, model::DocNode};
use markdown_it::{
    Node,
    plugins::{cmark::block::paragraph::Paragraph, html::html_block::HtmlBlock},
};
use serde_json::json;

#[derive(Clone, Copy)]
pub(super) enum Event<'a> {
    Token(&'a Node),
    Html { raw: &'a str, start: usize },
}

impl<'a> Event<'a> {
    pub(super) fn start(self) -> usize {
        match self {
            Self::Token(node) => offset(node).0,
            Self::Html { start, .. } => start,
        }
    }
    pub(super) fn token(&self) -> Option<&'a Node> {
        match *self {
            Self::Token(node) => Some(node),
            Self::Html { .. } => None,
        }
    }
    pub(super) fn html(&self) -> Option<&'a str> {
        match *self {
            Self::Html { raw, .. } => Some(raw),
            Self::Token(node) => Some(&node.cast::<HtmlBlock>()?.content),
        }
    }
}

pub(super) struct Tag<'a> {
    pub name: &'a str,
    pub close: bool,
    end: usize,
    attributes: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Tag<'a> {
    pub(super) fn parse(source: &'a str) -> Option<Self> {
        let source = source.strip_prefix('<')?;
        let (close, body) = source
            .strip_prefix('/')
            .map_or((false, source), |body| (true, body));
        let name_len = body
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
            .count();
        if name_len == 0 {
            return None;
        }
        let name = &body[..name_len];
        let mut rest = &body[name_len..];
        let mut attributes = Vec::new();
        loop {
            let trimmed = rest.trim_start_matches([' ', '\t', '\n', '\r']);
            if let Some(after) = trimmed
                .strip_prefix('>')
                .or_else(|| trimmed.strip_prefix("/>"))
            {
                return Some(Self {
                    name,
                    close,
                    end: 1 + source.len() - after.len(),
                    attributes,
                });
            }
            if close || rest.len() == trimmed.len() {
                return None;
            }
            let len = trimmed
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':'))
                .count();
            if len == 0 {
                return None;
            }
            let key = &trimmed[..len];
            rest = &trimmed[len..];
            let val = rest
                .trim_start_matches([' ', '\t', '\n', '\r'])
                .strip_prefix('=');
            if let Some(value) = val {
                let value = value.trim_start_matches([' ', '\t', '\n', '\r']);
                if let Some(quote) = value.chars().next().filter(|c| matches!(c, '\'' | '"')) {
                    let (value, tail) = value[1..].split_once(quote)?;
                    attributes.push((key, Some(value)));
                    rest = tail;
                } else {
                    let n = value
                        .find([' ', '\t', '\r', '\n', '>'])
                        .unwrap_or(value.len());
                    if n == 0 {
                        return None;
                    }
                    attributes.push((key, Some(&value[..n])));
                    rest = &value[n..];
                }
            } else {
                attributes.push((key, None));
            }
        }
    }

    pub(super) fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
    fn has(&self, name: &str) -> bool {
        self.attributes
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    }
    pub(super) fn value(&self, name: &str) -> Option<&'a str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))?
            .1
    }
}

fn whole_tag(raw: &str) -> Option<Tag<'_>> {
    let raw = raw.trim_matches(js_space);
    Tag::parse(raw).filter(|tag| tag.end == raw.len())
}

#[derive(Clone, Copy)]
enum Div {
    Columns,
    Column(Option<f64>),
    End,
}

fn decimal(value: &str) -> Option<f64> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !value
        .split_once('.')
        .map_or_else(|| digits(value), |(n, d)| digits(n) && digits(d))
    {
        return None;
    }
    value
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

fn div(raw: &str) -> Option<Div> {
    let tag = whole_tag(raw)?;
    if !tag.is("div") {
        return None;
    }
    if tag.close {
        return Some(Div::End);
    }
    if tag.has("data-columns") && tag.attributes.len() == 1 && tag.value("data-columns").is_none() {
        return Some(Div::Columns);
    }
    if tag.has("data-column")
        && tag.value("data-column").is_none()
        && (tag.attributes.len() == 1 || tag.attributes.len() == 2 && tag.has("data-width"))
    {
        return Some(Div::Column(tag.value("data-width").and_then(decimal)));
    }
    None
}

fn structural(line: &str) -> bool {
    div(line).is_some()
        || whole_tag(line).is_some_and(|t| (t.is("figure") || t.is("figcaption")) && t.close)
}

pub(super) fn events<'a>(tokens: &'a [Node], source: &str) -> Vec<Event<'a>> {
    let mut result = Vec::with_capacity(tokens.len());
    let mut column_depth = 0usize;
    for token in tokens {
        let mut split = false;
        if let Some(html) = token.cast::<HtmlBlock>() {
            let lines = html.content.lines();
            let first = lines.clone().next();
            if lines.clone().all(structural)
                && (column_depth > 0
                    || first
                        .and_then(div)
                        .is_some_and(|d| matches!(d, Div::Columns)))
            {
                split = lines.clone().count() > 1;
                for line in lines {
                    match div(line) {
                        Some(Div::Columns | Div::Column(_)) => column_depth += 1,
                        Some(Div::End) => column_depth = column_depth.saturating_sub(1),
                        None => {}
                    }
                }
            } else if first
                .and_then(whole_tag)
                .is_some_and(|tag| tag.is("figcaption") && tag.close)
                && html.content.lines().all(structural)
            {
                split = html.content.lines().count() > 1;
            }
            if split {
                let mut start = offset(token).0;
                for raw in html.content.split_inclusive('\n') {
                    result.push(Event::Html { raw, start });
                    start = super::next_line(source, super::line_end(source, start));
                }
            }
        }
        if !split {
            result.push(Event::Token(token));
        }
    }
    result
}

fn event_tag(event: Option<&Event<'_>>, tag: &str, close: bool) -> bool {
    event
        .and_then(Event::html)
        .and_then(whole_tag)
        .is_some_and(|t| t.is(tag) && t.close == close && t.attributes.is_empty())
}

impl Mapper<'_> {
    pub(super) fn layout(&self, events: &[Event<'_>]) -> Option<(DocNode, usize)> {
        let html = events.first()?.html()?;
        if matches!(div(html), Some(Div::Columns)) {
            return Some(self.columns(events));
        }
        let raw = html.trim_start_matches(js_space);
        let outer = Tag::parse(raw)?;
        if outer.close {
            return None;
        }
        if outer.is("figure")
            && outer.end == raw.trim_end_matches(js_space).len()
            && (outer.attributes.is_empty()
                || outer.attributes.len() == 1 && outer.has("data-align"))
        {
            return self.figure(events, outer.value("data-align"));
        }
        if outer.is("details") || outer.is("aside") {
            return Some(self.wrapper(events, raw, outer));
        }
        None
    }

    fn columns(&self, events: &[Event<'_>]) -> (DocNode, usize) {
        let (children, end) = self.div_body(events, 1, false);
        (DocNode::new("columns").with_content(children), end)
    }

    fn div_body(
        &self,
        events: &[Event<'_>],
        mut index: usize,
        column: bool,
    ) -> (Vec<DocNode>, usize) {
        let mut docs = Vec::new();
        let mut start = index;
        while index < events.len() {
            match events[index].html().and_then(div) {
                Some(Div::End) => {
                    docs.extend(
                        self.events(&events[start..index], false)
                            .into_iter()
                            .flat_map(|u| u.nodes),
                    );
                    return (docs, index + 1);
                }
                Some(Div::Column(width)) if !column => {
                    docs.extend(
                        self.events(&events[start..index], false)
                            .into_iter()
                            .flat_map(|u| u.nodes),
                    );
                    let (content, consumed) = self.div_body(events, index + 1, true);
                    let mut col = DocNode::new("column").with_content(content);
                    if let Some(width) = width {
                        let value = if width.fract() == 0.0 && width < u64::MAX as f64 {
                            json!(width as u64)
                        } else {
                            json!(width)
                        };
                        at(&mut col, "width", value);
                    }
                    docs.push(col);
                    index = consumed;
                    start = index;
                }
                Some(Div::Columns) => {
                    docs.extend(
                        self.events(&events[start..index], false)
                            .into_iter()
                            .flat_map(|unit| unit.nodes),
                    );
                    let (nested, consumed) = self.columns(&events[index..]);
                    docs.push(nested);
                    index += consumed;
                    start = index;
                }
                _ => index += 1,
            }
        }
        docs.extend(
            self.events(&events[start..index], false)
                .into_iter()
                .flat_map(|u| u.nodes),
        );
        (docs, index)
    }

    fn figure(&self, events: &[Event<'_>], align: Option<&str>) -> Option<(DocNode, usize)> {
        let photo = events.get(1)?.token().filter(|n| n.is::<Paragraph>())?;
        let mut mapped = self.children(std::slice::from_ref(photo));
        if mapped.len() != 1
            || mapped[0].kind != "image"
            || mapped[0].attr("blockId").is_some()
            || !event_tag(events.get(2), "figcaption", false)
        {
            return None;
        }
        let (caption, close) = if event_tag(events.get(3), "figcaption", true) {
            (Vec::new(), 3)
        } else {
            let token = events.get(3)?.token().filter(|t| t.is::<Paragraph>())?;
            if !event_tag(events.get(4), "figcaption", true) {
                return None;
            }
            let mut res = self.children(std::slice::from_ref(token));
            if res.len() != 1 || res[0].kind != "paragraph" {
                return None;
            }
            (res.remove(0).content.unwrap_or_default(), 4)
        };
        if !event_tag(events.get(close + 1), "figure", true) {
            return None;
        }
        let mut figure = DocNode::new("figure").with_content(vec![
            mapped.remove(0),
            DocNode::new("figcaption").with_content(caption),
        ]);
        if let Some(align @ ("left" | "center" | "right")) = align {
            at(&mut figure, "align", json!(align));
        }
        Some((figure, close + 2))
    }

    fn wrapper(&self, events: &[Event<'_>], raw: &str, outer: Tag<'_>) -> (DocNode, usize) {
        let details = outer.is("details");
        let mut initial = &raw[outer.end..];
        let summary = if details {
            take_summary(&mut initial)
        } else {
            None
        };
        let mut close_index = 0;
        let mut inner_end = 1;
        let mut last = "";
        let mut nested = 0usize;
        let close_here = find_close(initial, outer.name, &mut nested);
        let closes_wrapper = close_here.is_some_and(|end| {
            Tag::parse(&initial[end..])
                .is_some_and(|close| initial[end + close.end..].trim_matches(js_space).is_empty())
        });
        if let Some(end) = close_here {
            initial = &initial[..end];
        }
        if !closes_wrapper {
            close_index = events.len() - 1;
            inner_end = events.len();
            for (i, event) in events.iter().enumerate().skip(1) {
                let Some(html) = event.html() else {
                    continue;
                };
                if let Some(end) = find_close(html, outer.name, &mut nested) {
                    close_index = i;
                    inner_end = i;
                    last = &html[..end];
                    break;
                }
            }
        }
        let mut remaining = &events[1..inner_end];
        let mut icon = None;
        let mut icons_removed = 0;
        if !details {
            initial = initial.trim_start_matches(js_space);
            for _ in 0..2 {
                if let Some(rest) = notion_image(initial) {
                    icons_removed += 1;
                    initial = rest;
                } else if initial.trim_matches(js_space).is_empty()
                    && let Some(rest) = remaining
                        .first()
                        .and_then(Event::html)
                        .and_then(notion_image)
                {
                    initial = rest;
                    icons_removed += 1;
                    remaining = &remaining[1..];
                } else {
                    break;
                }
            }
            if let Some((glyph, rest)) = pictograph(initial) {
                icon = Some(glyph);
                initial = rest;
            } else if initial.trim_matches(js_space).is_empty()
                && let Some(token) = remaining
                    .first()
                    .and_then(Event::token)
                    .filter(|p| p.is::<Paragraph>())
            {
                let (a, b) = offset(token);
                if let Some((glyph, rest)) = self.source.get(a..b).and_then(pictograph) {
                    icon = Some(glyph);
                    initial = rest;
                    remaining = &remaining[1..];
                }
            }
        }
        let mut body = self.fragment(if details {
            initial.trim_matches(js_space)
        } else {
            initial
        });
        if icons_removed > 1
            && initial.starts_with(' ')
            && let Some(first) = body
                .first_mut()
                .and_then(|n| n.content.as_mut())
                .and_then(|c| c.first_mut())
                .and_then(|n| n.text.as_mut())
        {
            first.insert_str(
                0,
                &initial[..initial.len() - initial.trim_start_matches(' ').len()],
            );
        }
        body.extend(
            self.events(remaining, false)
                .into_iter()
                .flat_map(|u| u.nodes),
        );
        body.extend(self.fragment(last));
        let body = nonempty_body(body);
        if details {
            let mut summary_node = DocNode::new("detailsSummary").with_content(Vec::new());
            if let Some(summary) = summary {
                let (level, plain) = summary_text(summary);
                if let Some(level) = level {
                    at(&mut summary_node, "level", json!(level));
                }
                let plain = if plain.contains("&amp;") {
                    plain.replace("&amp;", "&")
                } else {
                    plain
                };
                summary_node.content = Some(summary_nodes(self.inline_fragment(&plain, true)));
            }
            (
                attrs("details", json!({"open":outer.has("open")})).with_content(vec![
                    summary_node,
                    DocNode::new("detailsContent").with_content(body),
                ]),
                close_index + 1,
            )
        } else {
            let mut aside =
                attrs("callout", json!({"tone":"note","kind":"note"})).with_content(body);
            if let Some(icon) = icon {
                at(&mut aside, "icon", json!(icon));
            }
            (aside, close_index + 1)
        }
    }
}

fn find_close(raw: &str, name: &str, depth: &mut usize) -> Option<usize> {
    for (index, _) in raw.match_indices('<') {
        if let Some(tag) = Tag::parse(&raw[index..]).filter(|t| t.is(name)) {
            if tag.close {
                if *depth == 0 {
                    return Some(index);
                }
                *depth -= 1;
            } else {
                *depth += 1;
            }
        }
    }
    None
}

fn take_summary<'a>(body: &mut &'a str) -> Option<&'a str> {
    let source = body.trim_start_matches(js_space);
    let tag = Tag::parse(source).filter(|t| !t.close && t.is("summary"))?;
    let raw = &source[tag.end..];
    let close = find_close(raw, "summary", &mut 0)?;
    *body = &raw[close + Tag::parse(&raw[close..])?.end..];
    Some(&raw[..close])
}

fn summary_text(raw: &str) -> (Option<u8>, String) {
    let mut text = String::new();
    let mut level = None;
    let mut scan = raw;
    while let Some(i) = scan.find('<') {
        text.push_str(&scan[..i]);
        scan = &scan[i..];
        if let Some(tag) = Tag::parse(scan) {
            if !tag.close
                && let [b'h' | b'H', digit @ b'1'..=b'6'] = tag.name.as_bytes()
            {
                level.get_or_insert(digit - b'0');
            }
            scan = &scan[tag.end..];
        } else if let Some(end) = scan.find('>') {
            scan = &scan[end + 1..];
        } else {
            break;
        }
    }
    text.push_str(scan);
    if !text.contains('\n') {
        return (level, text);
    }
    let mut combined = String::with_capacity(text.len());
    let mut rows = text.split('\n').peekable();
    while let Some(row) = rows.next() {
        if rows.peek().is_none() {
            combined.push_str(row);
        } else {
            let row = row.trim_end_matches('\r');
            let trimmed = row.trim_end_matches([' ', '\t']);
            combined.push_str(trimmed);
            if row.len() > trimmed.len() {
                combined.push(' ');
            }
        }
    }
    (level, combined)
}

fn notion_image(raw: &str) -> Option<&str> {
    let source = raw.trim_start_matches(js_space);
    let tag = Tag::parse(source).filter(|t| t.is("img") && !t.close)?;
    let path = tag.value("src")?;
    (path.starts_with("notion://custom_emoji/") || path.starts_with("/icons/"))
        .then_some(&source[tag.end..])
}

fn pictograph(raw: &str) -> Option<(&str, &str)> {
    let raw = raw.trim_start_matches(js_space);
    let mut chars = raw.char_indices();
    if !icon_starter(chars.next()?.1) {
        return None;
    }
    let end = chars
        .find(|(_, c)| {
            !icon_starter(*c) && !matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}')
        })
        .map_or(raw.len(), |(i, _)| i);
    (end == raw.len() || raw[end..].starts_with(js_space))
        .then(|| (&raw[..end], raw[end..].trim_start_matches(js_space)))
}

fn icon_starter(c: char) -> bool {
    matches!(c as u32,
        0xa9 | 0xae | 0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21a9..=0x21aa |
        0x231a..=0x231b | 0x2328 | 0x2388 | 0x23cf | 0x23e9..=0x23f3 | 0x23f8..=0x23fa | 0x24c2 |
        0x25aa..=0x25ab | 0x25b6 | 0x25c0 | 0x25fb..=0x25fe | 0x2600..=0x2605 | 0x2607..=0x2612 |
        0x2614..=0x2685 | 0x2690..=0x2705 | 0x2708..=0x2712 | 0x2714 | 0x2716 | 0x271d | 0x2721 |
        0x2728 | 0x2733..=0x2734 | 0x2744 | 0x2747 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 |
        0x2763..=0x2767 | 0x2795..=0x2797 | 0x27a1 | 0x27b0 | 0x27bf | 0x2934..=0x2935 |
        0x2b05..=0x2b07 | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 | 0x3030 | 0x303d | 0x3297 | 0x3299 |
        0x1f000..=0x1f0ff | 0x1f10d..=0x1f10f | 0x1f12f | 0x1f16c..=0x1f171 | 0x1f17e..=0x1f17f |
        0x1f18e | 0x1f191..=0x1f19a | 0x1f1ad..=0x1f1e5 | 0x1f201..=0x1f20f | 0x1f21a | 0x1f22f |
        0x1f232..=0x1f23a | 0x1f23c..=0x1f23f | 0x1f249..=0x1f3fa | 0x1f400..=0x1f53d |
        0x1f546..=0x1f64f | 0x1f680..=0x1f6ff | 0x1f774..=0x1f77f | 0x1f7d5..=0x1f7ff |
        0x1f80c..=0x1f80f | 0x1f848..=0x1f84f | 0x1f85a..=0x1f85f | 0x1f888..=0x1f88f |
        0x1f8ae..=0x1f8ff | 0x1f90c..=0x1f93a | 0x1f93c..=0x1f945 | 0x1f947..=0x1faff | 0x1fc00..=0x1fffd)
}
