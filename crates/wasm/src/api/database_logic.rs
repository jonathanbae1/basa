//! Wire adapters for the database view operations and command planners.
use super::database::{pages_from, today_arg};
use super::{Args, Func, Res, page_from, with_state};
use crate::host::{self, Kind};
use basa_core::commands::Command;
use basa_core::db_actions::{self as actions, Created, RelationPlan};
use basa_core::formula::Formulas;
use basa_core::model::{PageMeta, WorkspaceState};
use basa_core::timeline::{self, Calendar, DragMode, Span, Zoom};
use basa_core::{cell_values, relation, sub_item_view, template_values, view_columns};
use serde_json::{Value, json};
use std::cell::Cell;

pub(super) const TABLE: &[(&str, Func)] = &[
    ("dayNumber", |a| Ok(json!(timeline::day_number(a.str(0)?)))),
    ("dayKey", day_key),
    ("timelineBars", timeline_bars),
    ("canDrag", |a| {
        Ok(json!(timeline::can_drag(
            a.opt(0)?.as_ref(),
            a.opt(1)?.as_ref()
        )))
    }),
    ("dragSpan", |a| {
        Ok(json!(timeline::drag_span(
            a.typed(0)?,
            DragMode::parse(a.str(1)?),
            a.i64(2)?
        )))
    }),
    ("daysFor", |a| {
        Ok(json!(timeline::days_for(a.f64(0)?, zoom(a, 1)?)))
    }),
    ("dropCommand", drop_command),
    ("axisRange", |a| {
        Ok(json!(timeline::axis_range(
            &a.typed::<Vec<Span>>(0)?,
            axis_day(a, 1)?,
            zoom(a, 2)?
        )))
    }),
    ("axisOf", |a| {
        Ok(json!(timeline::axis_of(
            axis_day(a, 0)?,
            axis_day(a, 1)?,
            zoom(a, 2)?
        )))
    }),
    ("openingScroll", |a| {
        Ok(json!(timeline::opening_scroll(
            &a.typed::<Vec<Span>>(0)?,
            a.i64(1)?,
            a.i64(2)?,
            zoom(a, 3)?,
            a.f64(4)?
        )))
    }),
    ("clampSpan", |a| {
        Ok(json!(timeline::clamp_span(
            a.typed(0)?,
            a.i64(1)?,
            a.i64(2)?
        )))
    }),
    ("dependencyEdges", dependency_edges),
    ("arrowPath", |a| {
        Ok(json!(timeline::arrow_path(
            a.f64(0)?,
            a.f64(1)?,
            a.f64(2)?,
            a.f64(3)?,
            a.f64(4)?
        )))
    }),
    ("shownIndexes", |a| {
        Ok(json!(view_columns::shown_indexes(
            &a.typed(0)?,
            &a.typed(1)?
        )))
    }),
    ("hiddenIndexes", |a| {
        Ok(json!(view_columns::hidden_indexes(
            &a.typed(0)?,
            &a.typed(1)?
        )))
    }),
    ("toggleShown", |a| {
        Ok(json!(view_columns::toggle_shown(
            &a.typed(0)?,
            &a.typed(1)?,
            a.str(2)?
        )))
    }),
    ("moveShown", |a| {
        Ok(json!(view_columns::move_shown(
            &a.typed(0)?,
            &a.typed(1)?,
            a.str(2)?,
            &a.typed(3)?
        )))
    }),
    ("frozenCount", frozen_count),
    ("groupKeyOf", |a| {
        Ok(json!(view_columns::group_key_of(
            a.opt::<String>(0)?.as_deref()
        )))
    }),
    ("reorderGroups", |a| {
        Ok(json!(view_columns::reorder_groups(
            &a.typed::<Vec<String>>(0)?,
            a.str(1)?,
            &a.typed(2)?
        )))
    }),
    ("toggleGroupHidden", |a| {
        Ok(json!(view_columns::toggle_group_hidden(
            &a.typed(0)?,
            a.str(1)?
        )))
    }),
    ("withCalc", |a| {
        Ok(json!(view_columns::with_calc(
            &a.typed(0)?,
            a.str(1)?,
            a.opt::<String>(2)?.as_deref()
        )))
    }),
    ("isNested", |a| {
        Ok(json!(sub_item_view::is_nested(&a.typed(0)?, &a.typed(1)?)))
    }),
    ("shownNodes", shown_nodes),
    ("planTurnOn", plan_turn_on),
    ("readTemplateValues", |a| {
        Ok(json!(template_values::read_template_values(
            &a.typed(0)?,
            a.object(1)?
        )))
    }),
    ("isTemplateComputed", |a| {
        Ok(json!(template_values::is_computed(&a.typed(0)?)))
    }),
    ("cellValue", |a| {
        Ok(cell_values::cell_value(
            &a.typed(0)?,
            &row(a, 1)?,
            a.opt(2)?.as_ref(),
        ))
    }),
    ("cellValues", |a| {
        Ok(json!(cell_values::cell_values(
            &a.typed(0)?,
            &rows(a, 1)?,
            a.opt(2)?.as_ref()
        )))
    }),
    ("hasComputed", |a| {
        Ok(json!(cell_values::has_computed(&a.typed(0)?)))
    }),
    ("planDatabaseSet", plan_database_set),
    ("planMoveViewProperty", plan_move_view_property),
    ("planInsertProperty", plan_insert_property),
    ("planSetDescription", plan_set_description),
    ("planSetDefaultTemplate", plan_set_default_template),
    ("planSetValue", plan_set_value),
    ("planSetOptionValue", plan_set_option_value),
    ("planCreateRow", plan_create_row),
    ("planCreateRowFromTemplate", plan_create_row_from_template),
    ("planCreateDefaultRow", plan_create_default_row),
    ("planCreateTemplate", plan_create_template),
    ("templatesOf", templates_of),
    ("templateTitle", |a| {
        Ok(json!(actions::template_title(a.str(0)?)))
    }),
    ("templateTarget", template_target),
    ("freeName", |a| {
        Ok(json!(actions::free_name(&a.typed(0)?, a.str(1)?)))
    }),
    ("linksOf", |a| Ok(json!(relation::links_of(&a.typed(0)?)))),
    ("isReverseRelation", |a| {
        Ok(json!(actions::is_reverse_relation(&a.typed(0)?)))
    }),
    ("isComputedProp", |a| {
        Ok(json!(actions::is_computed_prop(&a.typed(0)?)))
    }),
    ("reverseOfProp", reverse_of_prop),
    ("planRemoveProperty", plan_remove_property),
    ("planSetReverseShown", plan_set_reverse_shown),
    ("planSetRelationLink", plan_set_relation_link),
    ("planSetReverseLink", plan_set_reverse_link),
];

