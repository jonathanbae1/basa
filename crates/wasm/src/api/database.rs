//! Database views and the properties panel: rows, values, groups, new options and views, and
//! how frontmatter becomes columns.

use super::{Args, Func, Res, page_from, with_state};
use crate::host;
use basa_core::aggregate;
use basa_core::database::{self, RowGroup};
use basa_core::formula::{self, Formulas};
use basa_core::model::{
    DatabaseDef, PageMeta, PropDef, PropType, PropValue, SelectOption, ViewDef,
};
use basa_core::properties::{self, RowFields};
use basa_core::relation::{self, Resolved};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const TABLE: &[(&str, Func)] = &[
    ("aggregateFunctions", aggregate_functions),
    ("calcValues", calc_values),
    ("chartSeries", chart_series),
    ("checkFormula", check_formula),
    ("computedValues", computed_values),
    ("convertValue", convert_value),
    ("filterOpsFor", filter_ops_for),
    ("formatValue", format_value),
    ("formulaValues", formula_values),
    ("groupRows", group_rows),
    ("newOption", new_option),
    ("newView", new_view),
    ("optionsFromValues", options_from_values),
    ("propType", prop_type),
    ("relationLinkTarget", relation_link_target),
    ("resolveRelation", resolve_relation),
    ("resultType", result_type),
    ("reverseRows", reverse_rows),
    ("rowsOf", rows_of),
    ("subItemTree", sub_item_tree),
    ("valueOf", value_of),
    ("visibleRows", visible_rows),
    ("wouldCycle", would_cycle),
    ("adoptRows", adopt_rows),
    ("inferFrontmatterType", infer_frontmatter_type),
    ("unclaimedKeys", unclaimed_keys),
];

fn to_json<T: serde::Serialize>(value: &T) -> Res<Value> {
    serde_json::to_value(value).map_err(|e| e.to_string().into())
}

/// Rows are pages as the editor's mirror holds them. A row may also give its times as `created`
/// and `updated` (milliseconds), which stand in for `createdAt` and `updatedAt` when those are
/// missing, so a `created` or `edited` property reads them.
pub(super) fn pages_from(args: &Args, index: usize) -> Res<Vec<PageMeta>> {
    args.array(index)?
        .iter()
        .map(|row| {
            let mut row = row.clone();
            if let Some(object) = row.as_object_mut() {
                for (short, long) in [("created", "createdAt"), ("updated", "updatedAt")] {
                    if !object.contains_key(long)
                        && let Some(time) = object.get(short).cloned()
                    {
                        object.insert(long.into(), time);
                    }
                }
            }
            page_from(&row)
        })
        .collect()
}

/// The local day, `YYYY-MM-DD`, optionally followed by `THH:MM` for `now()`; the caller gives
/// it, so every surface agrees on "today".
pub(super) fn today_arg<'a>(args: &'a Args, index: usize) -> Res<&'a str> {
    let today = args.str(index)?;
    if formula::parse_moment(today).is_none() {
        return Err(format!("argument {index} must be a day as YYYY-MM-DD, got {today}").into());
    }
    Ok(today)
}

fn row_ids<'a>(rows: impl IntoIterator<Item = &'a PageMeta>) -> Vec<&'a str> {
    rows.into_iter().map(|row| row.id.as_str()).collect()
}

fn convert_value(args: &Args) -> Res<Value> {
    let (from, to): (PropDef, PropDef) = (args.typed(0)?, args.typed(1)?);
    let value: PropValue = args.typed(2)?;
    to_json(&database::convert_value(&from, &to, &value))
}

fn filter_ops_for(args: &Args) -> Res<Value> {
    Ok(json!(database::filter_ops_for(args.str(0)?)))
}

fn format_value(args: &Args) -> Res<Value> {
    let prop: Option<PropDef> = args.opt(0)?;
    let value: PropValue = args.typed(1)?;
    Ok(json!(database::format_value(prop.as_ref(), &value)))
}

