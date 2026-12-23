//! Questions about the records of one database: which match, how many, in what groups, and what their values add up to.
//!
//! The values, comparisons, groups and calculations are the ones of `basa_core::database`, as the app shows them. What
//! is added here is what an answer needs to be relied on:
//!
//! - A value that does not fit its column (`next Tuesday` in a date column) reads as empty in the app. Here it is
//!   neither empty nor a match: a rule on it is undecided, and a record that stays undecided is left out and said to be
//!   (`Gap::Undetermined`).
//! - Classes are filters the caller names, such as confirmed and scheduled. A record counts for a class only when it
//!   matches that one alone; the others are counted apart, so that no uncertain record is in a sure count.
//! - A value the app reads only in part (two states in a select, `2026-07-01 or 2026-07-08` in a date column) does not
//!   fit either.
//! - The options of a column are those of the database's own file, then those that permitted records hold, by name. The
//!   index also has the ones found in rows out of scope, and its order tells of them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use basa_core::aggregate;
use basa_core::cell_values::is_computed_cell;
use basa_core::database::{self, TITLE_PROP, result_type};
use basa_core::formula::Formulas;
use basa_core::frontmatter::find_key;
use basa_core::load::is_valid_date;
use basa_core::model::{
    ChartDef, ChartY, DatabaseDef, FilterRule, PageMeta, PropDef, PropType, PropValue, SortRule,
    ViewDef,
};
use basa_core::ops::RejectCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::budget::{Cut, Fit};
use super::map::Walk;
use super::{
    Fingerprint, Listing, PageRequest, Reader, Result, RetrievalError, Skip, Skipped, SourceRef,
};
use crate::session::PageRef;

/// What a rule can ask of a value. `unreadable` finds the values that do not fit their column.
pub const FILTER_OPS: &[&str] = &[
    "contains",
    "notContains",
    "is",
    "isNot",
    "empty",
    "notEmpty",
    "gt",
    "lt",
    "gte",
    "lte",
    "checked",
    "unchecked",
    "unreadable",
];

/// The calculations by the names a caller uses, each with its name in `basa_core::aggregate`.
pub const AGGREGATE_FNS: &[(&str, &str)] = &[
    ("count", "countAll"),
    ("count_values", "countValues"),
    ("sum", "sum"),
    ("min", "min"),
    ("max", "max"),
    ("avg", "average"),
    ("earliest", "earliest"),
    ("latest", "latest"),
];

/// Days a date rule can name instead of a value.
const RELATIVE_DAYS: &[&str] = &[
    "today",
    "yesterday",
    "tomorrow",
    "weekAgo",
    "weekAhead",
    "monthAgo",
    "monthAhead",
];

/// Databases named in an error, so that the next call can name one.
const SUGGESTIONS: usize = 20;

/// A database, by reference or by its exact title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Name {
    Page(PageRef),
    Title(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub name: Name,
    /// Only a database somewhere below this page.
    pub within: Option<PageRef>,
}

