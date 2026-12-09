use crate::model::{DatabaseDef, PageKind, PageMeta, PropType, PropValue, WorkspaceState};
use crate::tree;

pub const TITLE_PROP: &str = "title";
pub const CREATED_PROP: &str = "created";
pub const UPDATED_PROP: &str = "updated";

pub fn rows_of<'a>(state: &'a WorkspaceState, database_id: &str) -> Vec<&'a PageMeta> {
    tree::children_of(&state.pages, Some(database_id), false)
}

pub fn find_database_of<'a>(state: &'a WorkspaceState, page: &PageMeta) -> Option<&'a PageMeta> {
    let parent = state.pages.get(page.parent_id.as_deref()?)?;
    (parent.kind == PageKind::Database && parent.database.is_some()).then_some(parent)
}

pub fn value_of(row: &PageMeta, key: &str, schema: Option<&DatabaseDef>) -> PropValue {
    match key {
        TITLE_PROP => PropValue::Text(row.display_title().to_owned()),
        CREATED_PROP => PropValue::Number(row.created_at),
        UPDATED_PROP => PropValue::Number(row.updated_at),
        id => match schema
            .and_then(|db| super::schema::property(db, id))
            .map(|p| p.kind)
        {
            Some(PropType::Created) => PropValue::Number(row.created_at),
            Some(PropType::Edited) => PropValue::Number(row.updated_at),
            _ => row.properties.get(id).cloned().unwrap_or_default(),
        },
    }
}
