use std::borrow::Cow;

use super::number_format::{format_number, format_rollup};
use super::result_type;
use crate::formula::{DateValue, Moment, format_moment};
use crate::model::{PropDef, PropType, PropValue};

pub(super) fn plain(value: &PropValue) -> Cow<'_, str> {
    match value {
        PropValue::Null => Cow::Borrowed(""),
        PropValue::Text(text) => Cow::Borrowed(text),
        PropValue::Bool(true) => Cow::Borrowed("true"),
        PropValue::Bool(false) => Cow::Borrowed("false"),
        PropValue::List(items) => Cow::Owned(items.join(", ")),
        PropValue::Number(n) => Cow::Owned(n.to_string()),
    }
}

fn option_name<'a>(prop: &'a PropDef, id: &str) -> Option<&'a str> {
    prop.options
        .iter()
        .find(|o| o.id == id)
        .map(|o| o.name.as_str())
}

pub(super) fn date_text(raw: &str, pattern: Option<&str>) -> String {
    let Some(DateValue { start, end }) = DateValue::parse(raw) else {
        return raw.into();
    };
    let show = |moment: Moment| pattern.map_or_else(|| moment.text(), |p| format_moment(moment, p));
    match end {
        Some(end) => format!("{} → {}", show(start), show(end)),
        None if pattern.is_some() => show(start),
        None => raw.into(),
    }
}

pub fn format_value(prop: Option<&PropDef>, value: &PropValue) -> String {
    let Some(p) = prop else {
        return plain(value).into_owned();
    };
    if matches!(value, PropValue::Null) {
        return String::new();
    }
    use PropType::{
        Button, Checkbox, Created, Date, Edited, Formula, MultiSelect, Number, Rollup, Select,
    };
    match (p.kind, value) {
        (Button, _) => String::new(),
        (Select, PropValue::Text(id)) => option_name(p, id).unwrap_or_default().into(),
        (MultiSelect, PropValue::List(ids)) => ids
            .iter()
            .filter_map(|id| option_name(p, id))
            .collect::<Vec<_>>()
            .join(", "),
        (Select | MultiSelect, _) => String::new(),
        (Checkbox, _) | (Formula, PropValue::Bool(_)) => if *value == PropValue::Bool(true) {
            "Yes"
        } else {
            "No"
        }
        .into(),
        (Rollup, _) if p.rollup.is_some() => format_rollup(p, value),
        (Number | Formula, PropValue::Number(n)) => format_number(*n, p),
        (Created | Edited, PropValue::Number(ms)) => format_moment(
            Moment::from_millis(*ms),
            p.date_format.as_deref().unwrap_or("YYYY-MM-DD HH:mm"),
        ),
        (Date | Formula, PropValue::Text(text)) if result_type(p) == "date" => {
            date_text(text, p.date_format.as_deref())
        }
        _ => plain(value).into_owned(),
    }
}
