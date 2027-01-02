//! Read and write the frontmatter fields that act as values on a template page.
use crate::frontmatter::{find_key, js_number_to_string};
use crate::model::{DatabaseDef, PropDef, PropType, PropValue};
use crate::properties::{RowFields, adopt_rows};
use serde::Serialize;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct TemplateValues {
    pub database: DatabaseDef,
    pub properties: BTreeMap<String, PropValue>,
    pub extra: Map<String, Value>,
}

/// Whether a template leaves this property to each page made from it.
pub fn is_computed(prop: &PropDef) -> bool {
    matches!(
        prop.kind,
        PropType::Formula | PropType::Created | PropType::Edited | PropType::Id
    )
}

pub fn read_template_values(database: &DatabaseDef, extra: &Map<String, Value>) -> TemplateValues {
    let row = RowFields {
        extra: extra.clone(),
        ..RowFields::default()
    };
    let mut number = 0;
    let adoption = adopt_rows(
        database,
        std::slice::from_ref(&row),
        &mut || {
            number += 1;
            format!("template-option-{number}")
        },
        &[],
    );
    let fields = adoption.rows.into_iter().next().unwrap_or(row);
    TemplateValues {
        database: adoption.database,
        properties: fields.properties,
        extra: fields.extra,
    }
}

fn text(value: &PropValue) -> Option<Cow<'_, str>> {
    match value {
        PropValue::Text(s) if !s.is_empty() => Some(Cow::Borrowed(s)),
        PropValue::List(ids) if !ids.is_empty() => Some(Cow::Owned(ids.join(","))),
        PropValue::Number(n) => Some(Cow::Owned(js_number_to_string(*n))),
        PropValue::Bool(b) => Some(Cow::Borrowed(if *b { "true" } else { "false" })),
        _ => None,
    }
}

fn options<'a>(prop: &'a PropDef, value: &'a PropValue) -> impl Iterator<Item = Value> + 'a {
    let ids = match value {
        PropValue::Text(id) if !id.is_empty() => std::slice::from_ref(id),
        PropValue::List(ids) => ids,
        _ => &[],
    };
    ids.iter()
        .filter_map(|id| prop.options.iter().find(|o| o.id == *id))
        .map(|option| Value::String(option.name.clone()))
}

fn array(values: Vec<Value>) -> Option<Value> {
    (!values.is_empty()).then_some(Value::Array(values))
}

fn frontmatter_value(prop: &PropDef, value: &PropValue) -> Option<Value> {
    match prop.kind {
        PropType::Select => options(prop, value).next(),
        PropType::MultiSelect => array(options(prop, value).collect()),
        PropType::Number => match value {
            PropValue::Number(n) if n.is_finite() => Some(Value::from(*n)),
            _ => None,
        },
        PropType::Checkbox => matches!(value, PropValue::Bool(true)).then_some(Value::Bool(true)),
        PropType::Relation => {
            let link = |s: &str| Value::String(format!("[[{s}]]"));
            match value {
                PropValue::List(links) => array(
                    links
                        .iter()
                        .filter(|s| !s.is_empty())
                        .map(|s| link(s))
                        .collect(),
                ),
                _ => text(value).map(|s| Value::Array(vec![link(&s)])),
            }
        }
        _ => text(value).map(|s| Value::String(s.into_owned())),
    }
}

pub fn write_template_value(
    database: &DatabaseDef,
    extra: &Map<String, Value>,
    prop_id: &str,
    value: &PropValue,
) -> Map<String, Value> {
    let mut next = extra.clone();
    let Some(prop) = database
        .properties
        .iter()
        .find(|p| p.id == prop_id)
        .filter(|p| !is_computed(p))
    else {
        return next;
    };
    let key = find_key(extra, &prop.name).unwrap_or(&prop.name);
    if let Some(value) = frontmatter_value(prop, value) {
        next.insert(key.to_owned(), value);
    } else {
        next.shift_remove(key);
    }
    next
}

#[cfg(test)]
mod tests;
