//! Aggregate functions over a list of cell values of one property type. They serve rollups,
//! table calculations and charts; core computes the values for the editor and other clients.
//!
//! The list is one value per row (per related row for a rollup). Rules:
//! - An empty list (no rows): the counts and `checked` and `unchecked` are 0, every other function is
//!   empty (`Null`).
//! - A cell is empty when it is `Null`, empty text, an empty list or an unchecked checkbox (the rule
//!   of the `empty` filter), so `0` is a value.
//! - `sum`, `average`, `median`, `min`, `max` and `range` read only the cells that are numbers and skip
//!   the others. With rows but no number, `sum` is 0 and the others
//!   are empty. `median` of an even count is the mean of the middle two.
//! - `percentEmpty`, `percentNotEmpty`, `percentChecked` and `percentUnchecked` give 0 to 100 (not a
//!   fraction), of all rows.
//! - `earliest` is the first start and `latest` the last end (the start when a date has no end) among
//!   the dates; `dateRange` is the days from the earliest start to the latest end. A created or edited
//!   cell is a time in milliseconds and reads as its UTC day and minute.
//! - `countValues` counts the values: a list counts each of its items. `countUnique` counts the
//!   distinct values the same way. `countNotEmpty` counts cells.
//! - `showOriginal` gives the shown text of every non-empty value, a list cell contributing one text
//!   per item, as a list.

use crate::formula::{DateValue, Moment};
use crate::model::{PropDef, PropValue};
use std::collections::HashSet;

/// Every function, with Notion's names.
pub const FUNCTIONS: &[&str] = &[
    "showOriginal",
    "countAll",
    "countValues",
    "countUnique",
    "countEmpty",
    "countNotEmpty",
    "percentEmpty",
    "percentNotEmpty",
    "sum",
    "average",
    "median",
    "min",
    "max",
    "range",
    "earliest",
    "latest",
    "dateRange",
    "checked",
    "unchecked",
    "percentChecked",
    "percentUnchecked",
];

const COMMON: &[&str] = &[
    "showOriginal",
    "countAll",
    "countValues",
    "countUnique",
    "countEmpty",
    "countNotEmpty",
    "percentEmpty",
    "percentNotEmpty",
];

pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

/// The functions offered for a property of this type, in the order the menu shows them. `kind` is
/// the type of the values: a `propType` name, or the result of a formula or a rollup. A formula or a
/// rollup whose result is unknown gets the common ones, and a button none.
pub fn functions_for(kind: &str) -> Vec<&'static str> {
    match kind {
        "button" => Vec::new(),
        "number" => COMMON
            .iter()
            .chain(&["sum", "average", "median", "min", "max", "range"])
            .copied()
            .collect(),
        "date" | "created" | "edited" => COMMON
            .iter()
            .chain(&["earliest", "latest", "dateRange"])
            .copied()
            .collect(),
        "checkbox" => vec![
            "showOriginal",
            "countAll",
            "checked",
            "unchecked",
            "percentChecked",
            "percentUnchecked",
        ],
        _ => COMMON.to_vec(),
    }
}

/// What a function gives: `number`, `date` or `text` (`showOriginal`'s list of texts).
pub fn result_kind(function: &str) -> &'static str {
    match function {
        "earliest" | "latest" => "date",
        "showOriginal" => "text",
        _ => "number",
    }
}

/// Counting functions, which are 0 and not empty over an empty list.
fn is_counting(function: &str) -> bool {
    function.starts_with("count") || function == "checked" || function == "unchecked"
}

/// The empty rule of the filters (`database::empty`).
pub(crate) fn is_empty_cell(value: &PropValue) -> bool {
    matches!(value, PropValue::Null | PropValue::Bool(false))
        || matches!(value, PropValue::Text(s) if s.is_empty())
        || matches!(value, PropValue::List(v) if v.is_empty())
}

/// The distinct units of a non-empty cell: the items of a list, else the value as text.
fn units(value: &PropValue) -> Vec<String> {
    match value {
        PropValue::List(items) => items.clone(),
        PropValue::Text(text) => vec![text.clone()],
        PropValue::Number(n) => vec![n.to_string()],
        PropValue::Bool(b) => vec![b.to_string()],
        PropValue::Null => Vec::new(),
    }
}

fn shown_items(source: Option<&PropDef>, value: &PropValue) -> Vec<String> {
    let shown = |v: &PropValue| crate::database::format_value(source, v);
    match value {
        PropValue::List(items) => items
            .iter()
            .map(|item| shown(&PropValue::List(vec![item.clone()])))
            .collect(),
        other => vec![shown(other)],
    }
}

fn date_of(value: &PropValue, millis: bool) -> Option<DateValue> {
    match value {
        PropValue::Text(text) => DateValue::parse(text),
        PropValue::Number(ms) if millis => Some(DateValue {
            start: Moment::from_millis(*ms),
            end: None,
        }),
        _ => None,
    }
}

