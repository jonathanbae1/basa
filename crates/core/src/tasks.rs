use crate::{
    daily::{Date, date_key, date_parts},
    doc::{inline_text, walk},
    envelope::MAX_PAGE_BYTES,
    frontmatter::split_frontmatter_bytes,
    markdown::{self, Limits, NoResolver},
    model::{DocNode, PageKind, WorkspaceState},
    page_file::is_js_space,
    tags::inline_tags,
    tree::{Pages, active_pages, ancestry},
    when::parse_when,
};
use regex::Regex;
use serde_json::Value;
use std::{collections::HashSet, ops::Range, sync::LazyLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRef {
    pub page_id: String,
    pub index: usize,
    pub text: String,
    pub checked: bool,
    pub due: Option<String>,
    /// The `HH:MM` local time written after the date, when there is one (FORMAT TASK-1).
    pub remind_at: Option<String>,
    /// The `#tags` written in the task's own first paragraph, in order of appearance. Tags that differ only in case
    /// collapse, keeping the first spelling.
    pub own_tags: Vec<String>,
    /// The page's `tags:` property, which `tasks_in_doc` leaves empty and `collect_tasks` fills in. Duplicates that
    /// differ only in case collapse, keeping the first spelling.
    pub page_tags: Vec<String>,
}

impl TaskRef {
    /// The task's own tags, then the page's tags the task does not already carry (FORMAT TASK-5): the list agents
    /// read as the task's `tags`. A shell that counts or groups tasks by tag uses `own_tags` and `page_tags` apart, so
    /// that a page with several tags does not list each of its tasks once per tag.
    pub fn tags(&self) -> Vec<String> {
        let mut seen: HashSet<String> =
            self.own_tags.iter().map(|tag| tag.to_lowercase()).collect();
        let mut tags = self.own_tags.clone();
        tags.extend(
            self.page_tags
                .iter()
                .filter(|tag| seen.insert(tag.to_lowercase()))
                .cloned(),
        );
        tags
    }
}

/// A task paragraph's text read for its due marker (FORMAT TASK-1 to TASK-3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueSplit {
    /// The text without the selected marker, its date and its time.
    pub text: String,
    /// The selected marker's date, `YYYY-MM-DD`.
    pub due: Option<String>,
    /// The selected marker's time, `HH:MM`, local time.
    pub remind_at: Option<String>,
}

/// The `HH:MM` that opens `rest` after optional spaces or tabs, when white space or the end follows it.
pub(crate) fn leading_time(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.trim_start_matches([' ', '\t']);
    let (time, tail) = rest.split_at_checked(5)?;
    let b = time.as_bytes();
    let digit = |i: usize| b[i].is_ascii_digit().then(|| b[i] - b'0');
    let (h, m) = (digit(0)? * 10 + digit(1)?, digit(3)? * 10 + digit(4)?);
    (b[2] == b':' && h < 24 && m < 60 && tail.chars().next().is_none_or(char::is_whitespace))
        .then_some((time, tail))
}

fn due_date(key: &str) -> Option<Date> {
    date_parts(key).filter(|d| d.year != 0 && Date::from_days(d.days()) == *d)
}

/// A quick-entry date at either end of a title, relative to the caller's local day.
/// A date alone returns an empty title for the date picker. Next week starts on Monday.
pub fn quick_due(input: &str, today: &str) -> Option<(String, String, Option<String>)> {
    static WHEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:^|\s)(today|오늘|tomorrow|내일|next\s+week|(?:다음|이번|지난)\s*주(?:\s*[일월화수목금토](?:요일)?)?|next\s+(?:monday|tuesday|wednesday|thursday|friday|saturday|sunday|mon|tue|wed|thu|fri|sat|sun)|(?:monday|tuesday|wednesday|thursday|friday|saturday|sunday|mon|tue|wed|thu|fri|sat|sun)|[일월화수목금토]요일|[0-9]{4}-[0-9]{2}-[0-9]{2})",
            r"(?:\s+(?:at\s+)?(?:(오전|오후)\s*)?([0-9]{1,2})",
            r"(?::([0-9]{2})(?:\s*([ap]m))?|\s*([ap]m)|시(?:\s*([0-9]{1,2})분)?))?",
            r"(?:\s|$)"
        ))
        .unwrap()
    });
    let today = due_date(today)?;
    let input = input.trim();
    for parts in WHEN.captures_iter(input) {
        let span = parts.get(0)?;
        let title = if span.start() == 0 {
            input[span.end()..].trim_start()
        } else if span.end() == input.len() {
            input[..span.start()].trim_end()
        } else {
            continue;
        };
        let date = *parse_when(&parts[1], today).first()?;
        let time = if let Some(hour) = parts.get(3) {
            let mut hour: u8 = hour.as_str().parse().ok()?;
            let minute: u8 = parts
                .get(4)
                .or_else(|| parts.get(7))
                .map_or("0", |m| m.as_str())
                .parse()
                .ok()?;
            let suffix = parts.get(5).or_else(|| parts.get(6));
            if parts.get(2).is_some() && suffix.is_some() {
                return None;
            }
            if let Some(period) = parts.get(2).or(suffix) {
                if !(1..=12).contains(&hour) {
                    return None;
                }
                let pm = period.as_str() == "오후" || period.as_str().eq_ignore_ascii_case("pm");
                hour = hour % 12 + if pm { 12 } else { 0 };
            }
            if hour >= 24 || minute >= 60 {
                return None;
            }
            Some(format!("{hour:02}:{minute:02}"))
        } else {
            None
        };
        return Some((title.to_owned(), date_key(date), time));
    }
    None
}