/// `{"all": [..]}`, `{"any": [..]}` or a rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Filter {
    All { all: Vec<Filter> },
    Any { any: Vec<Filter> },
    Rule(Rule),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// A column's name, or `title`.
    pub property: String,
    /// One of `FILTER_OPS`.
    pub op: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub value: Value,
    /// A day relative to `Selection::today`, instead of `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub name: String,
    pub filter: Filter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sort {
    pub property: String,
    pub dir: Direction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calculation {
    pub property: String,
    /// A name in `AGGREGATE_FNS`.
    #[serde(rename = "fn")]
    pub function: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateUnit {
    Day,
    Week,
    Month,
    Year,
}

impl DateUnit {
    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }
}

/// Which records a question is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub database: Target,
    /// A saved view: its filters, and its order when the request gives none.
    pub view: Option<String>,
    pub filter: Option<Filter>,
    pub classes: Vec<Class>,
    /// The caller's local day, `YYYY-MM-DD`.
    pub today: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowsRequest {
    pub selection: Selection,
    /// The columns to give. None: only the source of each record.
    pub select: Vec<String>,
    pub sort: Vec<Sort>,
    pub aggregate: Vec<Calculation>,
    pub page: PageRequest,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupsRequest {
    pub selection: Selection,
    pub by: String,
    /// For a date column; a month when not given.
    pub date_unit: Option<DateUnit>,
    /// The groups with the most records first, instead of the column's own order.
    pub largest_first: bool,
    pub aggregate: Vec<Calculation>,
    pub page: PageRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindRequest {
    /// Text the title contains, in any case.
    pub title: Option<String>,
    pub within: Option<PageRef>,
    pub page: PageRequest,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub source: SourceRef,
    /// The titles of the pages above it, the outermost first, as far as the caller may read them.
    pub trail: Vec<String>,
}

/// One page of the matching records, with what holds for all of them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rows {
    pub database: SourceRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Classes>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aggregates: Vec<Aggregate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<Unreadable>,
    #[serde(flatten)]
    pub records: Listing<Row>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub source: SourceRef,
    /// The selected columns by name. `null` is a missing value; one that does not fit is in `unreadable` instead.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub values: Map<String, Value>,
    /// Values as written that do not fit their column, of every column the question uses.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub unreadable: Map<String, Value>,
    /// The classes it matches, when the question names any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Vec<String>>,
    /// The classes that an unreadable value leaves open.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub undetermined: Vec<String>,
    /// The record is itself a database.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_database: bool,
}

/// One page of the groups of the matching records.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Groups {
    pub database: SourceRef,
    /// The matching records, in a group or not.
    pub records: usize,
    /// Records with several values are in several groups, so the counts add up to more than `records`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub overlapping: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Classes>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aggregates: Vec<Aggregate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<Unreadable>,
    #[serde(flatten)]
    pub groups: Listing<Group>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// `None`: the records without a value.
    pub key: Option<String>,
    pub count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Classes>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aggregates: Vec<Aggregate>,
}

/// How records fall into the classes. The counts, `several`, `none` and `undetermined` add up to all of them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Classes {
    pub counts: Vec<ClassCount>,
    pub several: usize,
    pub none: usize,
    pub undetermined: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClassCount {
    pub name: String,
    /// Records that match this class and no other.
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aggregates: Vec<Aggregate>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Aggregate {
    pub property: String,
    #[serde(rename = "fn")]
    pub function: &'static str,
    pub value: Value,
    /// Records with a value in the column.
    pub values: usize,
    /// Records whose value does not fit the column, and is not in `value`.
    #[serde(skip_serializing_if = "is_zero")]
    pub unreadable: usize,
}

/// Records whose value in a column does not fit it, among those that match or may match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unreadable {
    pub property: String,
    pub records: usize,
}

impl Cut for Found {}
impl Cut for Row {}
impl Cut for Group {}

impl Fit for Rows {
    type Item = Row;

    fn listing(&mut self) -> &mut Listing<Row> {
        &mut self.records
    }
}

impl Fit for Groups {
    type Item = Group;

    fn listing(&mut self) -> &mut Listing<Group> {
        &mut self.groups
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The databases the caller may read, at any depth, in title order.
pub fn find(reader: &Reader, request: &FindRequest) -> Result<Listing<Found>> {
    let within = within_id(reader, request.within.as_ref())?;
    let mut walk = Walk::new(reader);
    let wanted = request.title.as_deref().map(str::to_lowercase);
    let mut found = databases(&mut walk, within, |page| {
        wanted
            .as_deref()
            .is_none_or(|text| page.display_title().to_lowercase().contains(text))
    });
    found.sort_by_cached_key(|page| (page.display_title().to_lowercase(), page.id.as_str()));

    let mut result = Fingerprint::new(&["database.find", &json!([wanted, within]).to_string()]);
    for page in &found {
        result.record(&page.id, revision(reader, page), "");
    }
    let window = request.page.window(found.len(), result)?;
    let items = found[window.range()]
        .iter()
        .map(|page| Found {
            source: reader.source(page),
            trail: trail(reader, &walk, page, within),
        })
        .collect();
    Ok(Listing::new(window, items, walk.gaps(within)))
}

pub fn rows(reader: &Reader, request: &RowsRequest) -> Result<Rows> {
    let records = Records::open(reader, &request.selection)?;
    let mut table = Table::new(reader, &records);
    let question = Question::new(&mut table, &request.selection, &request.aggregate)?;
    let select = request
        .select
        .iter()
        .map(|name| table.column(name, "select"))
        .collect::<Result<Vec<_>>>()?;
    let sorts = if request.sort.is_empty() {
        question.view_sorts.clone()
    } else {
        request
            .sort
            .iter()
            .map(|sort| {
                Ok(SortRule {
                    prop: table.column(&sort.property, "sort")?.id().to_owned(),
                    dir: match sort.dir {
                        Direction::Asc => "asc",
                        Direction::Desc => "desc",
                    }
                    .to_owned(),
                })
            })
            .collect::<Result<_>>()?
    };
    let fx = table.formulas(&request.selection.today)?;
    let mut hits = question.answer(&mut table, &fx);
    if !sorts.is_empty() {
        hits = sorted(&fx, hits, sorts);
    }

    let asked = json!([
        request.selection.view,
        request.selection.filter,
        request.selection.classes,
        request.select,
        request.sort,
        request.aggregate,
    ]);
    let mut result = table.fingerprint("database.rows", &asked, &request.selection.today);
    for hit in &hits {
        let key = table.computed_key(&fx, hit.row);
        result.record(&hit.row.id, revision(reader, hit.row), &key);
    }
    let window = request.page.window(hits.len(), result)?;
    let items = hits[window.range()]
        .iter()
        .map(|hit| {
            let unreadable: Map<_, _> = table
                .used
                .values()
                .filter_map(|&prop| Some((prop.name.clone(), table.misfit(&fx, hit.row, prop)?)))
                .collect();
            Row {
                source: reader.source(hit.row),
                values: select
                    .iter()
                    .filter(|column| !unreadable.contains_key(column.name()))
                    .map(|column| (column.name().to_owned(), column.shown(&fx, hit.row)))
                    .collect(),
                unreadable,
                classes: question.names(&hit.matches),
                undetermined: question.names(&hit.open).unwrap_or_default(),
                is_database: hit.row.database.is_some(),
            }
        })
        .collect();
    Ok(Rows {
        database: reader.source(table.meta),
        classes: question.classes(&table, &fx, &hits),
        aggregates: question.aggregates(&table, &fx, &hits),
        unreadable: table.unreadable(),
        records: Listing::new(window, items, table.gaps()),
    })
}

pub fn groups(reader: &Reader, request: &GroupsRequest) -> Result<Groups> {
    let records = Records::open(reader, &request.selection)?;
    let mut table = Table::new(reader, &records);
    let question = Question::new(&mut table, &request.selection, &request.aggregate)?;
    let by = table.column(&request.by, "by")?;
    let is_date = matches!(by.kind(), "date" | "created" | "edited");
    if request.date_unit.is_some() && !is_date {
        return Err(RetrievalError::bad_argument(
            "date_unit",
            format!("{} is not a date column", by.name()),
        ));
    }
    if by.kind() == "button" {
        return Err(RetrievalError::bad_argument(
            "by",
            format!("{} has no values", by.name()),
        ));
    }
    let fx = table.formulas(&request.selection.today)?;
    let hits = question.answer(&mut table, &fx);

    // a value that does not fit would stand among the records without one
    let mut placed = Vec::with_capacity(hits.len());
    for hit in &hits {
        if by
            .prop
            .is_some_and(|prop| table.misfit(&fx, hit.row, prop).is_some())
        {
            table.undetermined.insert(&hit.row.id);
        } else {
            placed.push(hit.row.clone());
        }
    }
    let chart = ViewDef {
        chart: Some(ChartDef {
            kind: "bar".to_owned(),
            x: by.id().to_owned(),
            x_group: request.date_unit.map(|unit| unit.name().to_owned()),
            y: ChartY {
                function: "countAll".to_owned(),
                property: None,
            },
            sort: if request.largest_first { "value" } else { "" }.to_owned(),
            hide_empty: true,
            ..ChartDef::default()
        }),
        ..ViewDef::default()
    };
    let points = database::chart_series_with(&fx, &chart, &placed)
        .map_err(|message| RetrievalError::bad_argument("by", message))?
        .points;
    // a checkbox's label is a sentence; an option's key is an id that changes
    let is_checkbox = by.kind() == "checkbox";

    let asked = json!([
        request.selection.view,
        request.selection.filter,
        request.selection.classes,
        request.by,
        request.date_unit,
        request.largest_first,
        request.aggregate,
    ]);
    let mut result = table.fingerprint("database.groups", &asked, &request.selection.today);
    for hit in &hits {
        let key = table.computed_key(&fx, hit.row);
        result.record(&hit.row.id, revision(reader, hit.row), &key);
    }
    let window = request.page.window(points.len(), result)?;
    let by_id: HashMap<&str, &Hit> = hits.iter().map(|hit| (hit.row.id.as_str(), hit)).collect();
    let items = points[window.range()]
        .iter()
        .map(|point| {
            let members: Vec<&Hit> = point.rows.iter().map(|id| by_id[id.as_str()]).collect();
            Group {
                key: point
                    .key
                    .as_ref()
                    .map(|key| if is_checkbox { key } else { &point.label }.clone()),
                count: point.count,
                classes: question.classes(&table, &fx, &members),
                aggregates: question.aggregates(&table, &fx, &members),
            }
        })
        .collect();
    Ok(Groups {
        database: reader.source(table.meta),
        records: hits.len(),
        overlapping: points.iter().map(|point| point.count).sum::<usize>() > placed.len(),
        classes: question.classes(&table, &fx, &hits),
        aggregates: question.aggregates(&table, &fx, &hits),
        unreadable: table.unreadable(),
        groups: Listing::new(window, items, table.gaps()),
    })
}

fn revision<'v>(reader: &Reader<'_, 'v>, page: &PageMeta) -> Option<&'v str> {
    reader.revision(page).map(AsRef::as_ref)
}

fn within_id<'v>(reader: &Reader<'_, 'v>, within: Option<&PageRef>) -> Result<Option<&'v str>> {
    within
        .map(|page| Ok(reader.checked(page)?.id.as_str()))
        .transpose()
}

fn databases<'v>(
    walk: &mut Walk<'_, 'v>,
    within: Option<&str>,
    wanted: impl Fn(&PageMeta) -> bool,
) -> Vec<&'v PageMeta> {
    let mut found = walk.below(within);
    found.retain(|page| page.database.is_some() && wanted(page));
    found
}

fn trail<'v>(
    reader: &Reader<'_, 'v>,
    walk: &Walk<'_, 'v>,
    page: &'v PageMeta,
    within: Option<&str>,
) -> Vec<String> {
    let mut titles: Vec<_> = walk
        .above(page)
        .take_while(|above| Some(above.id.as_str()) != within)
        .map_while(|above| reader.check(&above.id).ok())
        .map(|above| above.display_title().to_owned())
        .collect();
    titles.reverse();
    titles
}