fn with_pages(a: &Args, f: impl FnOnce(&WorkspaceState) -> Res<Value>) -> Res<Value> {
    if !a.get(0).is_null() {
        a.object(0)?;
    }
    with_state(a.get(0), f)?
}

fn zoom(a: &Args, index: usize) -> Res<Zoom> {
    let text = a.str(index)?;
    Zoom::parse(text).ok_or_else(|| format!("argument {index}: unknown zoom {text}").into())
}

fn axis_day(a: &Args, index: usize) -> Res<i64> {
    let day = a.i64(index)?;
    // Date arithmetic uses an i32 civil year. Leave room for the axis padding and alignment.
    if day.unsigned_abs() > 700_000_000_000 {
        return Err(format!("argument {index}: Invalid time value").into());
    }
    Ok(day)
}

fn now(a: &Args, index: usize) -> Res<f64> {
    Ok(a.i64(index)? as f64)
}

fn row(a: &Args, index: usize) -> Res<PageMeta> {
    page_from(a.get(index)).map_err(|e| format!("argument {index}: {}", e.message).into())
}

fn rows(a: &Args, index: usize) -> Res<Vec<PageMeta>> {
    a.array(index)?;
    pages_from(a, index).map_err(|e| format!("argument {index}: {}", e.message).into())
}

fn day_key(a: &Args) -> Res<Value> {
    timeline::day_key(a.i64(0)?)
        .map(Value::String)
        .map_err(|e| e.to_string().into())
}

fn drop_command(a: &Args) -> Res<Value> {
    let span: Span = a.typed(1)?;
    for day in [span.start, span.end] {
        if day.unsigned_abs() > 100_000_000 {
            return Err("Invalid time value".into());
        }
    }
    Ok(json!(timeline::drop_command(
        a.str(0)?,
        span,
        &a.typed(2)?,
        a.opt(3)?.as_ref(),
        now(a, 4)?
    )))
}

