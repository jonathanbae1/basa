use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::{
    doc::inline_text,
    envelope::LIMITS,
    markdown::{self, Resolver},
    model::{DatabaseDef, DocNode, PageKind},
    page_file::read_page_text,
    report::Report,
    vault_paths::extension,
};

#[derive(Debug, Default)]
pub struct ImportedFields {
    pub tags: Option<Vec<String>>,
    pub extra: Option<Map<String, Value>>,
    pub icon: Option<String>,
    pub kind: Option<PageKind>,
    pub database: Option<DatabaseDef>,
}

#[derive(Debug)]
pub struct ImportedFile {
    pub title: String,
    pub doc: DocNode,
    pub fields: ImportedFields,
}

pub fn mime_type(name: &str) -> &'static str {
    match extension(name).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" => "text/plain",
        "json" => "application/json",
        "csv" => "text/csv",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
}

fn attributes(mut text: &str) -> Option<Vec<(&str, &str)>> {
    let mut pairs = Vec::new();
    while !text.trim_start().is_empty() {
        text = text.trim_start();
        let at = text.find('=')?;
        let name = &text[..at];
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        {
            return None;
        }
        let (value, rest) = text[at + 1..].strip_prefix('"')?.split_once('"')?;
        if rest.chars().next().is_some_and(|c| !c.is_whitespace()) {
            return None;
        }
        pairs.push((name, value));
        text = rest;
    }
    (!pairs.is_empty()).then_some(pairs)
}

fn suffix(line: &str) -> Option<(&str, Vec<(&str, &str)>)> {
    let prefix = line.trim_end().strip_suffix('}')?;
    prefix
        .rmatch_indices('{')
        .find_map(|(at, _)| Some((prefix[..at].trim_end(), attributes(&prefix[at + 1..])?)))
}

fn tag<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let line = line.trim();
    let open = line.strip_prefix('<')?.strip_suffix('>')?;
    let prefix = open.get(..name.len())?;
    let tail = &open[name.len()..];
    (prefix.eq_ignore_ascii_case(name)
        && !tail.contains('>')
        && (tail.is_empty() || tail.starts_with('/') || tail.starts_with(char::is_whitespace)))
    .then_some(tail)
}

pub(super) fn has_icon(text: &str) -> bool {
    text.chars().next().is_some_and(|c| matches!(c as u32, 0x1f000..=0x1faff | 0x2300..=0x23ff | 0x2600..=0x27bf | 0x2b00..=0x2bff))
}

fn strip_spans(mut line: &str) -> String {
    let mut result = String::new();
    while let Some(at) = line.find('<') {
        let Some(end) = line[at..].find('>').map(|end| at + end) else {
            break;
        };
        let token = &line[at..=end];
        result.push_str(&line[..at]);
        if !token.eq_ignore_ascii_case("</span>") && tag(token, "span").is_none() {
            result.push_str(token);
        }
        line = &line[end + 1..];
    }
    result.push_str(line);
    result
}

pub fn from_notion_markdown(text: &str) -> String {
    if ![
        "<table_of_contents",
        "<empty-block",
        "<details",
        "<callout",
        "{color=\"",
        "{toggle=\"",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        return text.into();
    }
    let lines: Vec<_> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    translate(&lines, false)
}

fn translate(lines: &[&str], in_container: bool) -> String {
    let mut chunks = Vec::with_capacity(lines.len());
    let mut at = 0;
    while let Some(&line) = lines.get(at) {
        at += 1;
        if tag(line, "table_of_contents").is_some() {
            chunks.push("\n<!-- toc -->\n".into());
            continue;
        }
        if tag(line, "empty-block").is_some_and(|a| a.trim() == "/") {
            chunks.push("\n<br>\n".into());
            continue;
        }
        if let Some((name, args)) = ["details", "callout"]
            .into_iter()
            .find_map(|name| Some((name, tag(line, name)?)))
        {
            let close = format!("</{name}>");
            let mut depth = 1;
            let end = lines[at..].iter().position(|l| {
                if tag(l, name).is_some() {
                    depth += 1;
                }
                if l.trim().eq_ignore_ascii_case(&close) {
                    depth -= 1;
                }
                depth == 0
            });
            if let Some(end) = end {
                let body: Vec<_> = lines[at..at + end]
                    .iter()
                    .map(|l| l.strip_prefix('\t').unwrap_or(l))
                    .collect();
                let body = translate(&body, true);
                if name == "callout" {
                    let icon = args
                        .split_once("icon=\"")
                        .and_then(|(_, tail)| tail.split_once('"'))
                        .map_or("", |(i, _)| i);
                    let icon = if has_icon(icon) { icon } else { "" };
                    chunks.push(format!("\n<aside>{icon}\n{body}\n\n</aside>\n"));
                } else {
                    let ending = if end == 0 { "" } else { "\n" };
                    chunks.push(format!("\n<details>\n{body}{ending}\n</details>"));
                }
                at += end + 1;
                continue;
            }
        }
        let trailing = suffix(line);
        if let Some((heading, args)) = &trailing
            && args.contains(&("toggle", "true"))
        {
            let head = heading.trim_start();
            let level = head.bytes().take_while(|&x| x == b'#').count();
            if (1..=6).contains(&level)
                && let Some(label) = head[level..].strip_prefix(' ')
            {
                let first = at;
                while lines
                    .get(at)
                    .is_some_and(|s| s.trim().is_empty() || s.starts_with('\t'))
                {
                    at += 1;
                }
                let child: Vec<_> = lines[first..at]
                    .iter()
                    .map(|l| l.strip_prefix('\t').unwrap_or(l))
                    .collect();
                let after = if at < lines.len() { "\n" } else { "" };
                let line_end = if child.is_empty() { "" } else { "\n" };
                chunks.push(format!("\n<details>\n<summary><h{level}>{}</h{level}></summary>\n\n{}{line_end}\n</details>{after}", strip_spans(label), translate(&child, true)));
                continue;
            }
        }
        let line = trailing.map_or(line, |(rest, _)| rest);
        chunks.push(if in_container {
            strip_spans(line)
        } else {
            line.into()
        });
    }
    chunks.join("\n")
}

