use std::cmp::Ordering;

use super::display::plain;
use super::schema::property;
use super::{CREATED_PROP, TITLE_PROP, UPDATED_PROP, format_value, result_type, row_ids};
use crate::aggregate::is_empty_cell;
use crate::formula::{Formulas, Moment};
use crate::model::{
    DatabaseDef, FilterRule, PageMeta, PropDef, PropType, PropValue, SortRule, ViewDef,
};

pub fn filter_ops_for(kind: &str) -> Vec<&'static str> {
    let ops: &[_] = match kind {
        "number" | "date" | "created" | "edited" => {
            &["is", "isNot", "gt", "lt", "lte", "gte", "empty", "notEmpty"]
        }
        "select" | "multiSelect" => &["is", "isNot", "empty", "notEmpty"],
        "checkbox" => &["checked", "unchecked"],
        "button" => &[],
        _ => &[
            "contains",
            "notContains",
            "is",
            "isNot",
            "empty",
            "notEmpty",
        ],
    };
    ops.to_vec()
}

fn query_prop<'a>(db: &'a DatabaseDef, id: &str) -> Option<&'a PropDef> {
    if matches!(id, TITLE_PROP | CREATED_PROP | UPDATED_PROP) {
        None
    } else {
        property(db, id)
    }
}

fn is_day(kind: &str) -> bool {
    matches!(kind, "date" | "created" | "edited")
}

fn start(text: &str) -> &str {
    text.split_once('/').map_or(text, |(start, _)| start)
}

// The filter accepts arbitrary date-like cell text; only the first ten characters
// of a start enter a day comparison. This is not a calendar parser.
fn day_prefix(text: &str) -> &str {
    let text = start(text);
    text.char_indices()
        .nth(10)
        .map_or(text, |(i, _)| &text[..i])
}

fn has_day_shape(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

fn relative_day(today: Option<Moment>, tag: &str) -> Option<String> {
    let now = today?;
    let adjusted = match tag {
        "today" => now.days,
        "yesterday" => now.days - 1,
        "tomorrow" => now.days + 1,
        "weekAgo" => now.days - 7,
        "weekAhead" => now.days + 7,
        "monthAgo" => now.add_months(-1)?.days,
        "monthAhead" => now.add_months(1)?.days,
        _ => return None,
    };
    Some(Moment::day(adjusted).text())
}

struct Predicate<'a> {
    rule: &'a FilterRule,
    prop: Option<&'a PropDef>,
    kind: &'static str,
    relative: Option<String>,
}

impl<'a> Predicate<'a> {
    fn new(fx: &Formulas<'a>, rule: &'a FilterRule) -> Self {
        let prop = query_prop(fx.definition(), &rule.prop);
        let kind = prop.map_or("", result_type);
        let relative = if is_day(kind)
            && matches!(
                rule.op.as_str(),
                "is" | "isNot" | "gt" | "lt" | "gte" | "lte"
            ) {
            rule.relative
                .as_deref()
                .and_then(|tag| relative_day(fx.today(), tag))
        } else {
            None
        };
        Self {
            rule,
            prop,
            kind,
            relative,
        }
    }

    fn test(&self, fx: &Formulas, page: &PageMeta) -> bool {
        let op = self.rule.op.as_str();
        if !matches!(
            op,
            "checked"
                | "unchecked"
                | "empty"
                | "notEmpty"
                | "contains"
                | "notContains"
                | "is"
                | "isNot"
                | "gt"
                | "lt"
                | "gte"
                | "lte"
        ) {
            return true;
        }
        let cell = fx.cell(page, &self.rule.prop);
        match op {
            "checked" | "unchecked" => return (cell == PropValue::Bool(true)) == (op == "checked"),
            "empty" | "notEmpty" => return is_empty_cell(&cell) == (op == "empty"),
            "contains" | "notContains" => {
                let needle = plain(&self.rule.value).to_lowercase();
                let found = format_value(self.prop, &cell)
                    .to_lowercase()
                    .contains(&needle);
                return found == (op == "contains");
            }
            _ => {}
        }
        if is_day(self.kind) && self.rule.relative.is_some() && self.relative.is_none() {
            return false;
        }
        let literal = plain(&self.rule.value);
        let needle = self.relative.as_deref().unwrap_or(&literal);
        if matches!(op, "is" | "isNot") {
            return self.equal(&cell, needle) == (op == "is");
        }
        if is_empty_cell(&cell) || needle.is_empty() {
            return false;
        }
        self.compare(&cell, needle).is_some_and(|cmp| match op {
            "gt" => cmp.is_gt(),
            "lt" => cmp.is_lt(),
            "gte" => !cmp.is_lt(),
            _ => !cmp.is_gt(),
        })
    }

