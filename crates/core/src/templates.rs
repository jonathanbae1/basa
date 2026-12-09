use crate::{
    daily::{DAY_MS, Date, MONTHS, WEEKDAYS},
    frontmatter::{split_frontmatter, split_frontmatter_bytes},
    frontmatter_patch::patch_frontmatter,
    model::{DocNode, PageKind, PageMeta, WorkspaceState},
    tree::{children_of, live_pages},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt::Write;

pub const TEMPLATES_TITLE: &str = "Templates";
pub const DAILY_TEMPLATE_TITLE: &str = "Daily note";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateTime {
    pub date: Date,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateValues {
    pub title: String,
    pub date: DateTime,
}

pub fn find_templates_page(state: &WorkspaceState) -> Option<&PageMeta> {
    live_pages(&state.pages)
        .into_iter()
        .find(|p| p.parent_id.is_none() && p.kind == PageKind::Templates)
}

pub fn list_templates(state: &WorkspaceState) -> Vec<&PageMeta> {
    find_templates_page(state).map_or_else(Vec::new, |root| {
        children_of(&state.pages, Some(&root.id), false)
    })
}

pub fn daily_template(state: &WorkspaceState) -> Option<&PageMeta> {
    list_templates(state)
        .into_iter()
        .find(|p| p.display_title().eq_ignore_ascii_case(DAILY_TEMPLATE_TITLE))
}

pub fn format_date(date: DateTime, mut format: &str) -> String {
    let mut result = String::new();
    let DateTime {
        date,
        hour,
        minute,
        second,
    } = date;
    let Date { year, month, day } = date;
    let tokens = [
        "YYYY", "YY", "MMMM", "MMM", "MM", "M", "dddd", "ddd", "DD", "D", "HH", "H", "mm", "ss",
    ];
    while !format.is_empty() {
        if let Some((literal, rest)) = format.strip_prefix('[').and_then(|s| s.split_once(']')) {
            result.push_str(literal);
            format = rest;
        } else if let Some(token) = tokens
            .iter()
            .copied()
            .find(|token| format.starts_with(token))
        {
            match token {
                "YYYY" => write!(result, "{year:04}"),
                "YY" => write!(result, "{:02}", year.rem_euclid(100)),
                "MMMM" => result.write_str(MONTHS[(month - 1) as usize]),
                "MMM" => result.write_str(&MONTHS[(month - 1) as usize][..3]),
                "MM" => write!(result, "{month:02}"),
                "M" => write!(result, "{month}"),
                "dddd" => result.write_str(WEEKDAYS[date.weekday()]),
                "ddd" => result.write_str(&WEEKDAYS[date.weekday()][..3]),
                "DD" => write!(result, "{day:02}"),
                "D" => write!(result, "{day}"),
                "HH" => write!(result, "{hour:02}"),
                "H" => write!(result, "{hour}"),
                "mm" => write!(result, "{minute:02}"),
                "ss" => write!(result, "{second:02}"),
                _ => unreachable!(),
            }
            .unwrap();
            format = &format[token.len()..];
        } else {
            let c = format.chars().next().unwrap();
            result.push(c);
            format = &format[c.len_utf8()..];
        }
    }
    result
}

enum Placeholder<'a> {
    Title,
    Date(&'a str),
}

fn placeholders(text: &str) -> impl Iterator<Item = (usize, usize, Placeholder<'_>)> {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        while let Some(offset) = text[cursor..].find("{{") {
            let start = cursor + offset;
            let after = &text[start + 2..];
            let end = start + 2 + after.find("}}")?;
            cursor = end + 2;
            let inside = &text[start + 2..end];
            if inside.contains(['{', '}'])
                || text[cursor..].starts_with('}')
                || text[..start].ends_with('{')
            {
                continue;
            }
            let (key, format) = inside.split_once(':').unwrap_or((inside, ""));
            let (key, format) = (key.trim(), format.trim());
            let token = if key.eq_ignore_ascii_case("title") {
                Placeholder::Title
            } else if key.eq_ignore_ascii_case("date") {
                Placeholder::Date(if format.is_empty() {
                    "YYYY-MM-DD"
                } else {
                    format
                })
            } else if key.eq_ignore_ascii_case("time") {
                Placeholder::Date(if format.is_empty() { "HH:mm" } else { format })
            } else {
                continue;
            };
            return Some((start, cursor, token));
        }
        None
    })
}

