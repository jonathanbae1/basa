use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use super::group::{Bucket, board_buckets};
use super::number_format::format_aggregate;
use super::query::{natural_cmp, visible_refs};
use super::schema::property;
use super::{TITLE_PROP, format_value, result_type};
use crate::aggregate::{self, aggregate, is_empty_cell};
use crate::daily::{Date, date_key};
use crate::formula::{Formulas, Moment, parse_moment};
use crate::model::{ChartAnimate, ChartDef, DatabaseDef, PageMeta, PropDef, PropValue, ViewDef};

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
    /// A scatter or bubble point is one row: its two numbers, and for a bubble the third.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
}

/// One series of a chart grouped by a second property: the group, and its value in every group of
/// `x` (the same groups, in the same order, as `ChartSeries::points`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartGroup {
    pub key: Option<String>,
    pub label: String,
    pub color: String,
    pub points: Vec<ChartPoint>,
}

/// The chart configuration echoed back alongside its projected data.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChartSeries {
    pub kind: String,
    pub x: String,
    /// Calculation applied to the rows in each bucket.
    pub function: String,
    /// One point per group of `x`, over all the rows; the points of a scatter or bubble chart.
    pub points: Vec<ChartPoint>,
    /// With `by` on a kind that draws series or a heatmap: the same points split by that property.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<ChartGroup>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stacked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animate: Option<ChartAnimate>,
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

/// The group of a date: its day, its week (named by the Monday), its month or its year.
fn date_group(value: &PropValue, millis: bool, group: &str) -> Option<String> {
    let moment = match value {
        PropValue::Text(text) => {
            parse_moment(text.split_once('/').map_or(text, |(first, _)| first))?
        }
        PropValue::Number(n) if millis => Moment::from_millis(*n),
        _ => return None,
    };
    let date = Date::from_days(moment.days);
    Some(match group {
        "day" => date_key(date),
        "week" => date_key(Date::from_days(
            moment.days - ((date.weekday() + 6) % 7) as i64,
        )),
        "year" => format!("{:04}", date.year),
        _ => format!("{:04}-{:02}", date.year, date.month),
    })
}