    fn date_cell(&self, cell: &PropValue) -> Option<Moment> {
        match cell {
            PropValue::Number(ms) if matches!(self.kind, "created" | "edited") => {
                Some(Moment::day(Moment::from_millis(*ms).days))
            }
            _ => None,
        }
    }

    fn equal(&self, cell: &PropValue, needle: &str) -> bool {
        if needle.is_empty() {
            return is_empty_cell(cell);
        }
        if let Some(day) = self.date_cell(cell) {
            return day.text() == day_prefix(needle);
        }
        match cell {
            PropValue::List(ids) => ids.iter().any(|id| id == needle),
            PropValue::Number(n) => needle.parse::<f64>().is_ok_and(|v| v == *n),
            PropValue::Text(text) if is_day(self.kind) => {
                day_prefix(text).to_lowercase() == day_prefix(needle).to_lowercase()
            }
            _ if matches!(self.kind, "checkbox" | "multiSelect") => {
                format_value(self.prop, cell).to_lowercase() == needle.to_lowercase()
            }
            _ => plain(cell).to_lowercase() == needle.to_lowercase(),
        }
    }

    fn compare(&self, cell: &PropValue, needle: &str) -> Option<Ordering> {
        if let Some(day) = self.date_cell(cell) {
            let target = day_prefix(needle);
            return has_day_shape(target).then(|| day.text().as_str().cmp(target));
        }
        match cell {
            PropValue::Number(n) => n.partial_cmp(&needle.parse().ok()?),
            PropValue::Text(text) if is_day(self.kind) => {
                let (day, target) = (day_prefix(text), day_prefix(needle));
                (!has_day_shape(target) || has_day_shape(day)).then(|| day.cmp(target))
            }
            _ => Some(plain(cell).as_ref().cmp(needle)),
        }
    }
}

pub fn matches_filter(row: &PageMeta, rule: &FilterRule, schema: &DatabaseDef, day: &str) -> bool {
    let fx = Formulas::new(schema, day);
    Predicate::new(&fx, rule).test(&fx, row)
}

const RANKED_ASCII: &[u8] =
    b" _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789abcdefghijklmnopqrstuvwxyz";
const ASCII_RANK: [u8; 128] = {
    let mut ranks = [0; 128];
    let mut i = 0;
    while i < ranks.len() {
        ranks[i] = i as u8;
        i += 1;
    }
    i = 0;
    while i < RANKED_ASCII.len() {
        ranks[RANKED_ASCII[i] as usize] = (32 + i) as u8;
        i += 1;
    }
    ranks
};

fn rank(byte: u8) -> u8 {
    ASCII_RANK
        .get(usize::from(byte.to_ascii_lowercase()))
        .copied()
        .unwrap_or(byte)
}

fn digit_run(bytes: &[u8]) -> (&[u8], &[u8]) {
    let end = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    let (digits, rest) = bytes.split_at(end);
    let start = digits
        .iter()
        .position(|&b| b != b'0')
        .unwrap_or(digits.len());
    (&digits[start..], rest)
}

pub(super) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
        let cmp = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (left, rest_a) = digit_run(a);
            let (right, rest_b) = digit_run(b);
            (a, b) = (rest_a, rest_b);
            left.len().cmp(&right.len()).then_with(|| left.cmp(right))
        } else {
            (a, b) = (&a[1..], &b[1..]);
            rank(x).cmp(&rank(y))
        };
        if cmp != Ordering::Equal {
            return cmp;
        }
    }
    a.is_empty().cmp(&b.is_empty()).reverse()
}

enum Key {
    Empty,
    OptionIndex(Option<usize>),
    Number(f64),
    Text(String),
}