pub fn has_placeholder(text: &str) -> bool {
    placeholders(text).next().is_some()
}

fn render(text: &str, values: &TemplateValues) -> Option<String> {
    let mut matches = placeholders(text).peekable();
    matches.peek()?;
    let mut result = String::new();
    let mut cursor = 0;
    for (start, end, placeholder) in matches {
        result.push_str(&text[cursor..start]);
        match placeholder {
            Placeholder::Title => result.push_str(&values.title),
            Placeholder::Date(pattern) => result.push_str(&format_date(values.date, pattern)),
        }
        cursor = end;
    }
    result.push_str(&text[cursor..]);
    Some(result)
}

pub fn fill_template(text: &str, values: &TemplateValues) -> String {
    render(text, values).unwrap_or_else(|| text.to_owned())
}

pub fn apply_template(doc: &DocNode, values: &TemplateValues) -> DocNode {
    fn fill(node: &mut DocNode, values: &TemplateValues) {
        if let Some(text) = node.text.as_mut()
            && let Some(replacement) = render(text, values)
        {
            *text = replacement;
        }
        if let Some(attrs) = node.attrs.as_mut() {
            for key in ["title", "text", "latex"] {
                if let Some(Value::String(text)) = attrs.get_mut(key)
                    && let Some(replacement) = render(text, values)
                {
                    *text = replacement;
                }
            }
        }
        for child in node.content.iter_mut().flatten() {
            fill(child, values);
        }
    }
    let mut doc = doc.clone();
    fill(&mut doc, values);
    doc
}

pub fn local_date_time(now: f64, offset_minutes: i32) -> DateTime {
    let instant = now + f64::from(offset_minutes) * 60_000.0;
    let seconds = (instant.rem_euclid(DAY_MS) / 1000.0).floor() as u32;
    DateTime {
        date: Date::from_days((instant / DAY_MS).floor() as i64),
        hour: seconds / 3600,
        minute: seconds / 60 % 60,
        second: seconds % 60,
    }
}

fn fill_value(value: &mut Value, values: &TemplateValues) -> bool {
    match value {
        Value::String(text) => render(text, values)
            .filter(|new| new != text)
            .is_some_and(|new| {
                *text = new;
                true
            }),
        Value::Array(items) => fill_items(items.iter_mut(), values),
        Value::Object(items) => fill_items(items.values_mut(), values),
        _ => false,
    }
}

fn fill_items<'a>(items: impl Iterator<Item = &'a mut Value>, values: &TemplateValues) -> bool {
    let mut changed = false;
    for item in items {
        changed |= fill_value(item, values);
    }
    changed
}

pub fn fill_bytes(bytes: &[u8], values: &TemplateValues) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return bytes.to_vec();
    };
    if !has_placeholder(text) {
        return bytes.to_vec();
    }
    let source = split_frontmatter(text);
    if source.error.is_some() {
        return bytes.to_vec();
    }
    let changes: Map<_, _> = source
        .data
        .into_iter()
        .flatten()
        .filter_map(|(key, mut value)| fill_value(&mut value, values).then_some((key, value)))
        .collect();
    let mut output = if changes.is_empty() {
        bytes.to_vec()
    } else {
        patch_frontmatter(bytes, &changes).bytes
    };
    if let Some(body) = render(&source.body, values) {
        let start = split_frontmatter_bytes(&output).map_or_else(
            || {
                if output.starts_with(b"\xef\xbb\xbf") {
                    3
                } else {
                    0
                }
            },
            |span| span.end,
        );
        output.truncate(start);
        output.extend_from_slice(body.as_bytes());
    }
    output
}