fn chart_buckets<'a>(
    fx: &Formulas,
    x: Column<'_>,
    rows: &[&'a PageMeta],
    group: &str,
) -> Vec<Bucket<'a>> {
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
                if let Some(key) = date_group(&cell, x.kind != "date", group) {
                    put(key);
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

/// The kinds that can be split into one series per group of `by`.
fn splits(kind: &str) -> bool {
    matches!(
        kind,
        "bar" | "column" | "line" | "area" | "radar" | "polar" | "heatmap"
    )
}

/// How the days of a date `x` are grouped: `month` when the chart does not say, `day` for a calendar.
fn x_group<'a>(chart: &'a ChartDef, x: Column<'_>) -> Result<&'a str, String> {
    if chart.kind != "calendar" {
        return Ok(chart.x_group.as_deref().unwrap_or("month"));
    }
    if !matches!(x.kind, "date" | "created" | "edited") {
        return Err("A calendar chart needs a date property to group by".into());
    }
    match chart.x_group.as_deref() {
        None | Some("day") => Ok("day"),
        Some(_) => Err("A calendar chart groups by day".into()),
    }
}

fn shape(chart: &ChartDef, function: &str, points: Vec<ChartPoint>) -> ChartSeries {
    ChartSeries {
        kind: chart.kind.clone(),
        x: chart.x.clone(),
        function: function.to_owned(),
        points,
        series: Vec::new(),
        stacked: chart.stacked,
        scheme: chart.scheme.clone(),
        animate: chart.animate.clone(),
    }
}

pub fn chart_series_with(
    fx: &Formulas,
    view: &ViewDef,
    candidates: &[PageMeta],
) -> Result<ChartSeries, String> {
    let chart = view.chart.as_ref().ok_or("The view has no chart")?;
    let visible = visible_refs(fx, candidates, view);
    if matches!(chart.kind.as_str(), "scatter" | "bubble") {
        return scatter_series(fx, chart, &visible);
    }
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
    let by = match chart.by.as_deref().filter(|_| splits(&chart.kind)) {
        Some(id) => Some(Column::get(fx.definition(), id)?),
        None if chart.kind == "heatmap" => {
            return Err("A heatmap needs a property to group its rows by".into());
        }
        None => None,
    };
    let group = x_group(chart, x)?;
    let mut entries = Vec::new();
    for bucket in chart_buckets(fx, x, &visible, group) {
        let count = bucket.rows.len();
        if count == 0 && (chart.hide_empty || bucket.key.is_none()) {
            continue;
        }
        let (value, text) = calculate(fx, function, y, &bucket.rows)?;
        let point = ChartPoint {
            key: bucket.key,
            label: bucket.label,
            color: bucket.color,
            value,
            text,
            count,
            rows: bucket.rows.iter().map(|row| row.id.clone()).collect(),
            x: None,
            y: None,
            size: None,
        };
        entries.push((point, bucket.rows));
    }
    if chart.sort == "value" {
        entries.sort_by(|(a, _), (b, _)| match (&a.value, &b.value) {
            (PropValue::Number(a), PropValue::Number(b)) => {
                b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal)
            }
            (PropValue::Number(_), _) => std::cmp::Ordering::Less,
            (_, PropValue::Number(_)) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
    }
    let series = match by {
        Some(by) => split_series(fx, chart, by, y, &visible, &entries)?,
        None => Vec::new(),
    };
    let mut out = shape(
        chart,
        function,
        entries.into_iter().map(|(point, _)| point).collect(),
    );
    out.series = series;
    Ok(out)
}

/// The groups of `by`, each with its value in every group of `x`: the rows of the group of `x`
/// that are also in the group of `by`.
fn split_series(
    fx: &Formulas,
    chart: &ChartDef,
    by: Column<'_>,
    y: Option<Column<'_>>,
    visible: &[&PageMeta],
    entries: &[(ChartPoint, Vec<&PageMeta>)],
) -> Result<Vec<ChartGroup>, String> {
    let mut groups = Vec::new();
    for bucket in chart_buckets(fx, by, visible, "month") {
        if bucket.rows.is_empty() && (chart.hide_empty || bucket.key.is_none()) {
            continue;
        }
        let members: HashSet<&str> = bucket.rows.iter().map(|row| row.id.as_str()).collect();
        let mut points = Vec::with_capacity(entries.len());
        for (total, rows) in entries {
            let inside: Vec<&PageMeta> = rows
                .iter()
                .copied()
                .filter(|row| members.contains(row.id.as_str()))
                .collect();
            let (value, text) = calculate(fx, &chart.y.function, y, &inside)?;
            points.push(ChartPoint {
                value,
                text,
                count: inside.len(),
                rows: inside.iter().map(|row| row.id.clone()).collect(),
                ..total.clone()
            });
        }
        groups.push(ChartGroup {
            key: bucket.key,
            label: bucket.label,
            color: bucket.color,
            points,
        });
    }
    Ok(groups)
}

/// A scatter or bubble chart has no groups: each row with a number in every property it reads is a
/// point.
fn scatter_series<'a>(
    fx: &'a Formulas,
    chart: &'a ChartDef,
    visible: &[&PageMeta],
) -> Result<ChartSeries, String> {
    let kind = chart.kind.as_str();
    let number = |id: Option<&'a str>, role: &str| -> Result<Column<'a>, String> {
        let missing = || format!("A {kind} chart needs a number property for {role}");
        let column = Column::get(fx.definition(), id.ok_or_else(missing)?)?;
        if column.kind == "number" {
            Ok(column)
        } else {
            Err(missing())
        }
    };
    let x = number(Some(&chart.x), "x")?;
    let y = number(chart.y.property.as_deref(), "y")?;
    let size = if kind == "bubble" {
        Some(number(chart.size.as_deref(), "size")?)
    } else {
        None
    };
    let read = |row: &PageMeta, column: Column<'_>| match fx.cell(row, column.id) {
        PropValue::Number(n) if n.is_finite() => Some(n),
        _ => None,
    };
    let mut points = Vec::new();
    for row in visible {
        let (Some(px), Some(py)) = (read(row, x), read(row, y)) else {
            continue;
        };
        let size = match size {
            Some(column) => match read(row, column) {
                Some(n) => Some(n),
                None => continue,
            },
            None => None,
        };
        let value = PropValue::Number(py);
        points.push(ChartPoint {
            key: Some(row.id.clone()),
            label: row.title.clone(),
            color: "gray".into(),
            text: format_value(y.prop, &value),
            value,
            count: 1,
            rows: vec![row.id.clone()],
            x: Some(px),
            y: Some(py),
            size,
        });
    }
    Ok(shape(chart, &chart.y.function, points))
}
