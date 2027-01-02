use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::{format_value, new_option, standard_views};
use crate::daily::{Date, MONTHS, date_key};
use crate::model::{DatabaseDef, PropDef, PropType, PropValue, SelectOption};
use crate::page_file::reserved_property_name;

pub(crate) fn valid_date(y: i32, m: u32, d: u32) -> bool {
    let days = match m {
        2 => 28 + u32::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)),
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    (1..=days).contains(&d)
}

fn calendar_day(text: &str) -> Option<String> {
    if let Some(iso) = text.get(..10)
        && iso.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        let (y, m, d) = (
            iso[..4].parse().ok()?,
            iso[5..7].parse().ok()?,
            iso[8..].parse().ok()?,
        );
        return valid_date(y, m, d).then(|| iso.into());
    }
    let mut items = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|x| !x.is_empty());
    let (a, b, year) = (items.next()?, items.next()?, items.next()?);
    if items.next().is_some() {
        return None;
    }
    let month = |name: &str| {
        if name.eq_ignore_ascii_case("Sept") {
            return Some(9);
        }
        MONTHS
            .iter()
            .position(|s| name.eq_ignore_ascii_case(s) || name.eq_ignore_ascii_case(&s[..3]))
            .map(|i| i as u32 + 1)
    };
    let (m, day) = month(a)
        .map(|m| (m, b))
        .or_else(|| month(b).map(|m| (m, a)))?;
    let y: i32 = year.parse().ok()?;
    let y = if y < 50 {
        y + 2000
    } else if y < 100 {
        y + 1900
    } else {
        y
    };
    let d = day.parse().ok()?;
    valid_date(y, m, d).then(|| date_key(Date::new(y, m, d)))
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn labels<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    texts
        .into_iter()
        .filter(|s| seen.insert(s.to_lowercase()))
        .collect()
}

fn select(prop: &PropDef, name: &str) -> PropValue {
    let lower = name.to_lowercase();
    prop.options
        .iter()
        .find(|o| o.name.to_lowercase() == lower)
        .map_or(PropValue::Null, |o| PropValue::Text(o.id.clone()))
}

fn multi_select(prop: &PropDef, text: &str) -> PropValue {
    let names: HashSet<_> = tokens(text).map(str::to_lowercase).collect();
    let mut selected = Vec::new();
    for option in &prop.options {
        if names.contains(&option.name.to_lowercase()) {
            selected.push(option.id.clone());
        }
    }
    match selected.len() {
        0 => PropValue::Null,
        _ => PropValue::List(selected),
    }
}

fn parsed_number(text: &str) -> Option<f64> {
    let n: f64 = if text.contains(',') {
        text.replace(',', "").parse().ok()?
    } else {
        text.parse().ok()?
    };
    n.is_finite().then_some(n)
}

fn number_fragment(text: &str) -> Option<f64> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"-?[0-9][0-9,]*(?:\.[0-9]+)?").unwrap());
    parsed_number(NUMBER.find(text)?.as_str())
}

fn text_value(text: String) -> PropValue {
    if text.is_empty() {
        PropValue::Null
    } else {
        PropValue::Text(text)
    }
}

pub fn convert_value(from: &PropDef, to: &PropDef, value: &PropValue) -> PropValue {
    use PropType::{
        Button, Checkbox, Created, Date, Edited, Formula, Id, MultiSelect, Number, Relation,
        Rollup, Select, Text, Url,
    };
    if matches!(value, PropValue::Null)
        || matches!(to.kind, Formula | Created | Edited | Rollup | Button)
    {
        return PropValue::Null;
    }
    match (to.kind, value) {
        (Number, PropValue::Number(_)) | (Checkbox, PropValue::Bool(_)) => return value.clone(),
        _ => {}
    }
    let shown = format_value(Some(from), value);
    match to.kind {
        Text | Url | Id => text_value(shown),
        Number => number_fragment(&shown).map_or(PropValue::Null, PropValue::Number),
        Date => calendar_day(shown.trim()).map_or(PropValue::Null, PropValue::Text),
        Checkbox => PropValue::Bool(matches!(
            shown.trim().to_ascii_lowercase().as_str(),
            "true" | "yes" | "x" | "1"
        )),
        Select => tokens(&shown)
            .next()
            .map_or(PropValue::Null, |s| select(to, s)),
        MultiSelect => multi_select(to, &shown),
        Relation if !shown.is_empty() => {
            PropValue::List(tokens(&shown).map(str::to_owned).collect())
        }
        _ => PropValue::Null,
    }
}

