//! Calendar, layout and mutations for the database timeline.
use crate::cell_values::{prop_json, stored_json};
use crate::commands::Command;
use crate::daily::{Date, date_key};
use crate::database::TITLE_PROP;
use crate::formula::Formulas;
use crate::frontmatter::js_number_to_string;
use crate::model::{
    DatabaseDef, PageId, PageMeta, PropDef, PropType, PropValue, ViewDef, WorkspaceState,
};
use crate::page_file::js_trim;
use crate::relation::{Resolved, Resolver};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub use crate::cell_values::Computed;
pub type Day = i64;
const DATE_LIMIT: Day = 100_000_000;
const DAY_MS: f64 = 86_400_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Zoom {
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl Zoom {
    pub const ALL: [Self; 5] = [
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Quarter,
        Self::Year,
    ];

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|zoom| zoom.name() == text)
    }

    pub fn name(self) -> &'static str {
        ["day", "week", "month", "quarter", "year"][self as usize]
    }

    pub fn day_width(self) -> f64 {
        [44.0, 18.0, 6.0, 2.4, 0.9][self as usize]
    }
    pub fn unit_days(self) -> i64 {
        [1, 7, 28, 89, 365][self as usize]
    }
    pub fn pad_days(self) -> i64 {
        [3, 7, 21, 60, 180][self as usize]
    }
}

pub const DEFAULT_ZOOM: Zoom = Zoom::Month;
pub const MAX_TICKS: i64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: Day,
    pub end: Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    Move,
    Start,
    End,
}

