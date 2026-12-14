//! TASK-4: splice only the source marker, never serialize the surrounding Markdown.

use crate::commands::invalid;
use crate::doc::{inline_text, walk};
use crate::frontmatter::split_frontmatter_bytes;
use crate::ops::Rejection;
use crate::tasks::{leading_time, parse, source_boxes, split_due};
use std::ops::Range;

fn unsupported() -> Rejection {
    invalid(
        "unsupported_task",
        "cannot safely locate the task marker in Markdown",
    )
}

fn paragraph(body: &str, index: usize) -> Result<String, Rejection> {
    let doc = parse(body.as_bytes()).map_err(|_| unsupported())?;
    let mut ordinal = 0;
    let mut text = None;
    walk(&doc, &mut |node, parent| {
        if node.kind == "taskItem" {
            if ordinal == index
                && parent.is_none_or(|p| {
                    p.attr("checklist").and_then(serde_json::Value::as_bool) != Some(true)
                })
            {
                text = node
                    .children()
                    .iter()
                    .find(|p| p.kind == "paragraph")
                    .map(inline_text);
            }
            ordinal += 1;
        }
        true
    });
    text.ok_or_else(|| invalid("invalid_index", "no to-do at this page index"))
}

fn marker(text: &str, date: &str, timed: bool) -> Option<Range<usize>> {
    for (start, _) in text.rmatch_indices('📅') {
        let rest = &text[start + '📅'.len_utf8()..];
        let rest = rest
            .strip_prefix('\u{fe0f}')
            .unwrap_or(rest)
            .trim_start_matches([' ', '\t']);
        if let Some(tail) = rest.strip_prefix(date)
            && tail.chars().next().is_none_or(char::is_whitespace)
        {
            let tail = if timed { leading_time(tail)?.1 } else { tail };
            return Some(start..text.len() - tail.len());
        }
    }
    None
}

fn insertion(line: &str) -> usize {
    let line = line.trim_end_matches([' ', '\t']);
    if let Some((prefix, id)) = line.rsplit_once('^')
        && prefix.ends_with([' ', '\t'])
        && crate::address::is_block_id(id)
    {
        return prefix.trim_end_matches([' ', '\t']).len();
    }
    line.len()
}

