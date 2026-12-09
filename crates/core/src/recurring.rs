use crate::{
    daily::{Date, date_key},
    frontmatter::find_key,
    model::{PageMeta, WorkspaceState},
    templates::list_templates,
    tree::{ancestry, live_pages},
};
use serde_json::{Map, Value};

pub const REPEATS: [&str; 4] = ["daily", "weekdays", "weekly", "monthly"];
pub const REPEAT_KEY: &str = "repeat";
pub const INTO_KEY: &str = "repeat-into";
pub const LAST_KEY: &str = "repeat-last";
pub const OF_KEY: &str = "repeat-of";
pub const PERIOD_KEY: &str = "repeat-period";
pub const RECURRENCE_KEYS: [&str; 3] = [REPEAT_KEY, INTO_KEY, LAST_KEY];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Daily,
    Weekdays,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recurrence {
    pub repeat: Repeat,
    pub into: Option<String>,
    pub last: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Due<'a> {
    pub template: &'a PageMeta,
    pub recurrence: Recurrence,
    pub key: String,
}

fn field<'a>(page: &'a PageMeta, key: &str) -> Option<&'a str> {
    page.extra
        .get(find_key(&page.extra, key)?)
        .and_then(Value::as_str)
}

pub fn recurrence_of(state: &WorkspaceState, page: &PageMeta) -> Option<Recurrence> {
    let word = field(page, REPEAT_KEY)?.trim();
    let repeat = REPEATS
        .into_iter()
        .zip([
            Repeat::Daily,
            Repeat::Weekdays,
            Repeat::Weekly,
            Repeat::Monthly,
        ])
        .find_map(|(key, kind)| word.eq_ignore_ascii_case(key).then_some(kind))?;
    Some(Recurrence {
        repeat,
        into: field(page, INTO_KEY).and_then(|link| page_at_path(state, link)),
        last: field(page, LAST_KEY).map(str::to_owned),
    })
}

pub fn page_path(state: &WorkspaceState, id: &str) -> String {
    let mut titles: Vec<_> = ancestry(&state.pages, id)
        .map(PageMeta::display_title)
        .collect();
    titles.reverse();
    titles.join("/")
}

pub fn page_at_path(state: &WorkspaceState, link: &str) -> Option<String> {
    let link = link.trim();
    let raw = link
        .strip_prefix("[[")
        .and_then(|text| text.strip_suffix("]]"))
        .unwrap_or(link);
    let path = raw
        .split('|')
        .next()?
        .trim()
        .trim_start_matches('/')
        .trim()
        .to_lowercase();
    if path.is_empty() {
        return None;
    }
    let pages = live_pages(&state.pages);
    if let Some(page) = pages
        .iter()
        .find(|p| page_path(state, &p.id).to_lowercase() == path)
    {
        return Some(page.id.clone());
    }
    let name = path.rsplit('/').next()?.trim();
    let mut matching = pages
        .into_iter()
        .filter(|p| p.display_title().to_lowercase() == name);
    let unique = matching.next()?;
    matching.next().is_none().then(|| unique.id.clone())
}

pub fn period_key(repeat: Repeat, date: Date) -> Option<String> {
    match repeat {
        Repeat::Weekdays if matches!(date.weekday(), 6 | 0) => None,
        Repeat::Monthly => Some(format!("{:04}-{:02}", date.year, date.month)),
        _ => Some(date_key(period_start(repeat, date))),
    }
}

pub fn period_start(repeat: Repeat, date: Date) -> Date {
    match repeat {
        Repeat::Daily | Repeat::Weekdays => date,
        Repeat::Weekly => Date::from_days(date.days() - ((date.weekday() + 6) % 7) as i64),
        Repeat::Monthly => Date::new(date.year, date.month, 1),
    }
}

pub fn due_recurrences(state: &WorkspaceState, now: Date) -> Vec<Due<'_>> {
    let mut due = Vec::new();
    for template in list_templates(state) {
        let Some(recurrence) = recurrence_of(state, template) else {
            continue;
        };
        if let Some(key) = period_key(recurrence.repeat, now)
            && recurrence.last.as_deref() != Some(key.as_str())
        {
            due.push(Due {
                template,
                recurrence,
                key,
            });
        }
    }
    due
}

pub fn marked_page<'a>(
    state: &'a WorkspaceState,
    template_id: &str,
    period: &str,
) -> Option<&'a PageMeta> {
    live_pages(&state.pages)
        .into_iter()
        .find(|p| field(p, OF_KEY) == Some(template_id) && field(p, PERIOD_KEY) == Some(period))
}

pub fn title_matches(pattern: &str, title: &str) -> bool {
    fn matches(mut pattern: &str, title: &str) -> bool {
        let mut tail = title;
        let mut first = true;
        while let Some((literal, after)) = pattern.split_once("{{") {
            let Some((_, remainder)) = after.split_once("}}") else {
                break;
            };
            let found = if first {
                tail.strip_prefix(literal)
            } else {
                tail.find(literal).map(|i| &tail[i + literal.len()..])
            };
            let Some(found) = found else { return false };
            first = false;
            tail = found;
            pattern = remainder;
        }
        if first {
            tail == pattern
        } else {
            tail.ends_with(pattern)
        }
    }
    matches(pattern, title)
        || title.rsplit_once(' ').is_some_and(|(stem, suffix)| {
            !suffix.is_empty()
                && suffix.bytes().all(|b| b.is_ascii_digit())
                && matches(pattern, stem)
        })
}

pub fn with_recurrence(
    extra: &Map<String, Value>,
    changes: &Map<String, Value>,
) -> Map<String, Value> {
    let mut fields = extra.clone();
    for (key, value) in changes {
        let stored = find_key(&fields, key).unwrap_or(key).to_owned();
        if value.is_null() {
            fields.remove(&stored);
        } else {
            fields.insert(stored, value.clone());
        }
    }
    fields
}