/// `groupRows(rows, propId, database, today, view?, state?, databaseId?)` gives
/// `[{key, label, color, rows: [page id, …], count, hidden}]`: the loader puts its own row objects
/// back. With a `view`, its `groupOrder` orders the groups and its `groupHidden` sets `hidden`;
/// the rows of a hidden group stay in it, and `count` is its number of rows. With a `databaseId`
/// the cells are computed over the pages of `state` (`null` is the mirror), so a rollup or a reverse
/// relation groups by its value; without one they are empty.
fn group_rows(args: &Args) -> Res<Value> {
    let rows = pages_from(args, 0)?;
    let prop_id: Option<String> = args.opt(1)?;
    let database: DatabaseDef = args.typed(2)?;
    let today = today_arg(args, 3)?;
    let view: Option<ViewDef> = args.opt(4)?;
    let scope: Option<String> = args.opt(6)?;
    let groups = match scope {
        Some(id) => with_context(args.get(5), &id, &database, today, |fx| {
            Ok(database::group_rows_with(
                fx,
                &rows,
                prop_id.as_deref(),
                view.as_ref(),
            ))
        })?,
        None => database::group_rows(&rows, prop_id.as_deref(), &database, today, view.as_ref()),
    };
    Ok(Value::Array(
        groups
            .iter()
            .map(
                |RowGroup {
                     key,
                     label,
                     color,
                     rows,
                     hidden,
                 }| {
                    json!({
                        "key": key, "label": label, "color": color,
                        "rows": row_ids(rows.iter().copied()), "count": rows.len(), "hidden": hidden,
                    })
                },
            )
            .collect(),
    ))
}

/// Ids come from the caller's `newId`, one per object made.
fn new_option(args: &Args) -> Res<Value> {
    let option = database::new_option(args.str(0)?, args.usize(1)?, &mut host::new_id);
    to_json(&option)
}

fn new_view(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(1)?;
    let view = database::new_view(args.str(0)?, &database, &mut host::new_id);
    to_json(&view)
}

fn options_from_values(args: &Args) -> Res<Value> {
    let from: PropDef = args.typed(0)?;
    let values: Vec<PropValue> = args.typed(1)?;
    let options: Vec<SelectOption> =
        database::options_from_values(&from, &values, &mut host::new_id);
    to_json(&options)
}

fn prop_type(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(0)?;
    Ok(json!(database::prop_type(&database, args.str(1)?)))
}

fn rows_of(args: &Args) -> Res<Value> {
    let database_id = args.str(1)?;
    with_state(args.get(0), |state| {
        json!(row_ids(database::rows_of(state, database_id)))
    })
}

/// `valueOf(page, propId, database?)`: with the database, a `created` or `edited` property gives
/// the row's time in milliseconds. A formula is not computed here; see `formulaValues`.
fn value_of(args: &Args) -> Res<Value> {
    let page = page_from(args.get(0))?;
    let database: Option<DatabaseDef> = args.opt(2)?;
    to_json(&database::value_of(&page, args.str(1)?, database.as_ref()))
}

/// `visibleRows(rows, view, database, today, state?, databaseId?)`: the ids of the rows the view
/// shows, filtered (`filterMode`, `lte`/`gte`, relative dates, formulas, and with a `databaseId`
/// rollups and reverse relations over the pages of `state`, `null` being the mirror) and sorted.
fn visible_rows(args: &Args) -> Res<Value> {
    let rows = pages_from(args, 0)?;
    let (view, database): (ViewDef, DatabaseDef) = (args.typed(1)?, args.typed(2)?);
    let today = today_arg(args, 3)?;
    let scope: Option<String> = args.opt(5)?;
    let visible = match scope {
        Some(id) => with_context(args.get(4), &id, &database, today, |fx| {
            Ok(json!(row_ids(database::visible_refs(fx, &rows, &view))))
        })?,
        None => json!(row_ids(database::visible_refs(
            &Formulas::new(&database, today),
            &rows,
            &view
        ))),
    };
    Ok(visible)
}

/// Runs `f` over the evaluation context of database `database_id` (defined by `database`) in the
/// pages of `state`: the formulas, rollups and reverse relations of its rows.
fn with_context<R>(
    state: &Value,
    database_id: &str,
    database: &DatabaseDef,
    today: &str,
    f: impl FnOnce(&Formulas) -> Res<R>,
) -> Res<R> {
    with_state(state, |pages| {
        f(&Formulas::in_workspace(pages, database_id, database, today))
    })?
}