/// Ids and titles for an error's detail.
fn suggested<'v>(
    reader: &Reader<'_, 'v>,
    walk: &Walk<'_, 'v>,
    found: &[&'v PageMeta],
    within: Option<&str>,
) -> Value {
    found
        .iter()
        .take(SUGGESTIONS)
        .filter_map(|page| reader.check(&page.id).ok())
        .map(|page| {
            json!({
                "id": page.id,
                "title": page.display_title(),
                "trail": trail(reader, walk, page, within),
            })
        })
        .collect()
}

fn resolve<'v>(reader: &Reader<'_, 'v>, target: &Target) -> Result<&'v PageMeta> {
    let within = within_id(reader, target.within.as_ref())?;
    let mut walk = Walk::new(reader);
    match &target.name {
        Name::Page(page) => {
            let meta = reader.checked(page)?;
            let (PageRef::Id(asked) | PageRef::Path(asked)) = page;
            if within.is_some_and(|id| walk.above(meta).all(|above| above.id != id)) {
                return Err(RetrievalError::no_page(asked));
            }
            if meta.database.is_some() {
                return Ok(meta);
            }
            let below = databases(&mut walk, Some(&meta.id), |_| true);
            Err(RetrievalError::new(
                RejectCode::Invalid,
                "not_a_database",
                format!("{asked} is not a database"),
            )
            .with("argument", "database")
            .with("value", asked.as_str())
            .with(
                "databases",
                suggested(reader, &walk, &below, Some(&meta.id)),
            ))
        }
        Name::Title(title) => {
            // each check looks at a file, so only the databases of this title are checked
            let mut changed = false;
            let found: Vec<_> = reader
                .pages()
                .filter(|page| page.database.is_some() && page.display_title() == title)
                .filter(|page| within.is_none_or(|id| walk.above(page).any(|above| above.id == id)))
                .filter(|page| {
                    let checked = reader.check(&page.id);
                    changed |= checked == Err(Skip::Stale);
                    checked.is_ok()
                })
                .collect();
            match found[..] {
                [] if changed => Err(RetrievalError::page_changed(title)),
                [] => Err(RetrievalError::no_page(title)),
                [meta] => Ok(meta),
                _ => Err(RetrievalError::new(
                    RejectCode::Invalid,
                    "ambiguous_database",
                    format!("more than one database is titled {title}; use its id"),
                )
                .with("argument", "database")
                .with("value", title.as_str())
                .with("databases", suggested(reader, &walk, &found, within))),
            }
        }
    }
}

/// A column the caller may use, or the title.
#[derive(Clone, Copy)]
struct Column<'v> {
    prop: Option<&'v PropDef>,
}