impl DragMode {
    pub fn parse(text: &str) -> Self {
        match text {
            "move" => Self::Move,
            "start" => Self::Start,
            _ => Self::End,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Civil {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl From<Date> for Civil {
    fn from(date: Date) -> Self {
        Self {
            year: date.year,
            month: date.month,
            day: date.day,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LabelStyle {
    Plain,
    #[serde(rename = "month")]
    MonthShort,
    #[serde(rename = "monthDay")]
    MonthDayShort,
    #[serde(rename = "monthYear")]
    MonthYearLong,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tick {
    pub day: Day,
    pub days: i64,
    pub style: LabelStyle,
    pub label: Option<String>,
    pub date: Civil,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Axis {
    pub ticks: Vec<Tick>,
    pub groups: Vec<Tick>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AxisRange {
    pub first: Day,
    pub last: Day,
    pub clamped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Edge {
    pub from: PageId,
    pub to: PageId,
}

pub trait Calendar {
    fn utc_offset_minutes(&self, ms: f64) -> f64;
}
pub struct FixedOffset(pub f64);
pub struct Utc;

impl Calendar for FixedOffset {
    fn utc_offset_minutes(&self, _: f64) -> f64 {
        self.0
    }
}

impl Calendar for Utc {
    fn utc_offset_minutes(&self, _: f64) -> f64 {
        0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeError;

impl std::fmt::Display for RangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid time value")
    }
}

impl std::error::Error for RangeError {}

pub fn day_number(key: &str) -> Option<Day> {
    let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = *key.as_bytes() else {
        return None;
    };
    let digits = |raw: &[u8]| {
        raw.iter().try_fold(0u32, |n, &b| {
            b.is_ascii_digit().then(|| n * 10 + u32::from(b - b'0'))
        })
    };
    let year = digits(&[y1, y2, y3, y4])? as i32;
    let month = digits(&[m1, m2])?;
    let day = digits(&[d1, d2])?;
    if year < 100 || !(1..=12).contains(&month) || day == 0 || day > month_days(year, month) {
        return None;
    }
    Some(Date::new(year, month, day).days())
}

fn month_days(year: i32, month: u32) -> u32 {
    match month {
        2 => 28 + u32::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn day_key(day: Day) -> Result<String, RangeError> {
    if !(-DATE_LIMIT..=DATE_LIMIT).contains(&day) {
        return Err(RangeError);
    }
    let date = Date::from_days(day);
    Ok(if (0..=9999).contains(&date.year) {
        date_key(date)
    } else {
        format!("{:+07}-{:02}", date.year, date.month)
    })
}

pub fn day_of_millis(ms: f64, calendar: &dyn Calendar) -> Option<Day> {
    let limit = DATE_LIMIT as f64 * DAY_MS;
    if !(-limit..=limit).contains(&ms) {
        return None;
    }
    let offset = calendar.utc_offset_minutes(ms);
    if !offset.is_finite() {
        return None;
    }
    let day = ((ms + offset * 60_000.0) / DAY_MS).floor() as Day;
    (-DATE_LIMIT..=DATE_LIMIT).contains(&day).then_some(day)
}

fn parse_part(text: &str) -> Option<Day> {
    // A valid prefix is ASCII, so byte and UTF-16 slicing agree whenever it can parse.
    day_number(js_trim(text).get(..10)?)
}

fn date_parts<'a>(value: &'a Value, calendar: &dyn Calendar) -> Option<(Day, Option<&'a str>)> {
    let value = if let Value::Array(values) = value {
        values.first()?
    } else {
        value
    };
    match value {
        Value::Number(n) => Some((day_of_millis(n.as_f64()?, calendar)?, None)),
        Value::String(s) => {
            let mut parts = s.splitn(3, '/');
            Some((parse_part(parts.next()?)?, parts.next()))
        }
        _ => None,
    }
}

pub fn span_of(start: &Value, end: &Value, has_end: bool, calendar: &dyn Calendar) -> Option<Span> {
    let (start, range_end) = date_parts(start, calendar)?;
    let end = if has_end {
        date_parts(end, calendar).map(|(day, _)| day)
    } else {
        range_end.and_then(parse_part)
    };
    Some(Span {
        start,
        end: end.unwrap_or(start).max(start),
    })
}

pub fn date_value(row: &PageMeta, prop: &PropDef, computed: Option<&Computed>) -> Value {
    if needs_computed(Some(prop)) {
        return computed
            .and_then(|rows| rows.get(&row.id))
            .and_then(|cells| cells.get(&prop.id))
            .filter(|cell| cell.get("error").is_none())
            .cloned()
            .unwrap_or(Value::Null);
    }
    match prop.kind {
        PropType::Created => Value::from(row.created_at),
        PropType::Edited => Value::from(row.updated_at),
        _ => stored_json(row, &prop.id),
    }
}

pub fn timeline_props<'a>(
    database: &'a DatabaseDef,
    view: &ViewDef,
) -> (Option<&'a PropDef>, Option<&'a PropDef>) {
    let find = |id: Option<&str>| {
        id.filter(|id| *id != TITLE_PROP)
            .and_then(|id| database.properties.iter().find(|prop| prop.id == id))
    };
    let start = find(view.date_prop.as_deref());
    (start, start.and_then(|_| find(view.end_prop.as_deref())))
}

pub fn needs_computed(prop: Option<&PropDef>) -> bool {
    prop.is_some_and(|p| matches!(p.kind, PropType::Formula | PropType::Rollup))
}

pub fn can_drag(start: Option<&PropDef>, end: Option<&PropDef>) -> bool {
    let stored_date = |prop: &PropDef| prop.kind == PropType::Date;
    start.is_some_and(stored_date) && end.is_none_or(stored_date)
}

pub fn drag_span(span: Span, mode: DragMode, days: i64) -> Span {
    let shifted_start = || span.start.saturating_add(days);
    let shifted_end = || span.end.saturating_add(days);
    match mode {
        DragMode::Move => Span {
            start: shifted_start(),
            end: shifted_end(),
        },
        DragMode::Start => Span {
            start: shifted_start().min(span.end),
            ..span
        },
        DragMode::End => Span {
            end: shifted_end().max(span.start),
            ..span
        },
    }
}

pub fn days_for(dx: f64, zoom: Zoom) -> i64 {
    (dx / zoom.day_width() + 0.5).floor() as i64
}

pub fn span_values(
    span: Span,
    start: &PropDef,
    end: Option<&PropDef>,
) -> BTreeMap<String, PropValue> {
    let a = day_key(span.start).expect("timeline span start lies within the ECMAScript calendar");
    if let Some(end) = end {
        let b = day_key(span.end).expect("timeline span end lies within the ECMAScript calendar");
        BTreeMap::from([
            (start.id.clone(), PropValue::Text(a)),
            (end.id.clone(), PropValue::Text(b)),
        ])
    } else {
        let value = if span.start == span.end {
            a
        } else {
            let b =
                day_key(span.end).expect("timeline span end lies within the ECMAScript calendar");
            format!("{a}/{b}")
        };
        BTreeMap::from([(start.id.clone(), PropValue::Text(value))])
    }
}

pub fn drop_command(
    row_id: &str,
    span: Span,
    start: &PropDef,
    end: Option<&PropDef>,
    now: f64,
) -> Command {
    Command::PageSetProperties {
        id: row_id.into(),
        values: span_values(span, start, end),
        now,
    }
}

pub fn unit_start(day: Day, zoom: Zoom) -> Day {
    let month = match zoom {
        Zoom::Day => return day,
        Zoom::Week => return day.saturating_sub((day.rem_euclid(7) + 3) % 7),
        _ => Date::from_days(day),
    };
    let start = match zoom {
        Zoom::Month => month.month,
        Zoom::Quarter => (month.month - 1) / 3 * 3 + 1,
        _ => 1,
    };
    Date::new(month.year, start, 1).days()
}

fn unit_length(date: Date, zoom: Zoom) -> Day {
    let months = match zoom {
        Zoom::Day => return 1,
        Zoom::Week => return 7,
        Zoom::Month => 1,
        Zoom::Quarter => 3,
        Zoom::Year => 12,
    };
    let last_month = date.month - 1 + months;
    Date::new(date.year + (last_month / 12) as i32, last_month % 12 + 1, 1).days() - date.days()
}

pub fn axis_range(spans: &[Span], today: Day, zoom: Zoom) -> AxisRange {
    let (lo, hi) = spans.iter().fold((today, today), |(lo, hi), span| {
        (lo.min(span.start), hi.max(span.end))
    });
    let pad = zoom.pad_days();
    let half = (MAX_TICKS / 2 - 2) * zoom.unit_days();
    let clamped = hi.saturating_sub(lo).saturating_add(2 * pad) >= 2 * half;
    let (lo, hi) = if clamped {
        (today - half, today + half)
    } else {
        (lo - pad, hi + pad)
    };
    let first = unit_start(lo, zoom);
    let last_unit = unit_start(hi, zoom);
    let last = last_unit + unit_length(Date::from_days(last_unit), zoom) - 1;
    AxisRange {
        first,
        last,
        clamped,
    }
}

pub fn opening_scroll(spans: &[Span], today: Day, first: Day, zoom: Zoom, visible: f64) -> f64 {
    let position = |day: Day| (i128::from(day) - i128::from(first)) as f64 * zoom.day_width();
    let today_x = position(today);
    if let Some(first_bar) = spans
        .iter()
        .map(|span| span.start)
        .filter(|&day| day <= today)
        .min()
    {
        let lead = (position(first_bar) - 24.0).max(0.0);
        if today_x - lead + 24.0 <= visible {
            return lead;
        }
    }
    (today_x - 96.0).max(0.0)
}

pub fn clamp_span(span: Span, first: Day, last: Day) -> Span {
    let clamp = |point: Day| point.max(first).min(last);
    Span {
        start: clamp(span.start),
        end: clamp(span.end),
    }
}

fn ticks(first: Day, last: Day, step: Zoom, style: LabelStyle) -> Vec<Tick> {
    let mut ticks = Vec::new();
    let mut day = unit_start(first, step);
    while day <= last && ticks.len() < MAX_TICKS as usize {
        let date = Date::from_days(day);
        let days = unit_length(date, step);
        let label = if style == LabelStyle::Plain {
            Some(match step {
                Zoom::Day => date.day.to_string(),
                Zoom::Quarter => format!("Q{}", (date.month - 1) / 3 + 1),
                _ => date.year.to_string(),
            })
        } else {
            None
        };
        ticks.push(Tick {
            day,
            days,
            style,
            label,
            date: date.into(),
        });
        day += days;
    }
    ticks
}

pub fn axis_of(first: Day, last: Day, zoom: Zoom) -> Axis {
    let truncated = last.saturating_sub(first).saturating_add(1) > MAX_TICKS * zoom.unit_days();
    let mut axis = Axis {
        ticks: Vec::new(),
        groups: Vec::new(),
        truncated,
    };
    if truncated {
        return axis;
    }
    let style = match zoom {
        Zoom::Week => LabelStyle::MonthDayShort,
        Zoom::Month => LabelStyle::MonthShort,
        _ => LabelStyle::Plain,
    };
    axis.ticks = ticks(first, last, zoom, style);
    axis.groups = match zoom {
        Zoom::Day | Zoom::Week => ticks(first, last, Zoom::Month, LabelStyle::MonthYearLong),
        Zoom::Month | Zoom::Quarter => ticks(first, last, Zoom::Year, LabelStyle::Plain),
        Zoom::Year => Vec::new(),
    };
    axis
}

pub fn dependency_edges(
    state: &WorkspaceState,
    database: &DatabaseDef,
    rows: &[&PageMeta],
) -> Vec<Edge> {
    let Some(prop) = database.dependencies.as_ref().and_then(|id| {
        database
            .properties
            .iter()
            .find(|p| p.id == *id && p.kind == PropType::Relation)
    }) else {
        return Vec::new();
    };
    let ids: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
    let resolver = Resolver::new(state);
    let mut edges = Vec::new();
    for row in rows {
        let Some(PropValue::List(links)) = row.properties.get(&prop.id) else {
            continue;
        };
        for link in links {
            if let Resolved::Page(from) = resolver.resolve(prop, link)
                && ids.contains(from.as_str())
            {
                edges.push(Edge {
                    from,
                    to: row.id.clone(),
                });
            }
        }
    }
    edges
}

pub fn arrow_path(from_x: f64, from_y: f64, to_x: f64, to_y: f64, row_height: f64) -> String {
    let n = js_number_to_string;
    let head = format!("M {} {} H {}", n(from_x), n(from_y), n(from_x + 8.0));
    if to_x >= from_x + 16.0 && to_y != from_y {
        return format!("{head} V {} H {}", n(to_y), n(to_x));
    }
    let mid_y = if to_y > from_y {
        from_y + row_height / 2.0
    } else {
        from_y - row_height / 2.0
    };
    format!(
        "{head} V {} H {} V {} H {}",
        n(mid_y),
        n(to_x - 8.0),
        n(to_y),
        n(to_x)
    )
}

pub struct Bars<'a> {
    pub start: Option<&'a PropDef>,
    pub end: Option<&'a PropDef>,
    pub bars: Vec<(&'a PageMeta, Span)>,
    pub undated: Vec<&'a PageMeta>,
}

pub fn timeline_bars<'a>(
    fx: Option<&Formulas>,
    database: &'a DatabaseDef,
    view: &ViewDef,
    rows: &'a [PageMeta],
    calendar: &dyn Calendar,
) -> Bars<'a> {
    let (start, end) = timeline_props(database, view);
    let mut out = Bars {
        start,
        end,
        bars: Vec::new(),
        undated: Vec::new(),
    };
    let Some(start) = start else {
        out.undated.extend(rows);
        return out;
    };
    for row in rows {
        let cell = |prop: &PropDef| {
            if needs_computed(Some(prop)) {
                fx.and_then(|fx| fx.computed(row, prop).ok())
                    .as_ref()
                    .map_or(Value::Null, prop_json)
            } else {
                date_value(row, prop, None)
            }
        };
        if let Some(span) = span_of(
            &cell(start),
            &end.map_or(Value::Null, cell),
            end.is_some(),
            calendar,
        ) {
            out.bars.push((row, span));
        } else {
            out.undated.push(row);
        }
    }
    out
}

#[cfg(test)]
mod tests;
