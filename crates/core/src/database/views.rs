use std::collections::BTreeMap;

use serde::Serialize;

use super::group::{Bucket, board_buckets};
use super::number_format::format_aggregate;
use super::query::{natural_cmp, visible_refs};
use super::schema::property;
use super::{TITLE_PROP, format_value, result_type};
use crate::aggregate::{self, aggregate, is_empty_cell};
use crate::daily::Date;
use crate::formula::{Formulas, Moment, parse_moment};
use crate::model::{DatabaseDef, PageMeta, PropDef, PropValue, ViewDef};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CalcCell {
    pub function: String,
    pub value: PropValue,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartPoint {
    pub key: Option<String>,
    pub label: String,
    pub color: String,
    pub value: PropValue,
    pub text: String,
    /// The number of contributing rows, regardless of how many Y values were usable.
    pub count: usize,
    /// Row ids in the filtered view's order.
    pub rows: Vec<String>,
}

/// The chart configuration echoed back alongside its projected data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartSeries {
    pub kind: String,
    pub x: String,
    /// Calculation applied to the rows in each bucket.
    pub function: String,
    pub points: Vec<ChartPoint>,
}

#[derive(Clone, Copy)]
struct Column<'a> {
    id: &'a str,
    prop: Option<&'a PropDef>,
    kind: &'static str,
}

impl<'a> Column<'a> {
    fn get(db: &'a DatabaseDef, id: &'a str) -> Result<Self, String> {
        if id == TITLE_PROP {
            return Ok(Self {
                id,
                prop: None,
                kind: "title",
            });
        }
        let prop = property(db, id).ok_or_else(|| format!("There is no property {id}"))?;
        Ok(Self {
            id,
            prop: Some(prop),
            kind: result_type(prop),
        })
    }
}

fn calculate(
    fx: &Formulas,
    function: &str,
    column: Option<Column<'_>>,
    rows: &[&PageMeta],
) -> Result<(PropValue, String), String> {
    let cells: Vec<_> = rows
        .iter()
        .map(|row| column.map_or(PropValue::Null, |c| fx.cell(row, c.id)))
        .collect();
    let prop = column.and_then(|c| c.prop);
    let value = aggregate(function, column.map(|c| c.kind), prop, &cells)?;
    let text = format_aggregate(function, prop, &value);
    Ok((value, text))
}

pub fn calc_values(
    view: &ViewDef,
    schema: &DatabaseDef,
    candidates: &[PageMeta],
    day: &str,
) -> BTreeMap<String, CalcCell> {
    calc_values_with(&Formulas::new(schema, day), view, candidates)
}

pub fn calc_values_with(
    fx: &Formulas,
    view: &ViewDef,
    rows: &[PageMeta],
) -> BTreeMap<String, CalcCell> {
    let Some(calcs) = view.calcs.as_ref().filter(|map| !map.is_empty()) else {
        return BTreeMap::new();
    };
    let visible = visible_refs(fx, rows, view);
    calcs
        .iter()
        .map(|(id, function)| {
            let output = Column::get(fx.definition(), id)
                .and_then(|c| calculate(fx, function, Some(c), &visible));
            let (value, text, error) = match output {
                Ok((value, text)) => (value, text, None),
                Err(message) => (PropValue::Null, String::new(), Some(message)),
            };
            (
                id.clone(),
                CalcCell {
                    function: function.clone(),
                    value,
                    text,
                    error,
                },
            )
        })
        .collect()
}

fn month_key(value: &PropValue, millis: bool) -> Option<String> {
    let moment = match value {
        PropValue::Text(text) => {
            parse_moment(text.split_once('/').map_or(text, |(first, _)| first))?
        }
        PropValue::Number(n) if millis => Moment::from_millis(*n),
        _ => return None,
    };
    let date = Date::from_days(moment.days);
    Some(format!("{:04}-{:02}", date.year, date.month))
}

fn chart_buckets<'a>(fx: &Formulas, x: Column<'_>, rows: &[&'a PageMeta]) -> Vec<Bucket<'a>> {
    if matches!(x.kind, "select" | "multiSelect" | "checkbox") {
        return board_buckets(fx, rows.iter().copied(), x.prop);
    }
    let mut groups: BTreeMap<String, Vec<&PageMeta>> = BTreeMap::new();
    let name = x.prop.map_or("title", |p| p.name.as_str());
    let mut missing = Bucket::unassigned(name);
    for &row in rows {
        let cell = fx.cell(row, x.id);
        let mut used = false;
        let mut put = |key: String| {
            if !key.is_empty() {
                let members = groups.entry(key).or_default();
                if members.last().is_none_or(|prev| !std::ptr::eq(*prev, row)) {
                    members.push(row);
                }
                used = true;
            }
        };
        match x.kind {
            "date" | "created" | "edited" => {
                if let Some(month) = month_key(&cell, x.kind != "date") {
                    put(month);
                }
            }
            _ => match cell {
                PropValue::List(items) => {
                    for text in items {
                        put(format_value(x.prop, &PropValue::Text(text)));
                    }
                }
                _ if !is_empty_cell(&cell) => put(format_value(x.prop, &cell)),
                _ => {}
            },
        }
        if !used {
            missing.rows.push(row);
        }
    }
    let mut buckets: Vec<_> = groups
        .into_iter()
        .map(|(label, rows)| Bucket {
            key: Some(label.clone()),
            label,
            color: "gray".into(),
            rows,
        })
        .collect();
    buckets.sort_by(|a, b| natural_cmp(&a.label, &b.label));
    if !missing.rows.is_empty() {
        buckets.insert(0, missing);
    }
    buckets
}

pub fn chart_series(
    view: &ViewDef,
    schema: &DatabaseDef,
    candidates: &[PageMeta],
    day: &str,
) -> Result<ChartSeries, String> {
    chart_series_with(&Formulas::new(schema, day), view, candidates)
}

pub fn chart_series_with(
    fx: &Formulas,
    view: &ViewDef,
    candidates: &[PageMeta],
) -> Result<ChartSeries, String> {
    let chart = view.chart.as_ref().ok_or("The view has no chart")?;
    let x = Column::get(fx.definition(), &chart.x)?;
    let function = &chart.y.function;
    if !aggregate::is_function(function) {
        return Err(format!("{function} is not a calculation"));
    }
    let y = match &chart.y.property {
        Some(id) => Some(Column::get(fx.definition(), id)?),
        None if function == "countAll" => None,
        None => return Err(format!("{function} needs a property to calculate over")),
    };
    let visible = visible_refs(fx, candidates, view);
    let mut points = Vec::new();
    for bucket in chart_buckets(fx, x, &visible) {
        let count = bucket.rows.len();
        if count == 0 && (chart.hide_empty || bucket.key.is_none()) {
            continue;
        }
        let (value, text) = calculate(fx, function, y, &bucket.rows)?;
        points.push(ChartPoint {
            key: bucket.key,
            label: bucket.label,
            color: bucket.color,
            value,
            text,
            count,
            rows: bucket.rows.into_iter().map(|row| row.id.clone()).collect(),
        });
    }
    if chart.sort == "value" {
        points.sort_by(|a, b| match (&a.value, &b.value) {
            (PropValue::Number(a), PropValue::Number(b)) => {
                b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal)
            }
            (PropValue::Number(_), _) => std::cmp::Ordering::Less,
            (_, PropValue::Number(_)) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
    }
    Ok(ChartSeries {
        kind: chart.kind.clone(),
        x: chart.x.clone(),
        function: function.clone(),
        points,
    })
}