pub fn split_due(text: &str) -> DueSplit {
    for (start, _) in text.rmatch_indices('📅') {
        let rest = &text[start + '📅'.len_utf8()..];
        let date = rest
            .strip_prefix('\u{fe0f}')
            .unwrap_or(rest)
            .trim_start_matches([' ', '\t']);
        let Some((key, tail)) = date.split_at_checked(10) else {
            continue;
        };
        if due_date(key).is_none() || tail.chars().next().is_some_and(|c| !c.is_whitespace()) {
            continue;
        }
        let (remind_at, tail) = match leading_time(tail) {
            Some((time, tail)) => (Some(time.to_owned()), tail),
            None => (None, tail),
        };
        let (left, right) = (text[..start].trim(), tail.trim());
        let display = if left.is_empty() {
            right.to_owned()
        } else if right.is_empty() {
            left.to_owned()
        } else {
            format!("{left} {right}")
        };
        return DueSplit {
            text: display,
            due: Some(key.to_owned()),
            remind_at,
        };
    }
    DueSplit {
        text: text.to_owned(),
        due: None,
        remind_at: None,
    }
}

fn is_checked(task: &DocNode) -> bool {
    task.attr("checked").and_then(Value::as_bool) == Some(true)
}

/// Every to-do of the page, in document order. `index` counts every checkbox item, checklist items included
/// (FORMAT TASK-7), because `set_task_checked` and the agents' item paths count them that way; checklist items are
/// skipped without renumbering the rest.
pub fn tasks_in_doc(page_id: &str, doc: &DocNode) -> Vec<TaskRef> {
    let mut tasks = Vec::new();
    let mut index = 0;
    walk(doc, &mut |node, parent| {
        if node.kind == "taskItem" {
            let item = index;
            index += 1;
            if parent
                .is_some_and(|list| list.attr("checklist").and_then(Value::as_bool) == Some(true))
            {
                return true;
            }
            let para = node.children().iter().find(|p| p.kind == "paragraph");
            let DueSplit {
                text,
                due,
                remind_at,
            } = split_due(&para.map(inline_text).unwrap_or_default());
            tasks.push(TaskRef {
                page_id: page_id.to_owned(),
                index: item,
                text,
                due,
                remind_at,
                checked: is_checked(node),
                own_tags: first_spellings(inline_tags(para)),
                page_tags: Vec::new(),
            });
        }
        true
    });
    tasks
}

pub fn tasks_hidden(pages: &Pages, id: &str) -> bool {
    ancestry(pages, id).any(|p| p.hide_tasks)
}

pub fn collect_tasks(state: &WorkspaceState) -> Vec<TaskRef> {
    collect(state, false)
}

/// TASK-8: hiding a page from Tasks does not turn off its reminders.
pub fn collect_reminders(state: &WorkspaceState) -> Vec<TaskRef> {
    collect(state, true)
}

fn collect(state: &WorkspaceState, reminders: bool) -> Vec<TaskRef> {
    let mut result = Vec::new();
    for page in active_pages(&state.pages) {
        if ancestry(&state.pages, &page.id)
            .any(|p| p.kind == PageKind::Templates || (!reminders && p.hide_tasks))
        {
            continue;
        }
        let Some(doc) = state.docs.get(&page.id) else {
            continue;
        };
        let page_tags = first_spellings(page.tags.clone());
        for mut task in tasks_in_doc(&page.id, doc) {
            if reminders {
                if task.checked || task.remind_at.is_none() {
                    continue;
                }
            } else if task.text.trim().is_empty() {
                continue;
            }
            task.page_tags.clone_from(&page_tags);
            result.push(task);
        }
    }
    result
}

/// `tags` without the ones that repeat an earlier tag in another case, in order.
pub fn first_spellings(mut tags: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    tags.retain(|tag| seen.insert(tag.to_lowercase()));
    tags
}

fn edit_task(doc: &mut DocNode, mut index: usize, checked: bool, source_edit: bool) -> bool {
    fn visit(node: &mut DocNode, index: &mut usize, checked: bool, source_edit: bool) -> bool {
        if node.kind == "taskItem" {
            if *index == 0 {
                let attrs = node.attrs.get_or_insert_with(Default::default);
                attrs.insert("checked".into(), Value::Bool(checked));
                if source_edit {
                    attrs.remove("state");
                }
                return true;
            }
            *index -= 1;
        }
        node.content
            .iter_mut()
            .flatten()
            .any(|child| visit(child, index, checked, source_edit))
    }
    visit(doc, &mut index, checked, source_edit)
}

