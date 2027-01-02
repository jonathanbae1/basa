//! Lookups and small helpers: anchors, daily notes, links, search, tags, templates, the page
//! tree, frontmatter keys, property names, and the model's constants and constructors.

use super::{Args, Func, Res, page_from, with_state};
use basa_core::daily::{Date, date_key, parse_date_key};
use basa_core::model::{COLORS, PageMeta, PropType, WorkspaceState};
use basa_core::{
    anchors, database, frontmatter, links, migrations, page_file, recurring, search, tags, tasks,
    templates, tree,
};
use basa_core::{
    db_actions::PICKER_TYPES,
    timeline::{DEFAULT_ZOOM, MAX_TICKS, Zoom},
};
use serde_json::{Map, Value, json};

pub const TABLE: &[(&str, Func)] = &[
    ("constants", constants),
    ("isBlockAnchor", is_block_anchor),
    ("splitDue", split_due_of),
    ("quickDue", quick_due_of),
    ("whenSuggestions", when_suggestions),
    ("parseRich", parse_rich),
    ("canonicalRich", canonical_rich),
    ("dateKey", date_key_of),
    ("parseDateKey", parse_date_key_of),
    ("pageIdFromHref", page_id_from_href),
    ("foldText", fold_text),
    ("findPagesByTitle", find_pages_by_title),
    ("pageIdByTitle", page_id_by_title),
    ("resolveLinkTarget", resolve_link_target),
    ("tagColor", tag_color),
    ("findTemplatesPage", find_templates_page),
    ("ancestorsOf", ancestors_of),
    ("isEffectivelyTrashed", is_effectively_trashed),
    ("findKey", find_key),
    ("reservedPropertyName", reserved_property_name),
    ("calloutTone", callout_tone),
    ("displayTitle", display_title),
    ("emptyWorkspace", empty_workspace),
    ("newPageMeta", new_page_meta),
];

/// The names of every constant the editor imports, with the core's value.
pub fn constants(_: &Args) -> Res<Value> {
    let prop_types: Vec<PropType> = [
        PropType::Text,
        PropType::Number,
        PropType::Select,
        PropType::MultiSelect,
        PropType::Date,
        PropType::Checkbox,
        PropType::Url,
        PropType::Relation,
        PropType::Id,
    ]
    .into();
    let view_labels: Map<String, Value> = database::VIEW_LABELS
        .iter()
        .map(|(kind, label)| (kind.to_string(), json!(label)))
        .collect();
    let view_types: Vec<&str> = database::VIEW_LABELS
        .iter()
        .map(|(kind, _)| *kind)
        .collect();
    let day_width: Map<String, Value> = Zoom::ALL
        .into_iter()
        .map(|zoom| (zoom.name().into(), json!(zoom.day_width())))
        .collect();
    Ok(json!({
        "TITLE_PROP": database::TITLE_PROP,
        "VIEW_LABELS": view_labels,
        "VIEW_TYPES": view_types,
        "PROP_TYPES": prop_types,
        "PICKER_TYPES": PICKER_TYPES,
        "ZOOMS": Zoom::ALL,
        "DEFAULT_ZOOM": DEFAULT_ZOOM,
        "DAY_WIDTH": day_width,
        "MAX_TICKS": MAX_TICKS,
        "COLORS": COLORS,
        "CALLOUT_TONES": CALLOUT_TONES,
        "MIN_COLUMN_WIDTH": migrations::MIN_COLUMN_WIDTH,
        "MAX_COLUMN_WIDTH": migrations::MAX_COLUMN_WIDTH,
        "RECURRENCE_KEYS": recurring::RECURRENCE_KEYS,
        "MANAGED_KEYS": frontmatter::MANAGED_KEYS,
        "MAX_INPUT_BYTES": basa_core::envelope::MAX_INPUT_BYTES,
        "LEGACY_STORAGE_PREFIX": basa_core::legacy_layout::STORAGE_PREFIX,
    }))
}

/// The four tones `callout_tone` answers with (`model.ts`, `CALLOUT_TONES`); the core has no list.
const CALLOUT_TONES: [&str; 4] = ["note", "tip", "warning", "danger"];

fn is_block_anchor(args: &Args) -> Res<Value> {
    Ok(json!(anchors::is_block_anchor(args.str(0)?)))
}

/// A task paragraph's text read for its due marker (FORMAT TASK-1 to TASK-3): `{text, due, remindAt}`, the last two
/// `null` when there is no valid marker or no valid time.
fn split_due_of(args: &Args) -> Res<Value> {
    let split = tasks::split_due(args.str(0)?);
    Ok(json!({"text": split.text, "due": split.due, "remindAt": split.remind_at}))
}

fn parse_rich(args: &Args) -> Res<Value> {
    let result =
        basa_core::rich_blocks::parse(args.str(0)?, args.str(1)?, args.str(2)?, args.str(3)?);
    Ok(match result {
        Ok(block) => json!({"block": block}),
        Err(warning) => json!({"warning": warning}),
    })
}

/// The normal YAML text of a fence block that `parseRich` returned, or `null` for a callout block.
fn canonical_rich(args: &Args) -> Res<Value> {
    let block: Value = args.typed(0)?;
    Ok(basa_core::rich_blocks::canonical(&block).map_or(Value::Null, Value::String))
}