/// `computedValues(state, databaseId, database, rows, today)` gives `{rowId: {propId: value |
/// {error}}}` for every formula, rollup, reverse relation, created and edited property of the rows
/// (`state` is `null` for the mirror). A value is a number, text, boolean or null (empty), a date as
/// text (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM`, a range as `start/end`), a list of texts (a rollup's
/// `showOriginal`, the link texts of a reverse relation, which `resolveRelation` turns into rows), or
/// `{error}` with the message; created and edited are milliseconds.
fn computed_values(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(2)?;
    let rows = pages_from(args, 3)?;
    with_context(
        args.get(0),
        args.str(1)?,
        &database,
        today_arg(args, 4)?,
        |fx| {
            let mut out = Map::new();
            for row in &rows {
                let mut cells = Map::new();
                for prop in database.properties.iter().filter(|p| {
                    matches!(
                        p.kind,
                        PropType::Formula | PropType::Rollup | PropType::Created | PropType::Edited
                    ) || p.is_reverse_relation()
                }) {
                    let cell = match fx.computed(row, prop) {
                        Ok(value) => to_json(&value)?,
                        Err(error) => json!({ "error": error.message }),
                    };
                    cells.insert(prop.id.clone(), cell);
                }
                out.insert(row.id.clone(), Value::Object(cells));
            }
            Ok(Value::Object(out))
        },
    )
}

/// `calcValues(state, databaseId, database, view, rows, today)` gives `{propId: {function, value,
/// text, error?}}` for the view's `calcs`, over the rows (all the rows of the database) its filters
/// keep. `value` is a number, a date as text, a list of texts or null; `text` is how the footer shows
/// it; `error` is set, and `value` null, when the calculation cannot run.
fn calc_values(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(2)?;
    let view: ViewDef = args.typed(3)?;
    let rows = pages_from(args, 4)?;
    with_context(
        args.get(0),
        args.str(1)?,
        &database,
        today_arg(args, 5)?,
        |fx| to_json(&database::calc_values_with(fx, &view, &rows)),
    )
}

/// `chartSeries(state, databaseId, database, view, rows, today)` gives `{kind, x, function, points:
/// [{key, label, color, value, text, count, rows: [page id, …]}]}` for the view's chart, or
/// `{error}` when it cannot be drawn. A scatter or bubble point also has `x`, `y` and (bubble)
/// `size`; `series: [{key, label, color, points}]` splits the points by the chart's `by` for the
/// kinds that draw series and for a heatmap; `stacked`, `scheme` and `animate` are echoed when set.
fn chart_series(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(2)?;
    let view: ViewDef = args.typed(3)?;
    let rows = pages_from(args, 4)?;
    with_context(
        args.get(0),
        args.str(1)?,
        &database,
        today_arg(args, 5)?,
        |fx| match database::chart_series_with(fx, &view, &rows) {
            Ok(series) => to_json(&series),
            Err(error) => Ok(json!({ "error": error })),
        },
    )
}

/// `resolveRelation(state, prop, link)` gives `{status: "page", id}`, `{status: "ambiguous"}` or
/// `{status: "missing"}`: the link text of a cell of the relation property `prop` (`[[ ]]`, an
/// alias and `.md` are ignored) by the one rule of `relation.rs`.
fn resolve_relation(args: &Args) -> Res<Value> {
    let prop: PropDef = args.typed(1)?;
    let link = args.str(2)?;
    with_state(args.get(0), |state| {
        match relation::resolve(state, &prop, link) {
            Resolved::Page(id) => json!({ "status": "page", "id": id }),
            Resolved::Ambiguous => json!({ "status": "ambiguous" }),
            Resolved::Missing => json!({ "status": "missing" }),
        }
    })
}

/// `relationLinkTarget(state, prop, rowId)`: the text a picker stores for the row in a cell of
/// `prop`, the title when that is unique among the candidates, else the vault path without `.md`;
/// `null` when the row is not in the state.
fn relation_link_target(args: &Args) -> Res<Value> {
    let prop: PropDef = args.typed(1)?;
    let row = args.str(2)?;
    with_state(args.get(0), |state| {
        json!(relation::link_target(state, &prop, row))
    })
}

/// `reverseRows(state, sourceDatabaseId, forwardProp, targetId)`: the ids of the live rows of the
/// source database whose forward property resolves to the row `targetId`, in the source's order.
fn reverse_rows(args: &Args) -> Res<Value> {
    let forward: PropDef = args.typed(2)?;
    let (source, target) = (args.str(1)?, args.str(3)?);
    with_state(args.get(0), |state| {
        json!(relation::reverse_rows(state, source, &forward, target))
    })
}

