//! The values of an `id` property: `PREFIX-7`, or `7` when the property has no prefix. Basa assigns
//! them, one more than the highest number any row of the database holds.

use std::collections::BTreeMap;

use crate::aggregate::is_empty_cell;
use crate::model::{DatabaseDef, PageMeta, PropDef, PropType, PropValue};

/// The number of an ID value: all of it, or what follows its last `-`.
pub fn sequence(value: &PropValue) -> Option<u64> {
    match value {
        PropValue::Text(text) => {
            let digits = text
                .rsplit_once('-')
                .map_or(text.as_str(), |(_, tail)| tail);
            digits
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| digits.parse().ok())
                .flatten()
        }
        PropValue::Number(number) => number.to_string().parse().ok(),
        _ => None,
    }
}

fn formatted(prefix: Option<&str>, number: u64) -> String {
    match prefix.map(str::trim).filter(|prefix| !prefix.is_empty()) {
        Some(prefix) => format!("{prefix}-{number}"),
        None => number.to_string(),
    }
}

fn highest<'a>(values: impl Iterator<Item = &'a PropValue>) -> u64 {
    values.filter_map(sequence).max().unwrap_or(0)
}

/// Gives a new row the next ID of each `id` property of `database`, in place of anything `values`
/// holds there. `rows` are the database's other rows.
pub fn assign<'a>(
    database: &DatabaseDef,
    rows: impl Iterator<Item = &'a PageMeta> + Clone,
    values: &mut BTreeMap<String, PropValue>,
) {
    for prop in &database.properties {
        if prop.kind != PropType::Id {
            continue;
        }
        let held = rows.clone().filter_map(|row| row.properties.get(&prop.id));
        let next = formatted(prop.prefix.as_deref(), highest(held).saturating_add(1));
        values.insert(prop.id.clone(), PropValue::Text(next));
    }
}

/// What a change of schema writes in the `id` property `after`, as `(row, value)` pairs, where
/// `values` is what each row holds now, in row order. A row without a value takes the next number,
/// and a number under the property's earlier prefix (or none) moves to the new one; any other text
/// is kept. `before` is the property as it was, `None` when it is new.
pub fn rewrites(
    before: Option<&PropDef>,
    after: &PropDef,
    values: &[Option<&PropValue>],
) -> Vec<(usize, String)> {
    let earlier = before.filter(|prop| prop.kind == PropType::Id);
    if earlier.is_some_and(|prop| prop.prefix == after.prefix) {
        return Vec::new();
    }
    let prefix = after.prefix.as_deref();
    let mut last = highest(values.iter().copied().flatten());
    let mut out = Vec::new();
    for (index, value) in values.iter().enumerate() {
        match value.filter(|value| !is_empty_cell(value)) {
            None => {
                last = last.saturating_add(1);
                out.push((index, formatted(prefix, last)));
            }
            Some(value) => {
                let Some(number) = sequence(value) else {
                    continue;
                };
                let next = formatted(prefix, number);
                let moves = match value {
                    PropValue::Text(text) => {
                        *text != next
                            && (*text == number.to_string()
                                || earlier.is_some_and(|prop| {
                                    *text == formatted(prop.prefix.as_deref(), number)
                                }))
                    }
                    _ => true,
                };
                if moves {
                    out.push((index, next));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id_prop(prefix: Option<&str>) -> PropDef {
        PropDef {
            id: "key".into(),
            name: "Key".into(),
            kind: PropType::Id,
            prefix: prefix.map(str::to_owned),
            ..PropDef::default()
        }
    }

    fn text(value: &str) -> PropValue {
        PropValue::Text(value.into())
    }

    #[test]
    fn a_new_row_takes_one_more_than_the_highest_number() {
        let database = DatabaseDef {
            properties: vec![id_prop(Some("BUG"))],
            ..DatabaseDef::default()
        };
        let rows: Vec<PageMeta> = ["BUG-2", "BUG-10", "OLD-7", "note"]
            .iter()
            .enumerate()
            .map(|(n, value)| {
                let mut row = PageMeta::new(n.to_string(), None, String::new());
                row.properties.insert("key".into(), text(value));
                row
            })
            .collect();
        let mut values = BTreeMap::from([("key".into(), text("BUG-2"))]);
        assign(&database, rows.iter(), &mut values);
        assert_eq!(values["key"], text("BUG-11"));

        let mut first = BTreeMap::new();
        assign(&database, [].into_iter(), &mut first);
        assert_eq!(first["key"], text("BUG-1"));
    }

    #[test]
    fn a_new_column_numbers_blank_rows_and_keeps_other_text() {
        let held = [None, Some(text("A7b")), Some(text("4")), None];
        let values: Vec<Option<&PropValue>> = held.iter().map(Option::as_ref).collect();
        assert_eq!(
            rewrites(None, &id_prop(Some("RM")), &values),
            [
                (0, "RM-5".to_owned()),
                (2, "RM-4".to_owned()),
                (3, "RM-6".to_owned())
            ]
        );
    }

    #[test]
    fn a_new_prefix_keeps_each_number_and_an_unchanged_one_writes_nothing() {
        let held = [Some(text("BUG-3")), Some(text("OTHER-4"))];
        let values: Vec<Option<&PropValue>> = held.iter().map(Option::as_ref).collect();
        let before = id_prop(Some("BUG"));
        assert_eq!(
            rewrites(Some(&before), &id_prop(Some("ISSUE")), &values),
            [(0, "ISSUE-3".to_owned())]
        );
        assert_eq!(
            rewrites(Some(&before), &id_prop(None), &values),
            [(0, "3".to_owned())]
        );
        assert!(rewrites(Some(&before), &before, &[None]).is_empty());
    }
}