impl<'v> Column<'v> {
    fn id(self) -> &'v str {
        self.prop.map_or(TITLE_PROP, |prop| &prop.id)
    }

    fn name(self) -> &'v str {
        self.prop.map_or(TITLE_PROP, |prop| &prop.name)
    }

    fn kind(self) -> &'static str {
        self.prop.map_or("title", result_type)
    }

    fn takes(self, op: &str) -> bool {
        let kind = self.kind();
        match op {
            "unreadable" => self.prop.is_some() && kind != "button",
            "empty" | "notEmpty" | "is" | "isNot" => kind != "button",
            "checked" | "unchecked" => kind == "checkbox",
            "contains" | "notContains" => !matches!(kind, "button" | "checkbox"),
            // the others compare ids or lists, which have no order
            _ => matches!(
                kind,
                "title" | "text" | "url" | "number" | "date" | "created" | "edited"
            ),
        }
    }

    /// The value as a caller reads it: options by name, times as the app shows them.
    fn shown(self, fx: &Formulas, row: &PageMeta) -> Value {
        let cell = fx.cell(row, self.id());
        let Some(prop) = self.prop else {
            return plain(cell);
        };
        let option = |id: &str| {
            prop.options
                .iter()
                .find(|option| option.id == id)
                .map(|option| option.name.clone())
        };
        match (prop.kind, cell) {
            (PropType::Select, PropValue::Text(id)) => option(&id).into(),
            (PropType::MultiSelect, PropValue::List(ids)) => {
                ids.iter().filter_map(|id| option(id)).collect()
            }
            (PropType::Created | PropType::Edited, cell) => {
                database::format_value(Some(prop), &cell).into()
            }
            (_, cell) => plain(cell),
        }
    }
}

fn plain(value: PropValue) -> Value {
    match value {
        PropValue::Null => Value::Null,
        PropValue::Bool(b) => b.into(),
        PropValue::Number(n) => number(n),
        PropValue::Text(text) => text.into(),
        PropValue::List(items) => items.into(),
    }
}

/// Whole numbers without a fraction: `11`, not `11.0`.
fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        (n as i64).into()
    } else {
        n.into()
    }
}

/// Whether there is nothing in a raw frontmatter value, so that it is missing rather than wrong.
fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.iter().all(blank),
        _ => false,
    }
}

/// Whether the app reads all of a date: days that exist, a range of two at most, and after a day only a time.
fn is_date(value: &Value) -> bool {
    let day = |text: &str| {
        let text = text.trim();
        let Some((day, time)) = text.split_at_checked(10) else {
            return false;
        };
        let time = time.trim_start_matches('T').trim_start();
        is_valid_date(day)
            && (time.is_empty()
                || (time.starts_with(|c: char| c.is_ascii_digit())
                    && time.contains(':')
                    && time
                        .chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | '+' | '-' | 'Z'))))
    };
    value
        .as_str()
        .is_some_and(|text| match text.split_once('/') {
            Some((start, end)) => day(start) && day(end),
            None => day(text),
        })
}

/// Whether the app reads all of a select's value: it takes the first of a list and drops the others.
fn is_choice(value: &Value) -> bool {
    value
        .as_array()
        .is_none_or(|items| items.iter().filter(|item| !blank(item)).count() <= 1)
}

/// Whether the app reads a raw value as a checked or unchecked box on purpose, not for want of anything better.
fn is_checkbox(value: &Value) -> bool {
    match value {
        Value::Bool(_) => true,
        Value::String(text) => matches!(
            text.trim().to_lowercase().as_str(),
            "true" | "yes" | "x" | "false" | "no"
        ),
        _ => false,
    }
}

/// A row's value as its file has it. The index keeps only what was read.
fn written<'v>(reader: &Reader<'_, 'v>, row: &PageMeta, prop: &PropDef) -> Option<&'v Value> {
    let page = reader.view().vault.index().pages.get(&row.id)?;
    let fields = page.frontmatter.as_ref()?;
    fields.get(find_key(fields, &prop.name)?)
}

/// The name of an option in the letters of a row that holds it. The index has those of the first row it read, which
/// may be out of scope.
fn spelled(value: &Value, name: &str, many: bool) -> Option<String> {
    let items: Vec<String> = match value {
        Value::String(text) if many => text.split(',').map(str::to_owned).collect(),
        Value::Array(items) => items.iter().filter_map(scalar).collect(),
        value => scalar(value).into_iter().collect(),
    };
    let lower = name.to_lowercase();
    let mut texts = items.iter().map(|item| item.trim());
    texts
        .clone()
        .find(|text| text.to_lowercase() == lower)
        // a name over the limit is cut
        .or_else(|| texts.any(|text| text.starts_with(name)).then_some(name))
        .map(str::to_owned)
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(n) => n.as_f64().map(|n| n.to_string()),
        _ => None,
    }
}

/// One database and its records as the caller may use them.
struct Records<'v> {
    meta: &'v PageMeta,
    /// The index's schema, whose option ids the rows use, with only the options the caller may know of: the file's in
    /// its order, then those that `rows` hold, by name.
    def: DatabaseDef,
    /// How many options of each column are the file's own, by the column's id.
    declared: HashMap<String, usize>,
    rows: Vec<&'v PageMeta>,
    skipped: Skipped,
}

impl<'v> Records<'v> {
    fn open(reader: &Reader<'_, 'v>, selection: &Selection) -> Result<Self> {
        let meta = resolve(reader, &selection.database)?;
        let mut skipped = Skipped::default();
        let rows: Vec<_> = database::rows_of(reader.unchecked_state(), &meta.id)
            .into_iter()
            .filter_map(|row| {
                reader
                    .check(&row.id)
                    .map_err(|skip| skipped.note(skip))
                    .ok()
            })
            .collect();
        let file = reader.schema(&PageRef::Id(meta.id.clone()))?;
        let mut def = meta.database.clone().expect("resolved to a database");
        let mut declared = HashMap::new();
        for prop in &mut def.properties {
            if !matches!(prop.kind, PropType::Select | PropType::MultiSelect) {
                continue;
            }
            // each option with the first row that holds it
            let mut held: HashMap<&str, &PageMeta> = HashMap::new();
            for &row in &rows {
                let ids = match row.properties.get(&prop.id) {
                    Some(PropValue::Text(id)) => std::slice::from_ref(id),
                    Some(PropValue::List(ids)) => ids,
                    _ => continue,
                };
                for id in ids {
                    held.entry(id).or_insert(row);
                }
            }
            let own = file
                .properties
                .iter()
                .find(|other| other.name == prop.name)
                .map_or(&[][..], |other| &other.options);
            let place = |name: &str| own.iter().position(|option| option.name == name);
            let mut options = std::mem::take(&mut prop.options);
            options.retain_mut(|option| {
                if place(&option.name).is_some() {
                    return true;
                }
                let Some(row) = held.get(option.id.as_str()) else {
                    return false;
                };
                let many = prop.kind == PropType::MultiSelect;
                option.name = written(reader, row, prop)
                    .and_then(|value| spelled(value, &option.name, many))
                    .unwrap_or_else(|| option.name.to_lowercase());
                true
            });
            prop.options = options;
            prop.options.sort_by_cached_key(|option| {
                (
                    place(&option.name).unwrap_or(usize::MAX),
                    option.name.to_lowercase(),
                    option.name.clone(),
                )
            });
            let count = prop
                .options
                .partition_point(|option| place(&option.name).is_some());
            declared.insert(prop.id.clone(), count);
        }
        Ok(Self {
            meta,
            def,
            declared,
            rows,
            skipped,
        })
    }
}