impl Key {
    fn from_cell(prop: Option<&PropDef>, v: PropValue) -> Self {
        if is_empty_cell(&v) {
            return Self::Empty;
        }
        if let Some(p) = prop
            && p.kind == PropType::Select
        {
            return Self::OptionIndex(match &v {
                PropValue::Text(id) => p.options.iter().position(|o| o.id == *id),
                _ => None,
            });
        }
        if prop.is_some_and(|p| p.kind == PropType::Id)
            && let Some(number) = row_ids::sequence(&v)
        {
            // IDs are ordered by their number, whatever their prefix.
            #[expect(clippy::cast_precision_loss, reason = "a row number is far below 2^53")]
            return Self::Number(number as f64);
        }
        match v {
            PropValue::Text(t) if prop.is_some_and(|p| result_type(p) == "date") => {
                Self::Text(start(&t).into())
            }
            PropValue::Number(n)
                if !prop.is_some_and(|p| matches!(result_type(p), "checkbox" | "multiSelect")) =>
            {
                Self::Number(n)
            }
            _ => Self::Text(format_value(prop, &v)),
        }
    }

    fn compare(&self, other: &Self, desc: bool, date: bool) -> Ordering {
        let compare_text = if date { str::cmp } else { natural_cmp };
        let ord = match (self, other) {
            (Self::Empty, Self::Empty) => return Ordering::Equal,
            (Self::Empty, _) => return Ordering::Greater,
            (_, Self::Empty) => return Ordering::Less,
            (Self::OptionIndex(a), Self::OptionIndex(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
            (Self::Text(a), Self::Text(b)) => compare_text(a, b),
            (Self::Number(a), Self::Text(b)) => compare_text(&a.to_string(), b),
            (Self::Text(a), Self::Number(b)) => compare_text(a, &b.to_string()),
            _ => Ordering::Equal,
        };
        if desc { ord.reverse() } else { ord }
    }
}

fn ordered<'a>(
    fx: &Formulas,
    rows: impl Iterator<Item = &'a PageMeta>,
    sorts: &[SortRule],
) -> Vec<&'a PageMeta> {
    if sorts.is_empty() {
        return rows.collect();
    }
    let props: Vec<_> = sorts
        .iter()
        .map(|s| query_prop(fx.definition(), &s.prop))
        .collect();
    let mut keyed: Vec<_> = rows
        .map(|p| {
            let keys: Vec<_> = props
                .iter()
                .zip(sorts)
                .map(|(&prop, rule)| Key::from_cell(prop, fx.cell(p, &rule.prop)))
                .collect();
            (p, keys)
        })
        .collect();
    keyed.sort_by(|(a, keys_a), (b, keys_b)| {
        keys_a
            .iter()
            .zip(keys_b)
            .zip(sorts)
            .zip(&props)
            .map(|(((a, b), rule), prop)| {
                a.compare(
                    b,
                    rule.dir == "desc",
                    prop.is_some_and(|p| result_type(p) == "date"),
                )
            })
            .find(|order| !order.is_eq())
            .unwrap_or_else(|| {
                a.order
                    .partial_cmp(&b.order)
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            })
    });
    keyed.into_iter().map(|(row, _)| row).collect()
}

/// The rows a view shows, filtered and sorted, borrowed from `rows`.
pub fn visible_refs<'a>(fx: &Formulas, rows: &'a [PageMeta], view: &ViewDef) -> Vec<&'a PageMeta> {
    let rules: Vec<_> = view.filters.iter().map(|r| Predicate::new(fx, r)).collect();
    let kept = rows.iter().filter(|row| {
        if !rules.is_empty() && view.filter_mode.as_deref() == Some("or") {
            rules.iter().any(|rule| rule.test(fx, row))
        } else {
            rules.iter().all(|rule| rule.test(fx, row))
        }
    });
    ordered(fx, kept, &view.sorts)
}

pub fn sort_rows(
    candidates: &[PageMeta],
    sorts: &[SortRule],
    schema: &DatabaseDef,
    day: &str,
) -> Vec<PageMeta> {
    if sorts.is_empty() {
        return candidates.to_vec();
    }
    ordered(&Formulas::new(schema, day), candidates.iter(), sorts)
        .into_iter()
        .cloned()
        .collect()
}

pub fn visible_rows(
    candidates: &[PageMeta],
    view: &ViewDef,
    schema: &DatabaseDef,
    day: &str,
) -> Vec<PageMeta> {
    visible_rows_with(&Formulas::new(schema, day), candidates, view)
}

pub fn visible_rows_with(fx: &Formulas, rows: &[PageMeta], view: &ViewDef) -> Vec<PageMeta> {
    visible_refs(fx, rows, view).into_iter().cloned().collect()
}
