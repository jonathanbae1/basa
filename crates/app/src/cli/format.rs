//! Presentation only: rendering a list does not change the underlying reply or exit code.

use std::borrow::Cow;

use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::door::{
    replies::Failure,
    table::{CliTable, Kind, tool_for_command},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Format {
    #[default]
    Json,
    Table,
    Markdown,
}

/// Take the output format without taking `page read --format blocks|markdown|tree` or a flag's
/// literal value (for example `--content --format`). The two kinds of format can be combined.
pub(super) fn extract(words: Vec<String>) -> Result<(Format, Vec<String>), Failure> {
    if !words.iter().any(|word| word == "--format") {
        return Ok((Format::Json, words));
    }
    let mut rest: Vec<String> = Vec::with_capacity(words.len());
    let mut format = None;
    let mut words = words.into_iter().peekable();
    while let Some(word) = words.next() {
        if word == "--format" {
            let next = match words.peek().map(String::as_str) {
                Some("json") => Some(Format::Json),
                Some("table") => Some(Format::Table),
                Some("md") => Some(Format::Markdown),
                _ if tool_flag(&rest, "format").is_some() => None,
                _ => {
                    return Err(Failure::bad_argument(
                        "format",
                        "--format takes json, table or md",
                    ));
                }
            };
            if let Some(next) = next {
                if format.replace(next).is_some() {
                    return Err(Failure::bad_argument(
                        "format",
                        "output --format was given twice",
                    ));
                }
                words.next();
                continue;
            }
        }
        let takes_value = word
            .strip_prefix("--")
            .is_some_and(|flag| tool_flag(&rest, flag) != Some(Kind::ReplyFlag));
        rest.push(word);
        if takes_value && let Some(value) = words.next() {
            rest.push(value);
        }
    }
    Ok((format.unwrap_or_default(), rest))
}

fn tool_flag(words: &[String], flag: &str) -> Option<Kind> {
    let [group, command, ..] = words else {
        return None;
    };
    tool_for_command(group, command)?
        .signature
        .args
        .iter()
        .find(|arg| arg.flag.unwrap_or(arg.name) == flag)
        .map(|arg| arg.kind)
}

impl Format {
    pub(super) fn render(self, reply: &Value, table: CliTable) -> Option<String> {
        if self == Self::Json {
            return None;
        }
        let rows = reply.get(table.rows)?.as_array()?;
        let markdown = self == Self::Markdown;
        let cells: Vec<_> = rows
            .iter()
            .flat_map(|row| {
                table.columns.iter().map(move |column| {
                    let value = column.split('.').try_fold(row, |v, key| v.get(key));
                    cell(value, markdown)
                })
            })
            .collect();
        let mut widths: Vec<_> = table.columns.iter().map(|column| column.width()).collect();
        if markdown {
            for width in &mut widths {
                *width = (*width).max(3);
            }
        }
        let width = widths.len();
        for (i, cell) in cells.iter().enumerate() {
            widths[i % width] = widths[i % width].max(cell.width());
        }
        let mut out = String::new();
        line(&mut out, table.columns.iter().copied(), &widths, markdown);
        line(
            &mut out,
            widths.iter().map(|n| "-".repeat(*n)),
            &widths,
            markdown,
        );
        for row in cells.chunks_exact(width) {
            line(&mut out, row.iter().map(Cow::as_ref), &widths, markdown);
        }
        Some(out)
    }
}

fn line(
    out: &mut String,
    cells: impl IntoIterator<Item = impl AsRef<str>>,
    widths: &[usize],
    md: bool,
) {
    if md {
        out.push_str("| ");
    }
    for (i, (cell, width)) in cells.into_iter().zip(widths).enumerate() {
        let cell = cell.as_ref();
        let last = i + 1 == widths.len();
        out.push_str(cell);
        if md || !last {
            out.extend(std::iter::repeat_n(' ', width - cell.width()));
            out.push_str(if md {
                if last { " |" } else { " | " }
            } else {
                "  "
            });
        }
    }
    out.push('\n');
}

fn cell(value: Option<&Value>, md: bool) -> Cow<'_, str> {
    let raw = match value {
        None | Some(Value::Null) => return Cow::Borrowed(""),
        Some(Value::String(s)) => Cow::Borrowed(s.as_str()),
        Some(value) => Cow::Owned(value.to_string()),
    };
    if !raw
        .chars()
        .any(|c| c.is_control() || md && matches!(c, '|' | '\\' | '<' | '>' | '&'))
    {
        return raw;
    }
    let mut text = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '|' if md => text.push_str("\\|"),
            '\\' if md => text.push_str("\\\\"),
            '<' if md => text.push_str("&lt;"),
            '>' if md => text.push_str("&gt;"),
            '&' if md => text.push_str("&amp;"),
            '\r' | '\n' | '\t' => text.push(' '),
            c if c.is_control() => text.extend(c.escape_default()),
            c => text.push(c),
        }
    }
    Cow::Owned(text)
}
