//! Draft Markdown for both workspace pages and database templates.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{
    markdown::serialize::escape_text,
    vault_paths::{basename, dirname, encode_path_for_url, relative_path},
};

use super::notion_md::has_icon;
use super::notion_meta::{array, id, text};

pub(super) fn title(block: &Value) -> String {
    let name = text(&block["properties"]["title"]);
    if name.trim().is_empty() {
        "Untitled".into()
    } else {
        name
    }
}

pub(super) fn children(block: &Value) -> impl Iterator<Item = String> + '_ {
    array(&block["content"]).iter().filter_map(id)
}

pub(super) fn relations(value: &Value) -> impl Iterator<Item = String> + '_ {
    annotations(value, "p").filter_map(id)
}

pub(super) fn annotations<'a>(
    value: &'a Value,
    kind: &'a str,
) -> impl Iterator<Item = &'a Value> + 'a {
    array(value)
        .iter()
        .flat_map(|s| array(&s[1]))
        .filter(move |m| m[0] == kind)
        .map(|m| &m[1])
}

pub(super) fn date_days(value: &Value) -> Option<String> {
    let start = value["start_date"].as_str()?.get(..10)?;
    if !crate::load::is_valid_date(start) {
        return None;
    }
    if let Some(end) = value["end_date"]
        .as_str()
        .and_then(|s| s.get(..10))
        .filter(|s| crate::load::is_valid_date(s))
    {
        Some(format!("{start}/{end}"))
    } else {
        Some(start.into())
    }
}

pub(super) fn notion_link(id: &str) -> String {
    format!("https://www.notion.so/{id}")
}

fn link(label: &str, dest: &str) -> String {
    format!(
        "[{label}]({})",
        dest.replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
    )
}

fn tick_fence(s: &str, least: usize) -> String {
    let longest = s
        .as_bytes()
        .split(|&b| b != b'`')
        .map(<[u8]>::len)
        .max()
        .unwrap_or(0);
    "`".repeat(least.max(longest + 1))
}

pub(super) struct Draft<'a> {
    pub blocks: &'a Map<String, Value>,
    pub pages: &'a BTreeMap<String, (String, String)>,
    pub files: &'a BTreeMap<String, String>,
    pub from: &'a str,
    pub unsupported: BTreeMap<String, usize>,
    pub count: usize,
    active: BTreeSet<String>,
}

impl<'a> Draft<'a> {
    pub fn new(
        blocks: &'a Map<String, Value>,
        pages: &'a BTreeMap<String, (String, String)>,
        files: &'a BTreeMap<String, String>,
        from: &'a str,
    ) -> Self {
        Self {
            blocks,
            pages,
            files,
            from,
            unsupported: BTreeMap::new(),
            count: 0,
            active: BTreeSet::new(),
        }
    }

    fn local(&self, path: &str) -> String {
        encode_path_for_url(&relative_path(dirname(self.from), path))
    }

    fn page_link(&self, hex: &str, fallback: &str) -> String {
        self.pages.get(hex).map_or_else(
            || link(fallback, &notion_link(hex)),
            |(path, label)| link(&escape_text(label), &self.local(path)),
        )
    }

    fn rich(&self, value: &Value) -> String {
        let mut result = String::new();
        for segment in array(value) {
            let Some(raw) = segment[0].as_str() else {
                continue;
            };
            let mut word = escape_text(raw);
            for mark in array(&segment[1]) {
                word = match mark[0].as_str().unwrap_or_default() {
                    "b" => format!("**{word}**"),
                    "i" => format!("*{word}*"),
                    "_" => format!("<u>{word}</u>"),
                    "s" => format!("~~{word}~~"),
                    "c" => {
                        let fence = tick_fence(raw, 1);
                        let pad = if raw.contains('`') { " " } else { "" };
                        format!("{fence}{pad}{raw}{pad}{fence}")
                    }
                    "a" => {
                        let href = mark[1].as_str().unwrap_or_default();
                        if href.starts_with('/')
                            && let Some(id) =
                                super::notion_meta::hex_id(href.trim_start_matches('/'))
                        {
                            self.pages.get(&id).map_or_else(
                                || link(&word, &notion_link(&id)),
                                |(path, _)| link(&word, &self.local(path)),
                            )
                        } else if let Some((path, _)) = href
                            .split(['/', '#', '?'])
                            .filter_map(super::notion_meta::hex_id)
                            .find_map(|id| self.pages.get(&id))
                        {
                            link(&word, &self.local(path))
                        } else {
                            link(&word, href)
                        }
                    }
                    "p" => id(&mark[1]).map_or(word, |id| self.page_link(&id, "Notion page")),
                    "d" => date_days(&mark[1]).unwrap_or(word),
                    _ => word,
                };
            }
            result.push_str(&word);
        }
        result
    }

