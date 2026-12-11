//! Inert HTML fragments for native page previews.
use crate::{
    anchors::anchor_slice,
    doc::{inline_text, readable_date},
    markdown::Namer,
    model::DocNode,
};
use std::{
    borrow::Cow,
    fmt::{self, Write},
};

pub struct RenderContext<'a> {
    pub namer: &'a dyn Namer,
    pub page_dir: &'a str,
    pub files_base: &'a str,
    pub anchor: Option<&'a str>,
}

#[derive(Debug)]
pub enum RenderError {
    AnchorNotFound { anchor: String },
    Internal { message: String },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AnchorNotFound { anchor } => write!(f, "no heading or block {anchor}"),
            Self::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}
impl std::error::Error for RenderError {}

pub fn doc_to_html(doc: &DocNode, ctx: &RenderContext<'_>) -> Result<String, RenderError> {
    let selected;
    let doc = if let Some(anchor) = ctx.anchor {
        selected = anchor_slice(doc, anchor).ok_or_else(|| RenderError::AnchorNotFound {
            anchor: anchor.into(),
        })?;
        &selected
    } else {
        if doc.kind != "doc" {
            return Ok(String::new());
        }
        doc
    };
    let mut out = String::new();
    Renderer {
        ctx,
        section: doc.children(),
    }
    .nodes(doc.children(), "\n", &mut out);
    Ok(out)
}

fn attr<'a>(node: &'a DocNode, name: &str) -> Option<&'a str> {
    node.attr(name)?.as_str()
}

fn escape(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '<', '>', '"']) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            write!(out, "%{byte:02X}").unwrap();
        }
    }
    out
}

fn local_path(dir: &str, path: &str) -> String {
    let mut parts = Vec::new();
    for part in dir.split('/').chain(path.split('/')) {
        match part {
            "" | "." => (),
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    encode(&parts.join("/"))
}

fn remote(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["http", "https", "mailto"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
    })
}

struct Renderer<'a> {
    ctx: &'a RenderContext<'a>,
    section: &'a [DocNode],
}