#[derive(Default)]
struct HostCalendar {
    invalid_reply: Cell<bool>,
}

impl Calendar for HostCalendar {
    fn utc_offset_minutes(&self, ms: f64) -> f64 {
        let offset = host::ask(Kind::UtcOffset, &ms.to_string())
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|n| n.is_finite());
        if let Some(offset) = offset {
            return offset;
        }
        self.invalid_reply.set(true);
        f64::NAN
    }
}

fn timeline_bars(a: &Args) -> Res<Value> {
    let id = a.str(1)?;
    let database = a.typed(2)?;
    let view = a.typed(3)?;
    let rows = rows(a, 4)?;
    let today = today_arg(a, 5)?;
    if !a.get(0).is_null() {
        a.object(0)?;
    }
    let calendar = HostCalendar::default();
    let encode = |fx: Option<&Formulas>| {
        let result = timeline::timeline_bars(fx, &database, &view, &rows, &calendar);
        let bars: Vec<_> = result
            .bars
            .iter()
            .map(|(row, span)| json!({"id": row.id, "start": span.start, "end": span.end}))
            .collect();
        let undated: Vec<_> = result.undated.iter().map(|row| row.id.as_str()).collect();
        json!({"start": result.start, "end": result.end, "bars": bars, "undated": undated})
    };
    let (start, end) = timeline::timeline_props(&database, &view);
    let value = if timeline::needs_computed(start) || timeline::needs_computed(end) {
        with_state(a.get(0), |state| {
            encode(Some(&Formulas::in_workspace(state, id, &database, today)))
        })?
    } else {
        encode(None)
    };
    if calendar.invalid_reply.get() {
        return Err("UTC offset host callback must reply with a number".into());
    }
    Ok(value)
}

fn dependency_edges(a: &Args) -> Res<Value> {
    let database = a.typed(1)?;
    let entries = a.array(2)?;
    let supplied = entries
        .iter()
        .filter(|entry| !entry.is_string())
        .map(|entry| page_from(entry).map_err(|e| format!("argument 2: {}", e.message).into()))
        .collect::<Res<Vec<_>>>()?;
    with_pages(a, |state| {
        let mut supplied = supplied.iter();
        let rows: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry.as_str() {
                Some(id) => state.pages.get(id),
                None => supplied.next(),
            })
            .collect();
        Ok(json!(timeline::dependency_edges(state, &database, &rows)))
    })
}

fn frozen_count(a: &Args) -> Res<Value> {
    let frozen = (!a.get(0).is_null()).then(|| a.i64(0)).transpose()?;
    let shown = usize::try_from(a.i64(1)?)
        .map_err(|_| "argument 1 must be a non-negative integer in range")?;
    Ok(json!(view_columns::frozen_count(frozen, shown)))
}

fn shown_nodes(a: &Args) -> Res<Value> {
    let nodes: Vec<_> = a.typed(0)?;
    let collapsed = a.typed(1)?;
    let mut shown = sub_item_view::shown_nodes(&nodes, &collapsed)
        .into_iter()
        .peekable();
    let indexes: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            if shown.peek().is_some_and(|&next| std::ptr::eq(node, next)) {
                shown.next();
                Some(index)
            } else {
                None
            }
        })
        .collect();
    Ok(json!(indexes))
}

fn plan(commands: Option<Vec<Command>>) -> Value {
    commands.map_or(Value::Null, |commands| json!({ "commands": commands }))
}

fn relation_plan(result: Option<RelationPlan>) -> Value {
    match result {
        Some(RelationPlan::Refused(reason)) => json!({ "refused": reason }),
        Some(RelationPlan::Send(commands)) => plan(Some(commands)),
        None => Value::Null,
    }
}

fn creation(Created { id, commands }: Created) -> Value {
    json!({ "id": id, "commands": commands })
}

fn plan_turn_on(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(sub_item_view::plan_turn_on(
            s,
            a.str(1)?,
            a.typed(2)?,
            &mut host::new_id,
            now(a, 3)?,
        )))
    })
}

fn plan_database_set(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_database_set(
            s,
            a.str(1)?,
            a.typed(2)?,
            &a.typed::<Vec<String>>(3)?,
            &mut host::new_id,
            now(a, 4)?,
        )))
    })
}

