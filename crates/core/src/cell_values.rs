//! Resolve the value shown by a database cell.
use crate::db_actions::is_reverse_relation;
use crate::model::{DatabaseDef, PageMeta, PropDef, PropType, PropValue};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Computed = BTreeMap<String, BTreeMap<String, Value>>;

pub fn is_computed_cell(prop: &PropDef) -> bool {
    matches!(prop.kind, PropType::Formula | PropType::Rollup) || is_reverse_relation(prop)
}

pub fn has_computed(database: &DatabaseDef) -> bool {
    database.properties.iter().any(is_computed_cell)
}

pub(crate) fn prop_json(value: &PropValue) -> Value {
    match value {
        PropValue::Null => Value::Null,
        PropValue::Bool(b) => Value::Bool(*b),
        PropValue::Number(n) => Value::from(*n),
        PropValue::Text(text) => Value::String(text.clone()),
        PropValue::List(items) => Value::Array(items.iter().cloned().map(Value::String).collect()),
    }
}

pub(crate) fn stored_json(row: &PageMeta, prop_id: &str) -> Value {
    row.properties.get(prop_id).map_or(Value::Null, prop_json)
}

pub fn cell_value(prop: &PropDef, row: &PageMeta, computed: Option<&Computed>) -> Value {
    if is_computed_cell(prop) {
        return computed
            .and_then(|values| values.get(&row.id))
            .and_then(|cells| cells.get(&prop.id))
            .cloned()
            .unwrap_or(Value::Null);
    }
    match prop.kind {
        PropType::Created => Value::from(row.created_at),
        PropType::Edited => Value::from(row.updated_at),
        PropType::Button => Value::Null,
        _ => stored_json(row, &prop.id),
    }
}

pub fn cell_values(
    database: &DatabaseDef,
    rows: &[PageMeta],
    computed: Option<&Computed>,
) -> Computed {
    rows.iter()
        .map(|row| {
            let values = database
                .properties
                .iter()
                .map(|prop| (prop.id.clone(), cell_value(prop, row, computed)))
                .collect();
            (row.id.clone(), values)
        })
        .collect()
}

#[cfg(test)]
mod tests;
