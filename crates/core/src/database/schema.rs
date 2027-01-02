use super::{CREATED_PROP, TITLE_PROP, UPDATED_PROP};
use crate::model::{
    COLORS, ChartDef, ChartY, DatabaseDef, PropDef, PropType, SelectOption, ViewDef,
};

#[rustfmt::skip]
pub const VIEW_LABELS: &[(&str, &str)] = &[
    ("table", "Table"), ("board", "Board"), ("calendar", "Calendar"),
    ("list", "List"), ("gallery", "Gallery"),
    ("chart", "Chart"), ("timeline", "Timeline"),
];

pub(super) fn property<'a>(schema: &'a DatabaseDef, id: &str) -> Option<&'a PropDef> {
    schema.properties.iter().find(|p| p.id == id)
}

pub fn new_option(name: &str, index: usize, new_id: &mut dyn FnMut() -> String) -> SelectOption {
    SelectOption {
        color: COLORS[index % COLORS.len()].into(),
        id: new_id(),
        name: name.into(),
    }
}

pub fn new_view(kind: &str, database: &DatabaseDef, new_id: &mut dyn FnMut() -> String) -> ViewDef {
    let first = |accepts: fn(PropType) -> bool| {
        database
            .properties
            .iter()
            .find(|p| accepts(p.kind))
            .map(|p| p.id.clone())
    };
    let mut view = ViewDef {
        id: new_id(),
        kind: kind.into(),
        name: VIEW_LABELS
            .iter()
            .find_map(|&(key, label)| (key == kind).then_some(label))
            .unwrap_or(kind)
            .into(),
        ..ViewDef::default()
    };
    match kind {
        "board" => view.group_by = first(|t| t == PropType::Select),
        "calendar" | "timeline" => {
            view.date_prop = first(|t| t == PropType::Date);
            view.zoom = (kind == "timeline").then(|| String::from("month"));
        }
        "chart" => {
            view.chart = Some(ChartDef {
                kind: "column".into(),
                x: first(|t| {
                    matches!(
                        t,
                        PropType::Select
                            | PropType::MultiSelect
                            | PropType::Checkbox
                            | PropType::Date
                    )
                })
                .unwrap_or_else(|| TITLE_PROP.into()),
                sort: "x".into(),
                y: ChartY {
                    function: "countAll".into(),
                    property: None,
                },
                ..ChartDef::default()
            });
        }
        _ => {}
    }
    view
}

pub(crate) fn standard_views(
    database: &DatabaseDef,
    ids: &mut dyn FnMut() -> String,
) -> Vec<ViewDef> {
    let mut views = vec![new_view("table", database, ids)];
    for (kind, column) in [("board", PropType::Select), ("calendar", PropType::Date)] {
        if database.properties.iter().any(|p| p.kind == column) {
            views.push(new_view(kind, database, ids));
        }
    }
    views
}

pub fn default_database(new_id: &mut dyn FnMut() -> String) -> DatabaseDef {
    let status = PropDef {
        id: new_id(),
        name: "Status".into(),
        kind: PropType::Select,
        options: [("To do", 0), ("Doing", 5), ("Done", 4)]
            .into_iter()
            .map(|(name, color)| new_option(name, color, new_id))
            .collect(),
        ..PropDef::default()
    };
    let date = PropDef {
        id: new_id(),
        name: "Date".into(),
        kind: PropType::Date,
        ..PropDef::default()
    };
    let mut schema = DatabaseDef {
        properties: vec![status, date],
        ..DatabaseDef::default()
    };
    schema.views = standard_views(&schema, new_id);
    schema
}

pub fn type_name(kind: PropType) -> &'static str {
    use PropType::{
        Button, Checkbox, Created, Date, Edited, Formula, Id, MultiSelect, Number, Relation,
        Rollup, Select, Text, Url,
    };
    match kind {
        Text => "text",
        Number => "number",
        Select => "select",
        MultiSelect => "multiSelect",
        Date => "date",
        Checkbox => "checkbox",
        Url => "url",
        Relation => "relation",
        Formula => "formula",
        Created => "created",
        Edited => "edited",
        Rollup => "rollup",
        Button => "button",
        Id => "id",
    }
}

pub fn prop_type(database: &DatabaseDef, prop_id: &str) -> Option<&'static str> {
    match prop_id {
        TITLE_PROP => Some("title"),
        CREATED_PROP | UPDATED_PROP => Some("number"),
        id => property(database, id).map(|p| type_name(p.kind)),
    }
}

pub fn result_type(prop: &PropDef) -> &'static str {
    match prop.kind {
        PropType::Rollup => prop
            .rollup
            .as_ref()
            .map_or("text", |r| crate::aggregate::result_kind(&r.function)),
        PropType::Formula => match prop.result.as_deref() {
            Some("number") => "number",
            Some("checkbox") => "checkbox",
            Some("date") => "date",
            _ => "text",
        },
        kind => type_name(kind),
    }
}