/// `subItemTree(state, databaseId, database, visibleIds?)` gives `[{id, parent, depth, children,
/// cyclic}]`: the rows in nested order. `visibleIds` is the rows a view shows, in its order (all the
/// rows of the database when null); a row whose parent is not among them, and every row of a cycle, is
/// at the top level with `parent` null.
fn sub_item_tree(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(2)?;
    let visible: Option<Vec<String>> = args.opt(3)?;
    let id = args.str(1)?;
    with_state(args.get(0), |state| {
        to_json(&database::sub_item_tree(
            state,
            id,
            &database,
            visible.as_deref(),
        ))
    })?
}

/// `wouldCycle(state, databaseId, database, rowId, newParent)`: whether making `newParent` the
/// parent of `rowId` would make a cycle of sub-items; the editor and the door refuse such a parent.
fn would_cycle(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(2)?;
    let (id, row, parent) = (args.str(1)?, args.str(3)?, args.str(4)?);
    with_state(args.get(0), |state| {
        json!(database::would_cycle(state, id, &database, row, parent))
    })
}

/// `aggregateFunctions(type)`: the calculations offered for a property of this type (a `propType`
/// name, `title`, or the result of a formula or a rollup, see `resultType`), in menu order.
fn aggregate_functions(args: &Args) -> Res<Value> {
    Ok(json!(aggregate::functions_for(args.str(0)?)))
}

/// `resultType(prop)`: the type of the values of a property, the one `filterOpsFor` and
/// `aggregateFunctions` take: its own, except a formula, which gives its `result` (`text` without
/// one), and a rollup, which gives `number`, `date` or `text` by its function.
fn result_type(args: &Args) -> Res<Value> {
    let prop: PropDef = args.typed(0)?;
    Ok(json!(database::result_type(&prop)))
}

/// `formulaValues(database, rows, today)` gives `{rowId: {propId: value | {error}}}` for every
/// formula property: a number, text, boolean or null (empty), a date as text (`YYYY-MM-DD`,
/// `YYYY-MM-DDTHH:MM`, a range as `start/end`), or `{error}` with the message.
fn formula_values(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(0)?;
    let rows = pages_from(args, 1)?;
    let fx = Formulas::new(&database, today_arg(args, 2)?);
    let mut out = Map::new();
    for row in &rows {
        let mut cells = Map::new();
        for prop in database
            .properties
            .iter()
            .filter(|p| p.kind == PropType::Formula)
        {
            let cell = match fx.value(row, prop) {
                Ok(value) => to_json(&value.to_prop())?,
                Err(error) => json!({ "error": error.message }),
            };
            cells.insert(prop.id.clone(), cell);
        }
        out.insert(row.id.clone(), Value::Object(cells));
    }
    Ok(Value::Object(out))
}

/// `checkFormula(expr, database)` gives `{ok: true}` or `{error, at}`; `at` is the position in
/// `expr` in UTF-16 code units, the index of a JavaScript string. Function names, argument counts
/// and the property names `prop("…")` spells out are checked.
fn check_formula(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(1)?;
    Ok(match formula::check(args.str(0)?, &database) {
        Ok(()) => json!({ "ok": true }),
        Err(error) => json!({ "error": error.message, "at": error.at }),
    })
}

/// The fields of a row that adoption reads; a row the caller gave no id has an empty one.
fn row_fields(row: &Value) -> Res<RowFields> {
    let object = row.as_object().ok_or("a row must be an object")?;
    let properties: BTreeMap<String, PropValue> = match object.get("properties") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|e| format!("row properties: {e}"))?
        }
    };
    let extra: Map<String, Value> = match object.get("extra") {
        None | Some(Value::Null) => Map::new(),
        Some(value) => value
            .as_object()
            .ok_or("row extra must be an object")?
            .clone(),
    };
    Ok(RowFields {
        id: object
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        properties,
        extra,
    })
}

fn rows_fields(args: &Args, index: usize) -> Res<Vec<RowFields>> {
    args.array(index)?.iter().map(row_fields).collect()
}

fn adopt_rows(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(0)?;
    let rows = rows_fields(args, 1)?;
    let add_keys: Vec<String> = args.opt(2)?.unwrap_or_default();
    let adoption = properties::adopt_rows(&database, &rows, &mut host::new_id, &add_keys);
    Ok(json!({
        "database": to_json(&adoption.database)?,
        "rows": adoption
            .rows
            .iter()
            .map(|row| json!({ "id": row.id, "properties": row.properties, "extra": row.extra }))
            .collect::<Vec<_>>(),
    }))
}