fn quick_due_of(args: &Args) -> Res<Value> {
    Ok(match tasks::quick_due(args.str(0)?, args.str(1)?) {
        Some((text, due, time)) => json!({"text": text, "due": due, "remindAt": time}),
        None => Value::Null,
    })
}

/// The date keys that words like `next fri` or `다음 주 금요일` can mean on the day `today`, best reading first.
fn when_suggestions(args: &Args) -> Res<Value> {
    let today = parse_date_key(args.str(1)?).ok_or("argument 1 must be a date key")?;
    let dates = basa_core::when::parse_when(args.str(0)?, today);
    Ok(json!(dates.into_iter().map(date_key).collect::<Vec<_>>()))
}

/// `[year, month (1 to 12), day]` of a local calendar date, as the loader reads it from `Date`.
fn date_key_of(args: &Args) -> Res<Value> {
    let (year, month, day) = (args.typed(0)?, args.typed(1)?, args.typed(2)?);
    Ok(json!(date_key(Date::new(year, month, day))))
}

fn parse_date_key_of(args: &Args) -> Res<Value> {
    Ok(match parse_date_key(args.str(0)?) {
        Some(date) => json!([date.year, date.month, date.day]),
        None => Value::Null,
    })
}

fn page_id_from_href(args: &Args) -> Res<Value> {
    Ok(json!(links::page_id_from_href(args.str(0)?)))
}

fn fold_text(args: &Args) -> Res<Value> {
    Ok(json!(search::fold_text(args.str(0)?)))
}

fn ids(pages: Vec<&PageMeta>) -> Value {
    Value::Array(pages.into_iter().map(|page| json!(page.id)).collect())
}

fn find_pages_by_title(args: &Args) -> Res<Value> {
    let (query, limit) = (args.str(1)?, args.usize(2)?);
    with_state(args.get(0), |state| {
        ids(search::find_pages_by_title(state, query, limit))
    })
}

fn page_id_by_title(args: &Args) -> Res<Value> {
    let title = args.str(1)?;
    with_state(args.get(0), |state| {
        json!(search::page_id_by_title(state, title))
    })
}

fn resolve_link_target(args: &Args) -> Res<Value> {
    let target = args.str(1)?;
    with_state(args.get(0), |state| {
        json!(search::resolve_link_target(state, target))
    })
}

fn tag_color(args: &Args) -> Res<Value> {
    Ok(json!(tags::tag_color(args.str(0)?)))
}

fn find_templates_page(args: &Args) -> Res<Value> {
    with_state(args.get(0), |state: &WorkspaceState| {
        json!(templates::find_templates_page(state).map(|page| &page.id))
    })
}

fn ancestors_of(args: &Args) -> Res<Value> {
    let id = args.str(1)?;
    with_state(args.get(0), |state| {
        ids(tree::ancestors_of(&state.pages, id))
    })
}

fn is_effectively_trashed(args: &Args) -> Res<Value> {
    let id = args.str(1)?;
    with_state(args.get(0), |state| {
        json!(tree::is_effectively_trashed(&state.pages, id))
    })
}

fn find_key(args: &Args) -> Res<Value> {
    Ok(json!(frontmatter::find_key(args.object(0)?, args.str(1)?)))
}

fn reserved_property_name(args: &Args) -> Res<Value> {
    Ok(json!(page_file::reserved_property_name(args.str(0)?)))
}

fn callout_tone(args: &Args) -> Res<Value> {
    Ok(json!(basa_core::markdown::parse::support::callout_tone(
        args.str(0)?
    )))
}

/// The title of a page, or `Untitled`; the argument is the stored title, `null` for no page.
fn display_title(args: &Args) -> Res<Value> {
    Ok(match args.get(0).as_str() {
        Some(title) => {
            let mut page = PageMeta::new(String::new(), None, String::new());
            page.title = title.to_string();
            json!(page.display_title())
        }
        None => json!(basa_core::model::UNTITLED),
    })
}

fn empty_workspace(_: &Args) -> Res<Value> {
    serde_json::to_value(WorkspaceState::default()).map_err(|e| e.to_string().into())
}

/// `model.ts` `newPageMeta`: the core's defaults for a new page, without the fields only the
/// core has (`path`, `idStored`, `orderKey`), then the caller's fields over them.
fn new_page_meta(args: &Args) -> Res<Value> {
    let fields = args.object(0)?;
    let created = fields.get("createdAt").cloned().unwrap_or(json!(0));
    let mut base = fields.clone();
    base.entry("createdAt").or_insert(created.clone());
    base.entry("updatedAt").or_insert(created);
    let page = page_from(&Value::Object(base))?;
    let mut meta = serde_json::to_value(&page).map_err(|e| e.to_string())?;
    let map = meta
        .as_object_mut()
        .ok_or("a page serializes as an object")?;
    for key in ["path", "idStored", "orderKey"] {
        map.remove(key);
    }
    // anything else the caller put on the record stays, as in the spread of the TypeScript
    for (key, value) in fields {
        map.entry(key.clone()).or_insert(value.clone());
    }
    Ok(meta)
}
