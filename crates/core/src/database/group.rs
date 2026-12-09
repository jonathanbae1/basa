use super::result_type;
use super::schema::property;
use crate::formula::Formulas;
use crate::model::{DatabaseDef, PageMeta, PropDef, PropValue, ViewDef};

/// One group of the candidates it was made from: the rows are borrowed, never copied.
#[derive(Debug, Clone)]
pub struct RowGroup<'a> {
    pub label: String,
    pub key: Option<String>,
    pub hidden: bool,
    pub color: String,
    pub rows: Vec<&'a PageMeta>,
}

pub(super) struct Bucket<'a> {
    pub key: Option<String>,
    pub label: String,
    pub color: String,
    pub rows: Vec<&'a PageMeta>,
}

impl Bucket<'_> {
    pub fn new(key: Option<&str>, label: &str, color: &str) -> Self {
        Self {
            key: key.map(str::to_owned),
            label: label.into(),
            color: color.into(),
            rows: Vec::new(),
        }
    }

    pub fn unassigned(name: &str) -> Self {
        Self {
            key: None,
            label: format!("No {}", name.to_lowercase()),
            color: "gray".into(),
            rows: Vec::new(),
        }
    }

    fn key_or_empty(&self) -> &str {
        self.key.as_deref().unwrap_or_default()
    }
}

pub(super) fn board_buckets<'a>(
    fx: &Formulas,
    rows: impl Iterator<Item = &'a PageMeta>,
    prop: Option<&PropDef>,
) -> Vec<Bucket<'a>> {
    let Some(prop) = prop else {
        let mut all = Bucket::new(None, "All", "gray");
        all.rows.extend(rows);
        return vec![all];
    };
    let mut none = Bucket::unassigned(&prop.name);
    match result_type(prop) {
        "checkbox" => {
            let mut buckets = [
                Bucket::new(Some("false"), "Not checked", "gray"),
                Bucket::new(Some("true"), "Checked", "green"),
            ];
            for row in rows {
                let i = usize::from(fx.cell(row, &prop.id) == PropValue::Bool(true));
                buckets[i].rows.push(row);
            }
            Vec::from(buckets)
        }
        "select" | "multiSelect" => {
            let mut options: Vec<_> = prop
                .options
                .iter()
                .map(|o| Bucket::new(Some(&o.id), &o.name, &o.color))
                .collect();
            for row in rows {
                let cell = fx.cell(row, &prop.id);
                let mut matched = false;
                for (option, bucket) in prop.options.iter().zip(&mut options) {
                    let belongs = match &cell {
                        PropValue::Text(id) => id == &option.id,
                        PropValue::List(ids) => ids.contains(&option.id),
                        _ => false,
                    };
                    if belongs {
                        matched = true;
                        bucket.rows.push(row);
                    }
                }
                if !matched {
                    none.rows.push(row);
                }
            }
            std::iter::once(none).chain(options).collect()
        }
        _ => {
            none.rows.extend(rows);
            vec![none]
        }
    }
}

pub fn group_rows<'a>(
    candidates: &'a [PageMeta],
    field: Option<&str>,
    schema: &DatabaseDef,
    day: &str,
    presentation: Option<&ViewDef>,
) -> Vec<RowGroup<'a>> {
    group_rows_with(&Formulas::new(schema, day), candidates, field, presentation)
}

pub fn group_rows_with<'a>(
    fx: &Formulas,
    candidates: &'a [PageMeta],
    field: Option<&str>,
    presentation: Option<&ViewDef>,
) -> Vec<RowGroup<'a>> {
    let prop = field.and_then(|id| property(fx.definition(), id));
    let mut buckets = board_buckets(fx, candidates.iter(), prop);
    if let Some(order) = presentation.and_then(|v| v.group_order.as_ref()) {
        buckets.sort_by_key(
            |g| match order.iter().position(|id| id == g.key_or_empty()) {
                Some(i) => (1, i),
                None if g.key.is_none() => (0, 0),
                None => (2, 0),
            },
        );
    }
    buckets
        .into_iter()
        .map(|g| {
            let hidden = presentation
                .is_some_and(|v| v.group_hidden.iter().any(|id| id == g.key_or_empty()));
            RowGroup {
                key: g.key,
                label: g.label,
                color: g.color,
                rows: g.rows,
                hidden,
            }
        })
        .collect()
}
