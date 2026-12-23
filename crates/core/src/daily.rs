use crate::{
    model::{PageKind, PageMeta, WorkspaceState},
    tree::live_pages,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const JOURNAL_TITLE: &str = "Journal";
pub(crate) const DAY_MS: f64 = 86_400_000.0;
pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub(crate) const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// DAY-1: `YYYY-MM-DD`, a real Gregorian date, year 0001 to 9999.
    pub fn parse(text: &str) -> Option<Self> {
        let b = text.as_bytes();
        let written = b.len() == 10
            && b.iter().enumerate().all(|(i, c)| match i {
                4 | 7 => *c == b'-',
                _ => c.is_ascii_digit(),
            });
        if !written {
            return None;
        }
        let year = text[..4].parse().ok()?;
        let (month, day) = (text[5..7].parse().ok()?, text[8..].parse().ok()?);
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        (year != 0 && (1..=days).contains(&day)).then(|| Self::new(year, month, day))
    }

    pub fn days(self) -> i64 {
        // March is the first month so the leap day ends the year.
        let month = i64::from(self.month) - 1;
        let february_year = i64::from(self.year) + month.div_euclid(12);
        let calendar_month = month.rem_euclid(12);
        let year = february_year - i64::from(calendar_month < 2);
        let march_month = (calendar_month + 10) % 12;
        let era = year.div_euclid(400);
        let within = year.rem_euclid(400);
        era * 146_097 + within * 365 + within / 4 - within / 100
            + (153 * march_month + 2) / 5
            + i64::from(self.day)
            - 719_469
    }

    pub fn from_days(days: i64) -> Self {
        let shifted = days + 719_468;
        let century_cycle = shifted.div_euclid(146_097);
        let cycle_day = shifted.rem_euclid(146_097);
        let year = (cycle_day - cycle_day / 1460 + cycle_day / 36_524 - cycle_day / 146_096) / 365;
        let year_day = cycle_day - (365 * year + year / 4 - year / 100);
        let month = (5 * year_day + 2) / 153;
        let day = year_day - (153 * month + 2) / 5 + 1;
        let calendar_month = (month + 2) % 12 + 1;
        Self::new(
            (400 * century_cycle + year + i64::from(calendar_month < 3)) as i32,
            calendar_month as u32,
            day as u32,
        )
    }

    pub fn weekday(self) -> usize {
        (self.days() + 4).rem_euclid(7) as usize
    }
}

pub fn date_key(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

pub(crate) fn date_parts(key: &str) -> Option<Date> {
    let bytes = key.as_bytes();
    if bytes.len() != 10
        || bytes.iter().enumerate().any(|(i, b)| {
            if i == 4 || i == 7 {
                *b != b'-'
            } else {
                !b.is_ascii_digit()
            }
        })
    {
        return None;
    }
    Some(Date::new(
        key[..4].parse().ok()?,
        key[5..7].parse().ok()?,
        key[8..].parse().ok()?,
    ))
}

pub fn parse_date_key(key: &str) -> Option<Date> {
    let mut date = date_parts(key)?;
    if date.year < 100 {
        date.year += 1900;
    }
    Some(Date::from_days(date.days()))
}

pub fn daily_title(date: Date) -> String {
    format!(
        "{}, {} {}, {}",
        WEEKDAYS[date.weekday()],
        MONTHS[(date.month - 1) as usize],
        date.day,
        date.year
    )
}

pub fn find_journal(state: &WorkspaceState) -> Option<&PageMeta> {
    first_live(state, |page| {
        page.kind == PageKind::Journal && page.parent_id.is_none()
    })
}

pub fn find_daily_note<'a>(state: &'a WorkspaceState, key: &str) -> Option<&'a PageMeta> {
    first_live(state, |page| page.daily_date.as_deref() == Some(key))
}

fn first_live(state: &WorkspaceState, eligible: impl Fn(&PageMeta) -> bool) -> Option<&PageMeta> {
    use crate::tree::{compare_by_path, is_effectively_trashed};
    state
        .pages
        .values()
        .filter(|page| eligible(page) && !is_effectively_trashed(&state.pages, &page.id))
        .min_by(|a, b| compare_by_path(a, b))
}

pub fn daily_insert_index(siblings: &[PageMeta], key: &str) -> usize {
    for (index, sibling) in siblings.iter().enumerate() {
        if sibling.daily_date.as_deref().is_some_and(|date| date < key) {
            return index;
        }
    }
    siblings.len()
}

#[derive(Debug, Default)]
pub struct NeighbourNotes<'a> {
    pub previous: Option<&'a PageMeta>,
    pub next: Option<&'a PageMeta>,
}

/// Locate the nearest recorded days even when `key` has no corresponding note.
pub fn neighbour_notes<'a>(state: &'a WorkspaceState, key: &str) -> NeighbourNotes<'a> {
    let mut neighbours = NeighbourNotes::default();
    for page in live_pages(&state.pages) {
        let Some(date) = page.daily_date.as_deref() else {
            continue;
        };
        if date < key
            && neighbours
                .previous
                .is_none_or(|p| p.daily_date.as_deref() < Some(date))
        {
            neighbours.previous = Some(page);
        }
        if date > key
            && neighbours
                .next
                .is_none_or(|p| p.daily_date.as_deref() > Some(date))
        {
            neighbours.next = Some(page);
        }
    }
    neighbours
}

pub fn pages_made_on<'a>(state: &'a WorkspaceState, key: &str) -> Vec<&'a PageMeta> {
    let Some(date) = date_parts(key).filter(|&date| Date::from_days(date.days()) == date) else {
        return Vec::new();
    };
    let start = date.days() as f64 * DAY_MS;
    let mut pages = live_pages(&state.pages);
    pages.retain(|p| {
        !matches!(p.kind, PageKind::Journal | PageKind::Templates)
            && p.daily_date.is_none()
            && (start..start + DAY_MS).contains(&p.created_at)
    });
    pages.sort_by(|a, b| a.created_at.total_cmp(&b.created_at));
    pages
}

pub fn days_with_notes(state: &WorkspaceState) -> BTreeSet<String> {
    live_pages(&state.pages)
        .into_iter()
        .filter_map(|p| p.daily_date.clone())
        .collect()
}