/// `Records` with what the question uses of them and what it could not decide.
struct Table<'r, 'v> {
    reader: &'r Reader<'r, 'v>,
    meta: &'v PageMeta,
    def: &'r DatabaseDef,
    declared: &'r HashMap<String, usize>,
    rows: &'r [&'v PageMeta],
    skipped: Skipped,
    /// The columns the question uses, by id.
    used: BTreeMap<&'r str, &'r PropDef>,
    /// Whether the answer depends on the day.
    relative: bool,
    /// Records a value leaves undecided.
    undetermined: HashSet<&'v str>,
    /// By column name, the records that match or may match with a value that does not fit.
    misfits: BTreeMap<&'r str, usize>,
}

impl<'r, 'v> Table<'r, 'v> {
    fn new(reader: &'r Reader<'r, 'v>, records: &'r Records<'v>) -> Self {
        Self {
            reader,
            meta: records.meta,
            def: &records.def,
            declared: &records.declared,
            rows: &records.rows,
            skipped: records.skipped,
            used: BTreeMap::new(),
            relative: false,
            undetermined: HashSet::new(),
            misfits: BTreeMap::new(),
        }
    }

    fn shown(&self) -> impl Iterator<Item = &'r PropDef> {
        let view = self.reader.view();
        self.def
            .properties
            .iter()
            .filter(|prop| view.shows_property(prop))
    }

    /// The column of this name, exactly or in another case. One the caller may not see is not there.
    fn column(&mut self, name: &str, argument: &str) -> Result<Column<'r>> {
        if name == TITLE_PROP {
            return Ok(Column { prop: None });
        }
        let lower = name.to_lowercase();
        let prop = self
            .shown()
            .find(|prop| prop.name == name)
            .or_else(|| self.shown().find(|prop| prop.name.to_lowercase() == lower))
            .ok_or_else(|| {
                let known: Vec<_> = self.shown().map(|prop| prop.name.as_str()).collect();
                RetrievalError::new(
                    RejectCode::Invalid,
                    "unknown_property",
                    format!("the database has no property {name}"),
                )
                .with("argument", argument)
                .with("name", name)
                .with("properties", known)
            })?;
        self.use_column(prop);
        Ok(Column { prop: Some(prop) })
    }

    fn use_column(&mut self, prop: &'r PropDef) {
        self.relative |= matches!(prop.kind, PropType::Formula | PropType::Rollup);
        self.used.insert(&prop.id, prop);
    }

    /// The id of an option by its name, exactly or in another case.
    fn option(&self, prop: &PropDef, name: &str, argument: &str) -> Result<String> {
        let lower = name.to_lowercase();
        prop.options
            .iter()
            .find(|option| option.name == name)
            .or_else(|| {
                prop.options
                    .iter()
                    .find(|option| option.name.to_lowercase() == lower)
            })
            .map(|option| option.id.clone())
            .ok_or_else(|| {
                let own = self.declared.get(&prop.id).copied().unwrap_or_default();
                let declared: Vec<_> = prop.options[..own]
                    .iter()
                    .map(|option| option.name.as_str())
                    .collect();
                RetrievalError::new(
                    RejectCode::Invalid,
                    "unknown_option",
                    format!("{} has no option {name}", prop.name),
                )
                .with("argument", argument)
                .with("name", prop.name.as_str())
                .with("value", name)
                .with("options", declared)
            })
    }

    /// The evaluator of the records. A computed column reads other databases, whose records count as evidence too: the
    /// ones that cannot be used are gaps of this answer.
    fn formulas(&mut self, today: &str) -> Result<Formulas<'r>> {
        if !is_valid_date(today) {
            return Err(RetrievalError::bad_argument(
                "today",
                "today is a day, YYYY-MM-DD",
            ));
        }
        let mut reached = BTreeSet::new();
        for prop in self.used.values().filter(|prop| is_computed_cell(prop)) {
            self.reach(self.meta, prop, &mut HashSet::new(), &mut reached)
                .map_err(|()| {
                    RetrievalError::new(
                        RejectCode::Invalid,
                        "unbounded_property",
                        format!(
                            "{} is computed from pages that cannot be told in advance",
                            prop.name
                        ),
                    )
                    .with("name", prop.name.as_str())
                })?;
        }
        let state = self.reader.unchecked_state();
        reached.remove(self.meta.id.as_str());
        for id in reached {
            let pages = database::rows_of(state, id);
            for id in std::iter::once(id).chain(pages.iter().map(|row| row.id.as_str())) {
                if let Err(skip) = self.reader.check(id) {
                    self.skipped.note(skip);
                }
            }
        }
        Ok(Formulas::in_workspace(
            state,
            &self.meta.id,
            self.def,
            today,
        ))
    }

    /// The databases a computed column reads, through any columns it is computed from. `Err` when its definition does
    /// not say.
    fn reach(
        &self,
        page: &'r PageMeta,
        prop: &'r PropDef,
        seen: &mut HashSet<(&'r str, &'r str)>,
        reached: &mut BTreeSet<&'r str>,
    ) -> Result<(), ()> {
        if !seen.insert((&page.id, &prop.id)) {
            return Ok(());
        }
        let def = page.database.as_ref().ok_or(())?;
        let mut enter = |id: Option<&str>| {
            let target = self
                .reader
                .unchecked_state()
                .pages
                .get(id.ok_or(())?)
                .filter(|target| target.database.is_some())
                .ok_or(())?;
            reached.insert(&target.id);
            Ok(target)
        };
        match prop.kind {
            PropType::Relation => {
                enter(prop.relation.as_ref().and_then(|r| r.database.as_deref()))?;
            }
            PropType::Rollup => {
                let rollup = prop.rollup.as_ref().ok_or(())?;
                let relation = def
                    .properties
                    .iter()
                    .find(|other| other.id == rollup.relation)
                    .and_then(|other| other.relation.as_ref())
                    .ok_or(())?;
                let target = enter(relation.database.as_deref())?;
                let read = target
                    .database
                    .iter()
                    .flat_map(|def| &def.properties)
                    .find(|other| other.id == rollup.property)
                    .filter(|other| is_computed_cell(other));
                if let Some(read) = read {
                    self.reach(target, read, seen, reached)?;
                }
            }
            PropType::Formula => {
                let formula = prop.formula.as_deref().unwrap_or_default();
                for read in def.properties.iter().filter(|other| {
                    is_computed_cell(other) && other.id != prop.id && may_read(formula, &other.name)
                }) {
                    self.reach(page, read, seen, reached)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The value as written, when it does not fit its column: the app reads it as empty, as unchecked or only in part.
    fn misfit(&self, fx: &Formulas, row: &PageMeta, prop: &PropDef) -> Option<Value> {
        if is_computed_cell(prop) {
            return fx
                .computed(row, prop)
                .err()
                .map(|error| json!({ "error": error.message }));
        }
        if prop.is_computed() {
            return None;
        }
        let read = row.properties.contains_key(&prop.id);
        let reads_all = match prop.kind {
            PropType::Checkbox => is_checkbox,
            PropType::Select => is_choice,
            PropType::Date => is_date,
            _ if read => return None,
            _ => |_: &Value| true,
        };
        let value = written(self.reader, row, prop)?;
        let fits = blank(value) || (read && reads_all(value));
        (!fits).then(|| value.clone())
    }

    fn fingerprint(&self, capability: &str, asked: &Value, today: &str) -> Fingerprint {
        let day = if self.relative { today } else { "" };
        let mut result = Fingerprint::new(&[capability, &asked.to_string(), day]);
        result.record(&self.meta.id, revision(self.reader, self.meta), "");
        result
    }

    /// The values a record's own revision does not cover.
    fn computed_key(&self, fx: &Formulas, row: &PageMeta) -> String {
        let values: Vec<_> = self
            .used
            .values()
            .filter(|prop| prop.is_computed())
            .map(|&prop| {
                self.misfit(fx, row, prop)
                    .unwrap_or_else(|| Column { prop: Some(prop) }.shown(fx, row))
            })
            .collect();
        if values.is_empty() {
            String::new()
        } else {
            Value::from(values).to_string()
        }
    }

    fn unreadable(&self) -> Vec<Unreadable> {
        self.misfits
            .iter()
            .map(|(&property, &records)| Unreadable {
                property: property.to_owned(),
                records,
            })
            .collect()
    }

    fn gaps(&self) -> Vec<super::Gap> {
        let mut skipped = self.skipped;
        for _ in &self.undetermined {
            skipped.note(Skip::Undetermined);
        }
        skipped.gaps(self.reader.scope_gap(Some(&self.meta.id)))
    }
}

/// Whether a formula may read the column `name`. Sure only when it does not: a name it builds, or one with a character
/// that is written escaped, may be any.
fn may_read(formula: &str, name: &str) -> bool {
    let formula = formula.to_lowercase();
    let builds_names = || {
        let packed: String = formula.split_whitespace().collect();
        packed
            .split("prop(")
            .skip(1)
            .any(|argument| !argument.starts_with(['"', '\'']))
    };
    name.contains(['"', '\'', '\\']) || formula.contains(&name.to_lowercase()) || builds_names()
}

enum Test<'r> {
    All(Vec<Test<'r>>),
    Any(Vec<Test<'r>>),
    Rule {
        prop: Option<&'r PropDef>,
        /// The rule as a view of its own, which is how core takes one with a workspace to compute in.
        view: Box<ViewDef>,
    },
}

impl<'r> Test<'r> {
    fn new(table: &mut Table<'r, '_>, filter: &Filter, argument: &str) -> Result<Self> {
        let list = |table: &mut Table<'r, '_>, filters: &[Filter]| {
            if filters.is_empty() {
                return Err(RetrievalError::bad_argument(
                    argument,
                    format!("{argument}: all and any need at least one filter"),
                ));
            }
            filters
                .iter()
                .map(|filter| Self::new(table, filter, argument))
                .collect()
        };
        Ok(match filter {
            Filter::All { all } => Self::All(list(table, all)?),
            Filter::Any { any } => Self::Any(list(table, any)?),
            Filter::Rule(rule) => Self::rule(table, rule, argument)?,
        })
    }

    fn rule(table: &mut Table<'r, '_>, rule: &Rule, argument: &str) -> Result<Self> {
        let column = table.column(&rule.property, argument)?;
        let name = column.name();
        let mut op = rule.op.as_str();
        if !FILTER_OPS.contains(&op) || !column.takes(op) {
            let allowed: Vec<_> = FILTER_OPS
                .iter()
                .copied()
                .filter(|op| column.takes(op))
                .collect();
            return Err(RetrievalError::bad_argument(
                argument,
                format!("the op for {name} is one of {}", allowed.join(", ")),
            )
            .with("name", name)
            .with("allowed", allowed));
        }
        let bad = |wanted: &str| {
            RetrievalError::bad_argument(argument, format!("{name} {op} needs {wanted}"))
                .with("name", name)
        };
        let needs_value = !matches!(
            op,
            "empty" | "notEmpty" | "checked" | "unchecked" | "unreadable"
        );
        let mut value = PropValue::Null;
        if let Some(day) = &rule.relative {
            let is_date = matches!(column.kind(), "date" | "created" | "edited");
            if !needs_value
                || op.to_lowercase().contains("contains")
                || !is_date
                || !rule.value.is_null()
                || !RELATIVE_DAYS.contains(&day.as_str())
            {
                return Err(RetrievalError::bad_argument(
                    argument,
                    format!(
                        "relative replaces the value of a date comparison and is one of {}",
                        RELATIVE_DAYS.join(", ")
                    ),
                )
                .with("name", name));
            }
            table.relative = true;
        } else if needs_value {
            let text = match &rule.value {
                Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            let contains = matches!(op, "contains" | "notContains");
            value = match column.kind() {
                "checkbox" => {
                    let wanted = rule.value.as_bool().ok_or_else(|| bad("true or false"))?;
                    op = if wanted == (op == "is") {
                        "checked"
                    } else {
                        "unchecked"
                    };
                    PropValue::Null
                }
                _ if contains => PropValue::Text(text.ok_or_else(|| bad("a text"))?),
                "number" => text
                    .and_then(|text| text.trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                    .map(PropValue::Number)
                    .ok_or_else(|| bad("a number"))?,
                "date" | "created" | "edited" => text
                    .filter(|text| text.get(..10).is_some_and(is_valid_date))
                    .map(PropValue::Text)
                    .ok_or_else(|| bad("a day, YYYY-MM-DD"))?,
                "select" | "multiSelect" => {
                    let text = text.ok_or_else(|| bad("an option's name"))?;
                    let prop = column.prop.expect("the title has no options");
                    PropValue::Text(table.option(prop, &text, argument)?)
                }
                _ => PropValue::Text(text.ok_or_else(|| bad("a text"))?),
            };
        }
        Ok(Self::of(
            column.prop,
            FilterRule {
                id: String::new(),
                prop: column.id().to_owned(),
                op: op.to_owned(),
                value,
                relative: rule.relative.clone(),
            },
        ))
    }

    fn of(prop: Option<&'r PropDef>, rule: FilterRule) -> Self {
        Self::Rule {
            prop,
            view: Box::new(ViewDef {
                filters: vec![rule],
                ..ViewDef::default()
            }),
        }
    }

    /// `None`: a value that does not fit its column leaves it open.
    fn test(&self, table: &Table, fx: &Formulas, row: &PageMeta) -> Option<bool> {
        let mut open = false;
        let (tests, decides) = match self {
            Self::All(tests) => (tests, false),
            Self::Any(tests) => (tests, true),
            Self::Rule { prop, view } => {
                let op = view.filters[0].op.as_str();
                let misfit = prop.is_some_and(|prop| table.misfit(fx, row, prop).is_some());
                return match op {
                    "unreadable" => Some(misfit),
                    "empty" | "notEmpty" if misfit => Some(op == "notEmpty"),
                    _ if misfit => None,
                    _ => {
                        let row = std::slice::from_ref(row);
                        Some(!database::visible_refs(fx, row, view).is_empty())
                    }
                };
            }
        };
        for test in tests {
            match test.test(table, fx, row) {
                Some(result) if result == decides => return Some(decides),
                Some(_) => {}
                None => open = true,
            }
        }
        (!open).then_some(!decides)
    }
}

/// A matching record, with the classes it matches and those left open.
struct Hit<'v> {
    row: &'v PageMeta,
    matches: Vec<usize>,
    open: Vec<usize>,
}

impl AsRef<Self> for Hit<'_> {
    fn as_ref(&self) -> &Self {
        self
    }
}

fn sorted<'v>(fx: &Formulas, hits: Vec<Hit<'v>>, sorts: Vec<SortRule>) -> Vec<Hit<'v>> {
    let rows: Vec<PageMeta> = hits.iter().map(|hit| hit.row.clone()).collect();
    let view = ViewDef {
        sorts,
        ..ViewDef::default()
    };
    let mut by_id: HashMap<&str, Hit> = hits
        .into_iter()
        .map(|hit| (hit.row.id.as_str(), hit))
        .collect();
    database::visible_refs(fx, &rows, &view)
        .into_iter()
        .filter_map(|row| by_id.remove(row.id.as_str()))
        .collect()
}

struct Question<'r> {
    tests: Vec<Test<'r>>,
    view_sorts: Vec<SortRule>,
    classes: Vec<(String, Test<'r>)>,
    /// The column, and the calculation by the caller's name and by core's.
    calculations: Vec<(Column<'r>, &'static str, &'static str)>,
}

impl<'r> Question<'r> {
    fn new(
        table: &mut Table<'r, '_>,
        selection: &Selection,
        calculations: &[Calculation],
    ) -> Result<Self> {
        let mut tests = Vec::new();
        let mut view_sorts = Vec::new();
        if let Some(name) = &selection.view {
            let view = find_view(table, name)?;
            view_sorts.clone_from(&view.sorts);
            let rules: Vec<_> = view
                .filters
                .iter()
                .map(|rule| {
                    table.relative |= rule.relative.is_some();
                    let prop = table
                        .def
                        .properties
                        .iter()
                        .find(|prop| prop.id == rule.prop);
                    Test::of(prop, rule.clone())
                })
                .collect();
            if !rules.is_empty() {
                tests.push(if view.filter_mode.as_deref() == Some("or") {
                    Test::Any(rules)
                } else {
                    Test::All(rules)
                });
            }
        }
        if let Some(filter) = &selection.filter {
            tests.push(Test::new(table, filter, "filter")?);
        }
        let mut classes: Vec<(String, Test)> = Vec::new();
        for class in &selection.classes {
            if class.name.trim().is_empty() || classes.iter().any(|(name, _)| *name == class.name) {
                return Err(RetrievalError::bad_argument(
                    "classes",
                    "every class needs a name of its own",
                ));
            }
            let test = Test::new(table, &class.filter, "classes")?;
            classes.push((class.name.clone(), test));
        }
        let calculations = calculations
            .iter()
            .map(|asked| {
                let column = table.column(&asked.property, "aggregate")?;
                let known = AGGREGATE_FNS.iter().filter(|(_, core)| {
                    *core == "countAll" || aggregate::functions_for(column.kind()).contains(core)
                });
                known
                    .clone()
                    .find(|(name, _)| *name == asked.function)
                    .map(|&(name, core)| (column, name, core))
                    .ok_or_else(|| {
                        let allowed: Vec<_> = known.map(|&(name, _)| name).collect();
                        RetrievalError::bad_argument(
                            "aggregate",
                            format!("fn for {} is one of {}", column.name(), allowed.join(", ")),
                        )
                        .with("name", column.name())
                        .with("allowed", allowed)
                    })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            tests,
            view_sorts,
            classes,
            calculations,
        })
    }

    /// The matching records in the app's order, with `table` told of what is left out or unsure.
    fn answer<'v>(&self, table: &mut Table<'r, 'v>, fx: &Formulas) -> Vec<Hit<'v>> {
        let mut hits = Vec::new();
        for &row in table.rows {
            let mut open = false;
            let matches = !self.tests.iter().any(|test| {
                test.test(table, fx, row).map_or_else(
                    || {
                        open = true;
                        false
                    },
                    |matches| !matches,
                )
            });
            if !matches {
                continue;
            }
            for &prop in table.used.values() {
                if table.misfit(fx, row, prop).is_some() {
                    *table.misfits.entry(&prop.name).or_default() += 1;
                }
            }
            if open {
                table.undetermined.insert(&row.id);
                continue;
            }
            let mut hit = Hit {
                row,
                matches: Vec::new(),
                open: Vec::new(),
            };
            for (i, (_, class)) in self.classes.iter().enumerate() {
                match class.test(table, fx, row) {
                    Some(true) => hit.matches.push(i),
                    Some(false) => {}
                    None => hit.open.push(i),
                }
            }
            let uncounted = self.calculations.iter().any(|(column, _, core)| {
                *core != "countAll"
                    && column
                        .prop
                        .is_some_and(|prop| table.misfit(fx, row, prop).is_some())
            });
            if uncounted || self.place(&hit) == Place::Undetermined {
                table.undetermined.insert(&row.id);
            }
            hits.push(hit);
        }
        hits
    }

    fn place(&self, hit: &Hit) -> Place {
        match (&hit.matches[..], &hit.open[..]) {
            ([_, _, ..], _) => Place::Several,
            (_, [_, ..]) => Place::Undetermined,
            ([class], []) => Place::Class(*class),
            ([], []) => Place::None,
        }
    }

    fn names(&self, classes: &[usize]) -> Option<Vec<String>> {
        (!self.classes.is_empty()).then(|| {
            classes
                .iter()
                .map(|&class| self.classes[class].0.clone())
                .collect()
        })
    }

    fn classes<'h, 'v>(
        &self,
        table: &Table,
        fx: &Formulas,
        hits: &'h [impl AsRef<Hit<'v>>],
    ) -> Option<Classes>
    where
        'v: 'h,
    {
        if self.classes.is_empty() {
            return None;
        }
        let mut members: Vec<Vec<&Hit>> = self.classes.iter().map(|_| Vec::new()).collect();
        let (mut several, mut none, mut undetermined) = (0, 0, 0);
        for hit in hits {
            let hit = hit.as_ref();
            match self.place(hit) {
                Place::Class(class) => members[class].push(hit),
                Place::Several => several += 1,
                Place::None => none += 1,
                Place::Undetermined => undetermined += 1,
            }
        }
        Some(Classes {
            counts: self
                .classes
                .iter()
                .zip(members)
                .map(|((name, _), members)| ClassCount {
                    name: name.clone(),
                    count: members.len(),
                    aggregates: self.aggregates(table, fx, &members),
                })
                .collect(),
            several,
            none,
            undetermined,
        })
    }

    fn aggregates<'v>(
        &self,
        table: &Table,
        fx: &Formulas,
        hits: &[impl AsRef<Hit<'v>>],
    ) -> Vec<Aggregate> {
        self.calculations
            .iter()
            .map(|&(column, function, core)| {
                let mut unreadable = 0;
                let cells: Vec<_> = hits
                    .iter()
                    .map(|hit| {
                        let row = hit.as_ref().row;
                        if column
                            .prop
                            .is_some_and(|prop| table.misfit(fx, row, prop).is_some())
                        {
                            unreadable += 1;
                            return PropValue::Null;
                        }
                        fx.cell(row, column.id())
                    })
                    .collect();
                let calculate = |core| aggregate::aggregate(core, None, column.prop, &cells);
                let values = match calculate("countNotEmpty") {
                    Ok(PropValue::Number(n)) => n as usize,
                    _ => 0,
                };
                Aggregate {
                    property: column.name().to_owned(),
                    function,
                    value: calculate(core).map_or(Value::Null, plain),
                    values,
                    unreadable,
                }
            })
            .collect()
    }
}

#[derive(PartialEq, Eq)]
enum Place {
    Class(usize),
    Several,
    None,
    Undetermined,
}

/// A saved view, unless it uses a column the caller may not see: its result would tell of that column. A column it
/// only shows is no matter, as nothing here gives a view's columns.
fn find_view<'r>(table: &mut Table<'r, '_>, name: &str) -> Result<&'r ViewDef> {
    let views = &table.def.views;
    let lower = name.to_lowercase();
    let view = views
        .iter()
        .find(|view| view.id == name)
        .or_else(|| views.iter().find(|view| view.name == name))
        .or_else(|| views.iter().find(|view| view.name.to_lowercase() == lower))
        .ok_or_else(|| {
            RetrievalError::bad_argument("view", format!("the database has no view {name}"))
        })?;
    let applied = view
        .filters
        .iter()
        .map(|rule| &rule.prop)
        .chain(view.sorts.iter().map(|sort| &sort.prop));
    let shaped = view
        .group_by
        .iter()
        .chain(&view.sub_group_by)
        .chain(view.calcs.iter().flat_map(BTreeMap::keys))
        .chain(view.chart.iter().flat_map(|chart| {
            std::iter::once(&chart.x)
                .chain(&chart.y.property)
                .chain(&chart.by)
                .chain(&chart.size)
        }));
    let column = |id: &String| table.def.properties.iter().find(|prop| prop.id == *id);
    let shows = |prop: &&PropDef| table.reader.view().shows_property(prop);
    if !applied
        .clone()
        .chain(shaped)
        .filter_map(column)
        .all(|prop| shows(&prop))
    {
        return Err(RetrievalError::new(
            RejectCode::Invalid,
            "view_unavailable",
            format!("the view {name} uses a property that is not available here"),
        )
        .with("argument", "view"));
    }
    let used: Vec<_> = applied.filter_map(column).collect();
    for prop in used {
        table.use_column(prop);
    }
    Ok(view)
}

#[cfg(test)]
mod tests;