pub(super) fn empty_doc() -> DocNode {
    DocNode::new("doc").with_content(vec![DocNode::new("paragraph")])
}

pub fn read_imported_file(
    text: &str,
    fallback_title: &str,
    resolver: &dyn Resolver,
) -> Result<ImportedFile, Report> {
    let fields = read_page_text(text);
    let valid = fields.error.is_none();
    let body = if valid { fields.body.as_str() } else { text };
    let normalized = from_notion_markdown(body);
    let mut doc = markdown::parse(&normalized, resolver, LIMITS)?;
    let first = doc
        .children()
        .first()
        .filter(|h| h.kind == "heading" && h.attr("level").and_then(Value::as_u64) == Some(1))
        .map(inline_text)
        .filter(|text| !text.trim().is_empty());
    let title = fields
        .title
        .or_else(|| first.clone())
        .unwrap_or_else(|| fallback_title.to_owned());
    if let Some(blocks) = &mut doc.content {
        if first.as_ref() == Some(&title) {
            blocks.remove(0);
        }
        let mut headings = BTreeSet::new();
        for block in blocks.iter_mut().rev() {
            if block.kind == "heading" {
                headings.insert(inline_text(block).trim().to_lowercase());
            } else if block.kind == "bulletList" {
                let mut entries = Vec::new();
                if list_labels(block, &mut entries)
                    && !entries.is_empty()
                    && (entries.iter().all(|(_, anchor, _)| *anchor)
                        || (entries.len() >= 2
                            && entries
                                .iter()
                                .all(|(label, _, plain)| *plain && headings.contains(label))))
                {
                    *block = DocNode::new("tableOfContents");
                }
            }
        }
        if blocks.is_empty() {
            doc = empty_doc();
        }
    }
    let kind = fields.kind.filter(|kind| *kind == PageKind::Database);
    Ok(ImportedFile {
        title,
        doc,
        fields: if valid {
            ImportedFields {
                tags: Some(fields.tags),
                extra: Some(fields.extra),
                icon: fields.icon,
                kind,
                database: fields.database,
            }
        } else {
            ImportedFields::default()
        },
    })
}

fn list_labels(list: &DocNode, entries: &mut Vec<(String, bool, bool)>) -> bool {
    list.children().iter().all(|item| {
        let Some((label, children)) = item.children().split_first() else {
            return false;
        };
        if item.kind != "listItem" || label.kind != "paragraph" || label.children().is_empty() {
            return false;
        }
        let href = |node: &DocNode| {
            node.marks
                .as_ref()?
                .iter()
                .find(|m| m.kind == "link")?
                .attrs
                .as_ref()?
                .get("href")?
                .as_str()
                .map(str::to_owned)
        };
        let anchor = label
            .children()
            .iter()
            .all(|n| href(n).is_some_and(|h| h.starts_with('#') || h.starts_with("about:blank#")));
        let plain = label
            .children()
            .iter()
            .all(|n| n.kind == "text" && href(n).is_none());
        entries.push((inline_text(label).trim().to_lowercase(), anchor, plain));
        children
            .iter()
            .all(|child| child.kind == "bulletList" && list_labels(child, entries))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{NoNamer, NoResolver};

    #[test]
    fn headings_and_candidate_toc_lists_leave_unmatched_content() {
        let input =
            "# **Title**\n\n- One\n- Two\n\n# One\n\n# Two\n\n- [One](https://example.test/#one)";
        let file = read_imported_file(input, "Fallback", &NoResolver).unwrap();
        assert_eq!(file.title, "Title");
        assert_eq!(
            markdown::serialize(&file.doc, &NoNamer),
            "<!-- toc -->\n\n# One\n\n# Two\n\n- [One](https://example.test/#one)\n"
        );
    }
}