/// `None` clears all dates. Omit the time to preserve it; an empty time removes it.
pub fn set_due(
    bytes: &[u8],
    index: usize,
    due: Option<&str>,
    remind_at: Option<&str>,
) -> Result<Option<Vec<u8>>, Rejection> {
    let offset = split_frontmatter_bytes(bytes).map_or_else(
        || {
            if bytes.starts_with(b"\xef\xbb\xbf") {
                3
            } else {
                0
            }
        },
        |span| span.end,
    );
    let body = std::str::from_utf8(&bytes[offset..]).map_err(|_| unsupported())?;
    let mut text = paragraph(body, index)?;
    let current = split_due(&text);
    let time = due
        .and(remind_at.or(current.remind_at.as_deref()))
        .filter(|s| !s.is_empty());
    if let Some(date) = due
        && (date.len() != 10 || split_due(&format!("📅 {date}")).due.as_deref() != due)
    {
        return Err(invalid("invalid_due", "expected a real YYYY-MM-DD date"));
    }
    if time.is_some_and(|s| s.len() != 5 || leading_time(s).is_none())
        || (due.is_none() && remind_at.is_some_and(|s| !s.is_empty()))
    {
        return Err(invalid("invalid_time", "expected a date and local HH:MM"));
    }
    if current.due.as_deref() == due && current.remind_at.as_deref() == time {
        return Ok(None);
    }
    let mut replacement = due.map(|d| format!("📅 {d}")).unwrap_or_default();
    if let Some(time) = time {
        replacement.push(' ');
        replacement.push_str(time);
    }
    let boxes = source_boxes(body.as_bytes());
    let mut output = String::with_capacity(bytes.len() + replacement.len() + 1);
    output.push_str(std::str::from_utf8(bytes).map_err(|_| unsupported())?);
    // A physical box may be a lookalike (e.g. HTML). Verify each splice against the
    // requested semantic paragraph before accepting it, even for identical siblings.
    let pivot = index.min(boxes.len());
    if current.due.is_none() {
        let add = format!(" {replacement}");
        for checkbox in boxes[pivot..]
            .iter()
            .take(17)
            .chain(boxes[..pivot].iter().rev().take(16))
        {
            let line = body[checkbox.end..].split(['\r', '\n']).next().unwrap();
            let at = offset + checkbox.end + insertion(line);
            output.insert_str(at, &add);
            if let Ok(updated) = paragraph(&output[offset..], index) {
                let after = split_due(&updated);
                if after.due.as_deref() == due && after.remind_at.as_deref() == time {
                    return Ok(Some(output.into_bytes()));
                }
            }
            output.replace_range(at..at + add.len(), "");
        }
        return Err(unsupported());
    }

    let start = boxes.get(pivot).ok_or_else(unsupported)?.end + offset;
    let mut selected = &current;
    let mut next;
    while let Some(date) = &selected.due {
        let mut span = marker(&text, date, selected.remind_at.is_some()).ok_or_else(unsupported)?;
        // Remove the separator we would have inserted, not a trailing hard break.
        if due.is_none() {
            if text[..span.start].ends_with(' ') {
                span.start -= 1;
            } else if span.start == 0 && text[span.end..].starts_with(' ') {
                span.end += 1;
            }
        }
        let needle = &text[span.clone()];
        let mut expected = text.clone();
        expected.replace_range(span, &replacement);
        let mut cursor = start;
        let mut matched = None;
        for _ in 0..32 {
            let at = cursor + output[cursor..].find(needle).ok_or_else(unsupported)?;
            output.replace_range(at..at + needle.len(), &replacement);
            if let Ok(updated) = paragraph(&output[offset..], index)
                && updated.trim() == expected.trim()
            {
                matched = Some(updated);
                break;
            }
            output.replace_range(at..at + replacement.len(), needle);
            cursor = at + needle.len();
        }
        text = matched.ok_or_else(unsupported)?;
        next = split_due(&text);
        selected = &next;
        if due.is_some() {
            if selected.due.as_deref() != due || selected.remind_at.as_deref() != time {
                return Err(unsupported());
            }
            break;
        }
        // Clearing must also remove every older valid marker that becomes selected.
    }
    Ok(Some(output.into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reschedule_preserves_source_and_clear_removes_every_valid_marker() {
        let source = "---\r\nid: p\r\n---\r\n+ [ ] skip\r\n\r\n- [/] 한글 📅2026-01-01 then 📅️\t2026-02-02 10:15 #tag ^id\r\n";
        assert!(set_due(source.as_bytes(), 0, None, None).is_err());
        let edited = set_due(source.as_bytes(), 1, Some("2028-02-29"), None)
            .unwrap()
            .unwrap();
        assert_eq!(
            edited,
            source.replace("📅️\t2026-02-02", "📅 2028-02-29").as_bytes()
        );
        let cleared = set_due(&edited, 1, None, None).unwrap().unwrap();
        assert_eq!(
            cleared,
            "---\r\nid: p\r\n---\r\n+ [ ] skip\r\n\r\n- [/] 한글 then #tag ^id\r\n".as_bytes()
        );
    }

    #[test]
    fn inserts_before_an_id_and_validates_date_and_time() {
        let source = b"- [ ] one ^id\n";
        let edited = set_due(source, 0, Some("2026-05-01"), Some("09:30"))
            .unwrap()
            .unwrap();
        assert_eq!(edited, "- [ ] one 📅 2026-05-01 09:30 ^id\n".as_bytes());
        assert!(set_due(source, 0, Some("2026-02-29"), None).is_err());
        assert!(set_due(source, 0, Some("2026-05-01"), Some("24:00")).is_err());
    }
}