    pub fn body(&mut self, root: &Value) -> String {
        let mut out = String::new();
        let mut last_list = "";
        for key in children(root) {
            let kind = self
                .blocks
                .get(&key)
                .and_then(|b| b["type"].as_str())
                .unwrap_or_default();
            let list = match kind {
                "bulleted_list" | "numbered_list" | "to_do" => kind,
                _ => "",
            };
            let rendered = self.render(&key);
            if rendered.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(if !list.is_empty() && last_list == list {
                    "\n"
                } else {
                    "\n\n"
                });
            }
            out.push_str(&rendered);
            last_list = list;
        }
        out
    }

    fn render(&mut self, key: &str) -> String {
        let Some(b) = self.blocks.get(key) else {
            *self.unsupported.entry("missing block".into()).or_default() += 1;
            return String::new();
        };
        if b["alive"] == false || !self.active.insert(key.into()) {
            return String::new();
        }
        if !matches!(b["type"].as_str(), Some("page" | "column" | "column_list")) {
            self.count += 1;
        }
        let output = self.render_block(key, b);
        self.active.remove(key);
        output
    }

    fn render_block(&mut self, key: &str, b: &Value) -> String {
        let props = &b["properties"];
        let format = &b["format"];
        let kind = b["type"].as_str().unwrap_or_default();
        if matches!(kind, "page" | "collection_view" | "collection_view_page") {
            let fallback = if kind == "page" {
                title(b)
            } else {
                "Database".into()
            };
            return self.page_link(key, &escape_text(&fallback));
        }
        if kind == "table" {
            let keys: Vec<_> = array(&format["table_block_column_order"])
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let mut rows: Vec<_> = children(b)
                .filter_map(|c| self.blocks.get(&c))
                .map(|row| {
                    keys.iter()
                        .map(|k| {
                            self.rich(&row["properties"][*k])
                                .replace('|', "\\|")
                                .replace('\n', "<br>")
                        })
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .collect();
            if rows.is_empty() {
                return String::new();
            }
            rows.insert(1, vec!["---"; keys.len()].join(" | "));
            return rows
                .into_iter()
                .map(|r| format!("| {r} |"))
                .collect::<Vec<_>>()
                .join("\n");
        }
        let label = self.rich(&props["title"]);
        let body = self.body(b);
        let append = |top: &str| match (top.is_empty(), body.is_empty()) {
            (_, true) => top.into(),
            (true, false) => body.clone(),
            (false, false) => format!("{top}\n\n{body}"),
        };
        match kind {
            "text" => append(&label),
            "header" | "sub_header" | "sub_sub_header" | "header_4" => {
                let level = match kind {
                    "header" => 1,
                    "sub_header" => 2,
                    "sub_sub_header" => 3,
                    _ => 4,
                };
                if body.is_empty() {
                    format!("{} {label}", "#".repeat(level))
                } else {
                    format!(
                        "<details>\n<summary><h{level}>{label}</h{level}></summary>\n\n{body}\n\n</details>"
                    )
                }
            }
            "bulleted_list" | "numbered_list" | "to_do" => {
                let prefix = match kind {
                    "numbered_list" => "1. ",
                    "to_do" if text(&props["checked"]) == "Yes" => "- [x] ",
                    "to_do" => "- [ ] ",
                    _ => "- ",
                };
                let mut out = format!("{prefix}{label}");
                if !body.is_empty() {
                    if !body.starts_with("- ") && !body.starts_with("1. ") {
                        out.push('\n');
                    }
                    for line in body.split('\n') {
                        out.push('\n');
                        if !line.is_empty() {
                            out.push_str("    ");
                            out.push_str(line);
                        }
                    }
                }
                out
            }
            "toggle" => format!("<details>\n<summary>{label}</summary>\n\n{body}\n\n</details>"),
            "quote" => append(&label)
                .split('\n')
                .map(|l| {
                    if l.is_empty() {
                        ">".into()
                    } else {
                        format!("> {l}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            "callout" => {
                let icon = format["page_icon"]
                    .as_str()
                    .filter(|s| has_icon(s))
                    .unwrap_or_default();
                let payload = append(&label);
                if icon.is_empty() {
                    format!("<aside>\n{payload}\n\n</aside>")
                } else {
                    format!("<aside>\n{icon}\n\n{payload}\n\n</aside>")
                }
            }
            "divider" => "---".into(),
            "code" => {
                let source = text(&props["title"]);
                let lang = text(&props["language"]).to_ascii_lowercase();
                let fence = tick_fence(&source, 3);
                format!("{fence}{lang}\n{source}\n{fence}")
            }
            "column_list" => format!(
                "<div data-columns>\n{}\n</div>",
                body.replace("</div>\n\n<div", "</div>\n<div")
            ),
            "column" => format!("<div data-column>\n\n{body}\n\n</div>"),
            "image" | "file" | "pdf" | "audio" | "video" | "embed" | "bookmark" => {
                let mut source = if kind == "bookmark" {
                    text(&props["link"])
                } else {
                    text(&props["source"])
                };
                if source.is_empty() {
                    source = format["display_source"].as_str().unwrap_or_default().into();
                }
                if source.is_empty() {
                    return append(&label);
                }
                let caption = self.rich(&props["caption"]);
                let fallback = if kind == "image" {
                    ""
                } else {
                    basename(&source)
                };
                let display = if kind != "bookmark" && !caption.is_empty() {
                    &caption
                } else if !label.is_empty() {
                    &label
                } else {
                    fallback
                };
                let local = self.files.get(key).map(|path| self.local(path));
                let md = link(display, local.as_deref().unwrap_or(&source));
                if kind == "image" {
                    format!("!{md}")
                } else {
                    md
                }
            }
            _ => {
                *self
                    .unsupported
                    .entry(if kind.is_empty() { "unknown" } else { kind }.into())
                    .or_default() += 1;
                append(&label)
            }
        }
    }
}