pub fn set_task_checked(doc: &DocNode, index: usize, checked: bool) -> Option<DocNode> {
    let mut updated = doc.clone();
    edit_task(&mut updated, index, checked, false).then_some(updated)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleError {
    Unreadable,
    OutOfRange { index: usize, len: usize },
    NotLocated,
}

pub(crate) fn parse(body: &[u8]) -> Result<DocNode, ToggleError> {
    markdown::parse(
        &String::from_utf8_lossy(body),
        &NoResolver,
        Limits {
            max_input_bytes: MAX_PAGE_BYTES,
        },
    )
    .map_err(|_| ToggleError::Unreadable)
}

fn candidate(line: &[u8]) -> Option<Range<usize>> {
    let line_text = String::from_utf8_lossy(line);
    let mut text = line_text.as_ref();
    // Quote and list containers may be stacked on the same line. Only whitespace and those
    // containers can lead into a task box; escaped and entity brackets aren't source boxes.
    loop {
        let rest = text.trim_start_matches([' ', '\t']);
        if let Some(tail) = rest.strip_prefix('>').or_else(|| {
            let tail = rest.strip_prefix(['*', '+', '-'])?;
            tail.starts_with([' ', '\t']).then_some(tail)
        }) {
            text = tail;
        } else {
            text = rest;
            break;
        }
    }
    let pos = line_text.len() - text.len();
    let inside = text.strip_prefix('[')?;
    let mark = inside.chars().next()?;
    let width = if mark == ']' {
        0
    } else if mark == ' '
        || mark == '\u{a0}'
        || (!is_js_space(mark) && !mark.is_numeric() && !"[^\\".contains(mark))
    {
        mark.len_utf8()
    } else {
        return None;
    };
    let rest = inside[width..].strip_prefix(']')?;
    // Only an ASCII space, tab or line end closes a box; a no-break space does not.
    if rest
        .chars()
        .next()
        .is_some_and(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'))
    {
        return None;
    }
    Some(pos + 1..pos + 1 + width)
}

pub(crate) fn source_boxes(body: &[u8]) -> Vec<Range<usize>> {
    let code_lines = std::str::from_utf8(body)
        .ok()
        .map(markdown::parse::code_block_lines)
        .unwrap_or_default();
    let mut code_lines = code_lines.iter().peekable();
    let mut boxes = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive(|b| matches!(b, b'\n' | b'\r')) {
        while code_lines.peek().is_some_and(|span| offset >= span.end) {
            code_lines.next();
        }
        if !code_lines.peek().is_some_and(|span| span.contains(&offset))
            && let Some(range) = candidate(line)
        {
            boxes.push(offset + range.start..offset + range.end);
        }
        offset += line.len();
    }
    boxes
}

pub fn set_task_checked_in_bytes(
    bytes: &[u8],
    index: usize,
    checked: bool,
) -> Result<Option<Vec<u8>>, ToggleError> {
    let body_at = split_frontmatter_bytes(bytes).map_or_else(
        || {
            if bytes.starts_with(b"\xef\xbb\xbf") {
                3
            } else {
                0
            }
        },
        |span| span.end,
    );
    let body = &bytes[body_at..];
    let mut expected = parse(body)?;
    let mut len = 0;
    let mut current = None;
    walk(&expected, &mut |node, _| {
        if node.kind == "taskItem" {
            if len == index {
                current = Some(is_checked(node));
            }
            len += 1;
        }
        true
    });
    let current = current.ok_or(ToggleError::OutOfRange { index, len })?;
    if current == checked {
        return Ok(None);
    }
    edit_task(&mut expected, index, checked, true);

    let boxes = source_boxes(body);
    let mark = if checked { b'x' } else { b' ' };
    let mut edited = Vec::with_capacity(body.len() + 1);
    // The semantic ordinal is the fast candidate. Extra physical boxes (e.g. in HTML) may
    // shift that ordinal; accept a nearby candidate only if the entire parsed tree agrees.
    let start = index.min(boxes.len());
    for range in boxes
        .iter()
        .skip(start)
        .take(17)
        .chain(boxes[..start].iter().rev().take(16))
    {
        edited.clear();
        edited.extend_from_slice(&body[..range.start]);
        edited.push(mark);
        edited.extend_from_slice(&body[range.end..]);
        if parse(&edited).is_ok_and(|parsed| parsed == expected) {
            let mut output = Vec::with_capacity(body_at + edited.len());
            output.extend_from_slice(&bytes[..body_at]);
            output.extend_from_slice(&edited);
            return Ok(Some(output));
        }
    }
    Err(ToggleError::NotLocated)
}