impl Renderer<'_> {
    fn nodes(&self, nodes: &[DocNode], sep: &str, out: &mut String) {
        let mut emitted = false;
        for node in nodes {
            let start = out.len();
            if emitted {
                out.push_str(sep);
            }
            let content_start = out.len();
            self.node(node, out);
            if out.len() == content_start {
                out.truncate(start);
            } else {
                emitted = true;
            }
        }
    }

    fn node(&self, n: &DocNode, out: &mut String) {
        let nodes = n.children();
        let val = |key| attr(n, key).unwrap_or_default();
        let container = |tag: &str, sep: &str, out: &mut String| {
            write!(out, "<{tag}>").unwrap();
            self.nodes(nodes, sep, out);
            write!(out, "</{tag}>").unwrap();
        };
        match n.kind.as_str() {
            "paragraph" => container("p", "", out),
            "heading" => {
                let level = n
                    .attr("level")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(1)
                    .clamp(1, 5)
                    + 1;
                write!(out, "<h{level}>").unwrap();
                self.nodes(nodes, "", out);
                write!(out, "</h{level}>").unwrap();
            }
            "text" => self.marked(n, n.marks.as_deref().unwrap_or_default(), out),
            "pageLink" => {
                let id = attr(n, "id").filter(|s| !s.is_empty());
                let current = if attr(n, "alias").is_none() {
                    id.and_then(|id| self.ctx.namer.title_of(id))
                } else {
                    None
                };
                let label = escape(
                    attr(n, "alias")
                        .or(current.as_deref())
                        .or(attr(n, "label"))
                        .unwrap_or_else(|| val("target")),
                );
                if let Some(id) = id {
                    write!(
                        out,
                        "<a class=\"page-link\" data-page-id=\"{}\" href=\"#/page/{}\">{label}</a>",
                        escape(id),
                        encode(id)
                    )
                    .unwrap();
                } else {
                    write!(out, "<span class=\"page-link missing\">{label}</span>").unwrap();
                }
            }
            "hardBreak" => out.push_str("<br>"),
            "htmlInline" => out.push_str(&escape(val("html"))),
            "footnoteRef" => write!(out, "[^{}]", escape(val("label"))).unwrap(),
            "inlineMath" => {
                write!(out, "<code class=\"math\">{}</code>", escape(val("latex"))).unwrap();
            }
            "blockMath" => write!(
                out,
                "<div class=\"math-block\"><pre>{}</pre></div>",
                escape(val("latex"))
            )
            .unwrap(),
            "dateMention" => {
                let date = val("date");
                write!(
                    out,
                    "<time class=\"date-mention\" datetime=\"{}\">{}</time>",
                    escape(date),
                    escape(&readable_date(date))
                )
                .unwrap();
            }
            "horizontalRule" => out.push_str("<hr>"),
            "blockquote" => container("blockquote", "\n", out),
            "bulletList" => container("ul", "\n", out),
            "listItem" => container("li", "\n", out),
            "orderedList" => {
                let start = n
                    .attr("start")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(1);
                write!(out, "<ol start=\"{start}\">").unwrap();
                self.nodes(nodes, "\n", out);
                out.push_str("</ol>");
            }
            "taskList" => {
                let class =
                    if n.attr("checklist").and_then(serde_json::Value::as_bool) == Some(true) {
                        "tasks checklist"
                    } else {
                        "tasks"
                    };
                write!(out, "<ul class=\"{class}\">").unwrap();
                self.nodes(nodes, "\n", out);
                out.push_str("</ul>");
            }
            "taskItem" => {
                let checked =
                    if n.attr("checked").and_then(serde_json::Value::as_bool) == Some(true) {
                        " checked"
                    } else {
                        ""
                    };
                write!(out, "<li><input type=\"checkbox\" disabled{checked}> ").unwrap();
                self.nodes(nodes, "\n", out);
                out.push_str("</li>");
            }
            "codeBlock" => {
                out.push_str("<pre><code");
                if let Some(lang) = attr(n, "language").filter(|s| !s.is_empty()) {
                    write!(out, " class=\"language-{}\"", escape(lang)).unwrap();
                }
                out.push('>');
                for text in nodes.iter().filter_map(|node| node.text.as_deref()) {
                    out.push_str(&escape(text));
                }
                out.push_str("</code></pre>");
            }
            "table" => {
                out.push_str("<div class=\"table\"><table>");
                self.nodes(nodes, "\n", out);
                out.push_str("</table></div>");
            }
            "tableRow" => container("tr", "\n", out),
            "tableHeader" | "tableCell" => {
                let tag = if n.kind == "tableHeader" { "th" } else { "td" };
                write!(out, "<{tag}>").unwrap();
                for (i, child) in nodes.iter().enumerate() {
                    if i != 0 {
                        out.push_str("<br>");
                    }
                    out.push_str(&escape(&inline_text(child)));
                }
                write!(out, "</{tag}>").unwrap();
            }
            "callout" => {
                write!(
                    out,
                    "<aside class=\"callout tone-{}\">",
                    escape(attr(n, "tone").unwrap_or("note"))
                )
                .unwrap();
                if !val("title").is_empty() {
                    write!(
                        out,
                        "<p class=\"callout-title\">{}</p>",
                        escape(val("title"))
                    )
                    .unwrap();
                }
                self.nodes(nodes, "\n", out);
                out.push_str("</aside>");
            }
            "details" => {
                out.push_str("<details><summary>");
                if let Some(summary) = nodes.first() {
                    out.push_str(&escape(&inline_text(summary)));
                }
                out.push_str("</summary>");
                self.nodes(nodes.get(1..).unwrap_or_default(), "\n", out);
                out.push_str("</details>");
            }
            "columns" => {
                write!(
                    out,
                    "<div class=\"columns\" style=\"--columns:{}\">",
                    nodes.len()
                )
                .unwrap();
                self.nodes(nodes, "\n", out);
                out.push_str("</div>");
            }
            "column" => {
                out.push_str("<div class=\"column\">");
                self.nodes(nodes, "\n", out);
                out.push_str("</div>");
            }
            "figure" => container("figure", "\n", out),
            "figcaption" => container("figcaption", "", out),
            "rawBlock" | "htmlEmbed" | "button" => {
                let raw = match n.kind.as_str() {
                    "rawBlock" => val("text"),
                    "htmlEmbed" => val("html"),
                    _ => "",
                };
                write!(out, "<pre class=\"raw\">{}</pre>", escape(raw)).unwrap();
            }
            "tableOfContents" => {
                let mut headings = self
                    .section
                    .iter()
                    .filter(|h| h.kind == "heading")
                    .peekable();
                if headings.peek().is_none() {
                    return;
                }
                out.push_str("<nav class=\"toc\">");
                for h in headings {
                    let level = h
                        .attr("level")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(1);
                    write!(
                        out,
                        "<p class=\"toc-{level}\">{}</p>",
                        escape(&inline_text(h))
                    )
                    .unwrap();
                }
                out.push_str("</nav>");
            }
            "image" => {
                let alt = val("alt");
                let src = val("src");
                let path = if let Some(id) = attr(n, "fileId") {
                    local_path("", id)
                } else if remote(src) {
                    write!(
                        out,
                        "<p><a href=\"{}\" rel=\"noopener noreferrer\">{}</a></p>",
                        escape(src),
                        escape(if alt.is_empty() { "Image" } else { alt })
                    )
                    .unwrap();
                    return;
                } else if src.is_empty()
                    || src.starts_with('/')
                    || src.split('/').next().is_some_and(|s| s.contains(':'))
                {
                    return;
                } else {
                    local_path(self.ctx.page_dir, src)
                };
                write!(
                    out,
                    "<figure><img src=\"{}{}\" alt=\"{}\" loading=\"lazy\"></figure>",
                    escape(self.ctx.files_base),
                    path,
                    escape(alt)
                )
                .unwrap();
            }
            "fileAttachment" => write!(
                out,
                "<p class=\"file\"><a href=\"{}{}\" download>{}</a></p>",
                escape(self.ctx.files_base),
                local_path("", val("fileId")),
                escape(attr(n, "name").unwrap_or("file"))
            )
            .unwrap(),
            _ => self.nodes(nodes, "", out),
        }
    }

    fn marked(&self, node: &DocNode, marks: &[crate::model::DocMark], out: &mut String) {
        let text = node.text.as_deref().unwrap_or_default();
        let tag = |kind: &str| match kind {
            "bold" => "strong",
            "italic" => "em",
            "underline" => "u",
            "strike" => "s",
            "code" => "code",
            "highlight" => "mark",
            _ => "",
        };
        let href = |mark: &crate::model::DocMark| -> Option<String> {
            let href = mark.attrs.as_ref()?.get("href")?.as_str()?;
            (mark.kind == "link" && remote(href)).then(|| escape(href).into_owned())
        };
        for mark in marks.iter().rev() {
            if let Some(href) = href(mark) {
                write!(out, "<a href=\"{href}\" rel=\"noopener noreferrer\">").unwrap();
            } else if !tag(&mark.kind).is_empty() {
                write!(out, "<{}>", tag(&mark.kind)).unwrap();
            }
        }
        out.push_str(&escape(text));
        for mark in marks {
            if href(mark).is_some() {
                out.push_str("</a>");
            } else if !tag(&mark.kind).is_empty() {
                write!(out, "</{}>", tag(&mark.kind)).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::NoNamer;
    use serde_json::json;

    #[test]
    fn anchored_preview_omits_other_sections_and_keeps_media_inert() {
        let doc = serde_json::from_value(json!({"type":"doc","content":[
            {"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"First &"}]},
            {"type":"tableOfContents"},
            {"type":"image","attrs":{"fileId":"../é#.png"}},
            {"type":"paragraph","content":[{"type":"text","text":"x<y","marks":[{"type":"link","attrs":{"href":"javascript:x"}}]}]},
            {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"Child"}]},
            {"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"Other"}]}
        ]})).unwrap();
        let mut ctx = RenderContext {
            namer: &NoNamer,
            page_dir: "Work",
            files_base: "basa://files/",
            anchor: Some("First &"),
        };
        assert_eq!(
            doc_to_html(&doc, &ctx).unwrap(),
            "<h2>First &amp;</h2>\n<nav class=\"toc\"><p class=\"toc-1\">First &amp;</p><p class=\"toc-2\">Child</p></nav>\n<figure><img src=\"basa://files/%C3%A9%23.png\" alt=\"\" loading=\"lazy\"></figure>\n<p>x&lt;y</p>\n<h3>Child</h3>"
        );
        ctx.anchor = Some("missing");
        assert_eq!(
            doc_to_html(&doc, &ctx).unwrap_err().to_string(),
            "no heading or block missing"
        );
    }

    #[test]
    fn a_checklist_is_marked_and_a_to_do_list_is_not() {
        let item = |text| {
            json!({"type":"taskItem","attrs":{"checked":false},"content":[
                {"type":"paragraph","content":[{"type":"text","text":text}]}]})
        };
        let doc = serde_json::from_value(json!({"type":"doc","content":[
            {"type":"taskList","content":[item("Pay")]},
            {"type":"taskList","attrs":{"checklist":true},"content":[item("Socks")]}
        ]}))
        .unwrap();
        let ctx = RenderContext {
            namer: &NoNamer,
            page_dir: "",
            files_base: "basa://files/",
            anchor: None,
        };
        let html = doc_to_html(&doc, &ctx).unwrap();
        assert!(html.starts_with("<ul class=\"tasks\">"), "{html}");
        assert!(html.contains("\n<ul class=\"tasks checklist\">"), "{html}");
    }
}