pub fn options_from_values(
    source: &PropDef,
    cells: &[PropValue],
    mint: &mut dyn FnMut() -> String,
) -> Vec<SelectOption> {
    let mut used = HashSet::new();
    let mut options = Vec::new();
    for cell in cells {
        for token in tokens(&format_value(Some(source), cell)) {
            if used.insert(token.to_lowercase()) {
                options.push(new_option(token, options.len(), mint));
            }
        }
    }
    options
}

fn checkbox_word(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

pub fn parse_cell_value(prop: &PropDef, raw: &str) -> PropValue {
    let text = raw.trim();
    if text.is_empty() {
        return PropValue::Null;
    }
    match prop.kind {
        PropType::Number => parsed_number(text).map_or(PropValue::Null, PropValue::Number),
        PropType::Date => calendar_day(text).map_or(PropValue::Null, PropValue::Text),
        PropType::Checkbox => PropValue::Bool(checkbox_word(text) == Some(true)),
        PropType::Select => select(prop, text),
        PropType::MultiSelect => multi_select(prop, text),
        _ => PropValue::Text(text.into()),
    }
}

pub(crate) fn is_web_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !rest.is_empty()
        && !rest.contains(char::is_whitespace)
}

fn csv_kind<'a>(cells: &[&'a str]) -> (PropType, Vec<&'a str>) {
    use PropType::{Checkbox, Date, MultiSelect, Number, Select, Text, Url};
    let n = cells.len();
    let plain = |kind| (kind, Vec::new());
    if n == 0 {
        return plain(Text);
    }
    if cells.iter().all(|s| checkbox_word(s).is_some()) {
        return plain(Checkbox);
    }
    if cells.iter().all(|s| parsed_number(s).is_some()) {
        return plain(Number);
    }
    if cells.iter().all(|s| calendar_day(s).is_some()) {
        return plain(Date);
    }
    if cells.iter().all(|s| is_web_url(s)) {
        return plain(Url);
    }
    if cells.iter().any(|s| s.contains(", ")) {
        let mut total = 0;
        let options = labels(cells.iter().flat_map(|s| tokens(s)).inspect(|_| total += 1));
        if !options.is_empty() && options.len() <= 30 && (n < 4 || 2 * options.len() < total) {
            return (MultiSelect, options);
        }
    }
    if cells
        .iter()
        .all(|s| s.chars().take(41).count() <= 40 && s.split_whitespace().take(4).count() <= 3)
    {
        let options = labels(cells.iter().copied());
        if options.len() <= (3 * n / 4).clamp(2, 12) {
            return (Select, options);
        }
    }
    plain(Text)
}

pub fn database_from_table(
    heading: &[String],
    records: &[Vec<String>],
    mint: &mut dyn FnMut() -> String,
) -> DatabaseDef {
    let mut used = HashSet::new();
    let mut db = DatabaseDef::default();
    for (index, raw) in heading.iter().enumerate().skip(1) {
        let base = if raw.trim().is_empty() {
            format!("Column {}", index + 1)
        } else {
            raw.trim().into()
        };
        let mut name = base.clone();
        for suffix in 2.. {
            if !reserved_property_name(&name) && used.insert(name.to_lowercase()) {
                break;
            }
            name = format!("{base} {suffix}");
        }
        let cells: Vec<_> = records
            .iter()
            .filter_map(|r| r.get(index))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        let (kind, names) = csv_kind(&cells);
        let id = mint();
        let options = names
            .into_iter()
            .enumerate()
            .map(|(i, n)| new_option(n, i, mint))
            .collect();
        db.properties.push(PropDef {
            id,
            name,
            kind,
            options,
            ..PropDef::default()
        });
    }
    db.views = standard_views(&db, mint);
    db
}