fn plan_move_view_property(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_move_view_property(
            s,
            a.str(1)?,
            a.str(2)?,
            a.str(3)?,
            &a.typed(4)?,
            &mut host::new_id,
            now(a, 5)?,
        )))
    })
}

fn plan_insert_property(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_insert_property(
            s,
            a.str(1)?,
            a.typed(2)?,
            &a.typed(3)?,
            a.opt::<String>(4)?.as_deref(),
            &mut host::new_id,
            now(a, 5)?,
        )))
    })
}

fn plan_set_description(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_set_description(
            s,
            a.str(1)?,
            a.str(2)?,
            &mut host::new_id,
            now(a, 3)?,
        )))
    })
}

fn plan_set_default_template(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_set_default_template(
            s,
            a.str(1)?,
            a.opt::<String>(2)?.as_deref(),
            &mut host::new_id,
            now(a, 3)?,
        )))
    })
}

fn plan_set_value(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(Some(actions::plan_set_value(
            s,
            a.str(1)?,
            a.str(2)?,
            a.typed(3)?,
            now(a, 4)?,
        ))))
    })
}

fn plan_set_option_value(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_set_option_value(
            s,
            a.str(1)?,
            a.str(2)?,
            a.str(3)?,
            a.str(4)?,
            &a.typed::<Vec<String>>(5)?,
            a.typed(6)?,
            &mut host::new_id,
            now(a, 7)?,
        )))
    })
}

fn plan_create_row(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(creation(actions::plan_create_row(
            s,
            a.str(1)?,
            &a.typed(2)?,
            a.str(3)?,
            &mut host::new_id,
            now(a, 4)?,
        )))
    })
}

fn plan_create_row_from_template(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(creation(actions::plan_create_row_from_template(
            s,
            a.str(1)?,
            a.str(2)?,
            &a.typed(3)?,
            &mut host::new_id,
            now(a, 4)?,
            a.typed(5)?,
        )))
    })
}

fn plan_create_default_row(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(creation(actions::plan_create_default_row(
            s,
            a.str(1)?,
            &a.typed(2)?,
            &mut host::new_id,
            now(a, 3)?,
            a.typed(4)?,
        )))
    })
}

fn plan_create_template(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(creation(actions::plan_create_template(
            s,
            a.str(1)?,
            &mut host::new_id,
            now(a, 2)?,
        )))
    })
}

fn templates_of(a: &Args) -> Res<Value> {
    let db_id = a.str(1)?;
    with_pages(a, |s| {
        Ok(json!(
            actions::templates_of(s, db_id)
                .into_iter()
                .map(|page| &page.id)
                .collect::<Vec<_>>()
        ))
    })
}

fn template_target(a: &Args) -> Res<Value> {
    let page = a.str(1)?;
    with_pages(a, |s| {
        Ok(s.pages
            .get(page)
            .and_then(|page| actions::template_target(s, page))
            .map_or(
                Value::Null,
                |target| json!({ "id": target.id, "database": target.database }),
            ))
    })
}

fn reverse_of_prop(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(actions::reverse_of_prop(s, a.str(1)?, a.str(2)?).map_or(
            Value::Null,
            |(db_id, prop)| json!({ "dbId": db_id, "prop": prop }),
        ))
    })
}

fn plan_remove_property(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_remove_property(
            s,
            a.str(1)?,
            a.str(2)?,
            &mut host::new_id,
            now(a, 3)?,
        )))
    })
}

fn plan_set_reverse_shown(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(plan(actions::plan_set_reverse_shown(
            s,
            a.str(1)?,
            &a.typed(2)?,
            a.typed(3)?,
            a.str(4)?,
            &mut host::new_id,
            now(a, 5)?,
        )))
    })
}

fn plan_set_relation_link(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(relation_plan(actions::plan_set_relation_link(
            s,
            a.str(1)?,
            a.str(2)?,
            &a.typed(3)?,
            a.str(4)?,
            a.typed(5)?,
            now(a, 6)?,
        )))
    })
}

fn plan_set_reverse_link(a: &Args) -> Res<Value> {
    with_pages(a, |s| {
        Ok(relation_plan(actions::plan_set_reverse_link(
            s,
            a.str(1)?,
            &a.typed(2)?,
            a.str(3)?,
            a.typed(4)?,
            now(a, 5)?,
        )))
    })
}