fn infer_frontmatter_type(args: &Args) -> Res<Value> {
    let values: Vec<&Value> = args.array(0)?.iter().collect();
    Ok(match properties::infer_frontmatter_type(&values) {
        Some(kind) => to_json::<PropType>(&kind)?,
        None => Value::Null,
    })
}

fn unclaimed_keys(args: &Args) -> Res<Value> {
    let database: DatabaseDef = args.typed(0)?;
    let rows = rows_fields(args, 1)?;
    Ok(json!(properties::unclaimed_keys(&database, &rows)))
}

#[cfg(test)]
mod tests {
    use crate::call_text;
    use serde_json::{Value, json};

    fn call(name: &str, args: Value) -> Result<Value, String> {
        let mut envelope: Value =
            serde_json::from_str(&call_text(name, &args.to_string())).unwrap();
        match envelope.get_mut("ok") {
            Some(value) => Ok(value.take()),
            None => Err(envelope["error"]["message"].as_str().unwrap().to_string()),
        }
    }

    fn ok(name: &str, args: Value) -> Value {
        call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn database() -> Value {
        json!({
            "properties": [
                {"id": "st", "name": "Status", "type": "select", "options": [
                    {"id": "a", "name": "Applied", "color": "blue"},
                    {"id": "r", "name": "Rejected", "color": "red"},
                    {"id": "z", "name": "Archived", "color": "gray"},
                ]},
                {"id": "due", "name": "Due", "type": "date", "dateFormat": "MMM d"},
                {"id": "made", "name": "Made", "type": "created"},
                {"id": "f", "name": "Follow-up", "type": "formula", "result": "checkbox",
                 "formula": "and(not(empty(prop(\"Due\"))), dateStart(prop(\"Due\")) <= today(), prop(\"Status\") != \"Rejected\")"},
                {"id": "d2", "name": "Next", "type": "formula", "result": "date",
                 "formula": "dateAdd(prop(\"Due\"), 1, \"day\")"},
                {"id": "bad", "name": "Bad", "type": "formula", "result": "text", "formula": "prop(\"Nope\")"},
            ],
            "views": [],
        })
    }

    fn rows() -> Value {
        json!([
            {"id": "r1", "title": "One", "properties": {"st": "a", "due": "2026-11-10"}, "created": 1_700_000_000_000_u64},
            {"id": "r2", "title": "Two", "properties": {"st": "r", "due": "2026-11-12"}, "created": 1_800_000_000_000_u64},
            {"id": "r3", "title": "Three", "properties": {}, "createdAt": 1_900_000_000_000_u64},
        ])
    }

    fn view(extra: Value) -> Value {
        let mut view = json!({
            "id": "v", "name": "V", "type": "table", "filters": [], "sorts": [],
            "groupBy": null, "dateProp": null, "hidden": [],
        });
        view.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        view
    }

    #[test]
    fn visible_rows_takes_the_day_and_applies_or_relative_dates_and_formulas() {
        let rule = |prop: &str, op: &str, extra: Value| {
            let mut rule = json!({"id": prop, "prop": prop, "op": op, "value": null});
            rule.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            rule
        };
        let v = view(json!({
            "filterMode": "or",
            "filters": [rule("due", "lte", json!({"relative": "yesterday"})), rule("st", "is", json!({"value": "z"}))],
            "sorts": [{"prop": "due", "dir": "desc"}],
        }));
        let shown = |today: &str| ok("visibleRows", json!([rows(), v, database(), today]));
        // on the 12th, "yesterday" is the 11th: only r1 (the 10th) is on or before it
        assert_eq!(shown("2026-11-12"), json!(["r1"]));
        assert_eq!(shown("2026-11-13"), json!(["r2", "r1"]));
        let due = view(json!({"filters": [rule("f", "checked", json!({}))]}));
        assert_eq!(
            ok(
                "visibleRows",
                json!([rows(), due, database(), "2026-11-12"])
            ),
            json!(["r1"])
        );
        // a created property filters by the row's `created` time, which stands for `createdAt`
        let made = view(json!({"filters": [rule("made", "gte", json!({"value": "2027-01-01"}))]}));
        assert_eq!(
            ok(
                "visibleRows",
                json!([rows(), made, database(), "2026-11-12"])
            ),
            json!(["r2", "r3"])
        );
    }

    #[test]
    fn today_is_required_and_checked() {
        let v = view(json!({}));
        for today in [
            json!(null),
            json!("tomorrow"),
            json!("2026-02-30"),
            json!(5),
        ] {
            let message = call("visibleRows", json!([rows(), v, database(), today])).unwrap_err();
            assert!(message.contains("argument 3"), "{message}");
        }
        assert!(call("visibleRows", json!([rows(), v, database()])).is_err());
        assert!(call("groupRows", json!([rows(), "st", database()])).is_err());
        assert!(call("formulaValues", json!([database(), rows()])).is_err());
        // a time of day is allowed, for now()
        ok(
            "formulaValues",
            json!([database(), rows(), "2026-11-12T08:30"]),
        );
    }

    #[test]
    fn group_rows_orders_hides_and_counts() {
        let v =
            view(json!({"groupBy": "st", "groupOrder": ["z", "", "a"], "groupHidden": ["r", ""]}));
        let groups = ok(
            "groupRows",
            json!([rows(), "st", database(), "2026-11-12", v]),
        );
        let summary: Vec<_> = groups
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                (
                    g["key"].clone(),
                    g["rows"].clone(),
                    g["count"].clone(),
                    g["hidden"].clone(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (json!("z"), json!([]), json!(0), json!(false)),
                (json!(null), json!(["r3"]), json!(1), json!(true)),
                (json!("a"), json!(["r1"]), json!(1), json!(false)),
                (json!("r"), json!(["r2"]), json!(1), json!(true)),
            ]
        );
        // without a view the groups are in the options' order, none hidden
        let plain = ok("groupRows", json!([rows(), "st", database(), "2026-11-12"]));
        assert_eq!(plain[0]["key"], json!(null));
        assert!(
            plain
                .as_array()
                .unwrap()
                .iter()
                .all(|g| g["hidden"] == json!(false))
        );
    }

    #[test]
    fn formula_values_are_values_or_errors_by_row_and_property() {
        let values = ok("formulaValues", json!([database(), rows(), "2026-11-12"]));
        assert_eq!(values["r1"]["f"], json!(true));
        assert_eq!(values["r2"]["f"], json!(false));
        assert_eq!(values["r3"]["f"], json!(false));
        assert_eq!(values["r1"]["d2"], json!("2026-11-11"));
        assert_eq!(values["r3"]["d2"], json!(null));
        assert_eq!(
            values["r1"]["bad"],
            json!({"error": "There is no property named Nope"})
        );
        // only formula properties are in a row's object
        assert_eq!(values["r1"].as_object().unwrap().len(), 3);
        // the same rows on another day
        let later = ok("formulaValues", json!([database(), rows(), "2026-11-09"]));
        assert_eq!(later["r1"]["f"], json!(false));
    }

    #[test]
    fn check_formula_says_where_it_stopped() {
        assert_eq!(
            ok("checkFormula", json!(["prop(\"Due\") + 1", database()])),
            json!({"ok": true})
        );
        assert_eq!(
            ok(
                "checkFormula",
                json!(["if(prop(\"Zip\"), 1, 2)", database()])
            ),
            json!({"error": "There is no property named Zip", "at": 8})
        );
        assert_eq!(
            ok("checkFormula", json!(["1 +", database()])),
            json!({"error": "Unexpected end of the formula", "at": 3})
        );
        // positions are in UTF-16 units, as a JavaScript string counts them
        assert_eq!(
            ok("checkFormula", json!(["\"😀\" + foo", database()]))["at"],
            json!(7)
        );
    }

    #[test]
    fn value_of_and_format_value_follow_the_database() {
        let page = json!({"id": "r1", "createdAt": 1_700_000_000_000_u64, "updatedAt": 5});
        assert_eq!(
            ok("valueOf", json!([page, "made", database()])).as_f64(),
            Some(1_700_000_000_000.0)
        );
        assert_eq!(ok("valueOf", json!([page, "made"])), json!(null));
        let due = &database()["properties"][1];
        assert_eq!(
            ok("formatValue", json!([due, "2026-04-08"])),
            json!("Apr 8")
        );
        let made = &database()["properties"][2];
        assert_eq!(
            ok("formatValue", json!([made, 1_700_000_000_000_u64])),
            json!("2023-11-14 22:13")
        );
        assert_eq!(
            ok("filterOpsFor", json!(["created"])),
            json!(["is", "isNot", "gt", "lt", "lte", "gte", "empty", "notEmpty"])
        );
    }
}