fn moment_key(moment: Moment) -> (i64, u32) {
    (moment.days, moment.minute.unwrap_or(0))
}

/// `function` over `cells`. `kind` is the type of the cells (see [`functions_for`]); with it a
/// function that type does not offer is an error, without it (`None`) any known function runs.
/// `source` is the property the cells come from, for the text `showOriginal` shows.
pub fn aggregate(
    function: &str,
    kind: Option<&str>,
    source: Option<&PropDef>,
    cells: &[PropValue],
) -> Result<PropValue, String> {
    if !is_function(function) {
        return Err(format!("{function} is not a calculation"));
    }
    if let Some(kind) = kind
        && !functions_for(kind).contains(&function)
    {
        return Err(format!("{function} is not available for a {kind} property"));
    }
    if cells.is_empty() {
        return Ok(if is_counting(function) {
            PropValue::Number(0.0)
        } else {
            PropValue::Null
        });
    }
    let total = cells.len() as f64;
    let empty = cells.iter().filter(|c| is_empty_cell(c)).count() as f64;
    let checked = cells
        .iter()
        .filter(|c| **c == PropValue::Bool(true))
        .count() as f64;
    let numbers = || {
        cells
            .iter()
            .filter_map(|c| match c {
                PropValue::Number(n) if n.is_finite() => Some(*n),
                _ => None,
            })
            .collect::<Vec<f64>>()
    };
    let number = |n: f64| PropValue::Number(n);
    let of_numbers = |pick: &dyn Fn(&mut Vec<f64>) -> f64| {
        let mut values = numbers();
        if values.is_empty() {
            PropValue::Null
        } else {
            PropValue::Number(pick(&mut values))
        }
    };
    let millis = matches!(kind, Some("created" | "edited"))
        || source.is_some_and(|p| {
            matches!(
                p.kind,
                crate::model::PropType::Created | crate::model::PropType::Edited
            )
        });
    let dates = || -> Vec<DateValue> { cells.iter().filter_map(|c| date_of(c, millis)).collect() };
    Ok(match function {
        "countAll" => number(total),
        "countEmpty" => number(empty),
        "countNotEmpty" => number(total - empty),
        "countValues" => number(
            cells
                .iter()
                .filter(|c| !is_empty_cell(c))
                .map(|c| units(c).len())
                .sum::<usize>() as f64,
        ),
        "countUnique" => {
            let mut seen = HashSet::new();
            for cell in cells.iter().filter(|c| !is_empty_cell(c)) {
                seen.extend(units(cell));
            }
            number(seen.len() as f64)
        }
        "percentEmpty" => number(empty / total * 100.0),
        "percentNotEmpty" => number((total - empty) / total * 100.0),
        "checked" => number(checked),
        "unchecked" => number(total - checked),
        "percentChecked" => number(checked / total * 100.0),
        "percentUnchecked" => number((total - checked) / total * 100.0),
        // folded from +0, not summed: the sum of nothing is -0 in Rust
        "sum" => number(numbers().iter().fold(0.0, |total, n| total + n)),
        "average" => of_numbers(&|v| v.iter().sum::<f64>() / v.len() as f64),
        "median" => of_numbers(&|v| {
            v.sort_by(f64::total_cmp);
            let mid = v.len() / 2;
            if v.len() % 2 == 1 {
                v[mid]
            } else {
                f64::midpoint(v[mid - 1], v[mid])
            }
        }),
        "min" => of_numbers(&|v| v.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" => of_numbers(&|v| v.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        "range" => of_numbers(&|v| {
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - v.iter().copied().fold(f64::INFINITY, f64::min)
        }),
        "earliest" => match dates()
            .iter()
            .map(|d| d.start)
            .min_by_key(|m| moment_key(*m))
        {
            Some(first) => PropValue::Text(first.text()),
            None => PropValue::Null,
        },
        "latest" => match dates()
            .iter()
            .map(|d| d.end.unwrap_or(d.start))
            .max_by_key(|m| moment_key(*m))
        {
            Some(last) => PropValue::Text(last.text()),
            None => PropValue::Null,
        },
        "dateRange" => {
            let dates = dates();
            let first = dates.iter().map(|d| d.start).min_by_key(|m| moment_key(*m));
            let last = dates
                .iter()
                .map(|d| d.end.unwrap_or(d.start))
                .max_by_key(|m| moment_key(*m));
            match (first, last) {
                (Some(first), Some(last)) => number((last.days - first.days) as f64),
                _ => PropValue::Null,
            }
        }
        // showOriginal
        _ => {
            let items: Vec<String> = cells
                .iter()
                .filter(|c| !is_empty_cell(c))
                .flat_map(|c| shown_items(source, c))
                .collect();
            if items.is_empty() {
                PropValue::Null
            } else {
                PropValue::List(items)
            }
        }
    })
}

#[cfg(test)]
mod tests;
