//! Table visibility and setup for self-relations.
use crate::commands::Command;
use crate::database::sub_items::SubItemNode;
use crate::db_actions::{database_of, free_name, plan_database_set};
use crate::model::{DatabaseDef, PropDef, PropType, RelationDef, ViewDef, WorkspaceState};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelfRelation {
    SubItems,
    Dependencies,
}

pub fn is_nested(database: &DatabaseDef, view: &ViewDef) -> bool {
    database.sub_items.as_ref().is_some_and(|id| !id.is_empty())
        && view.sub_items.as_deref() != Some("flat")
}

pub fn shown_nodes<'a>(
    nodes: &'a [SubItemNode],
    collapsed: &BTreeSet<String>,
) -> Vec<&'a SubItemNode> {
    let mut hide_below = None;
    nodes
        .iter()
        .filter(|node| {
            if hide_below.is_some_and(|depth| node.depth > depth) {
                return false;
            }
            hide_below = (node.children > 0 && collapsed.contains(&node.id)).then_some(node.depth);
            true
        })
        .collect()
}

pub fn with_self_relation(
    database: &DatabaseDef,
    db_id: &str,
    key: SelfRelation,
    new_id: &mut dyn FnMut() -> String,
) -> DatabaseDef {
    let (forward, reverse, limit) = match key {
        SelfRelation::SubItems => ("Parent item", "Sub-items", Some(1)),
        SelfRelation::Dependencies => ("Blocked by", "Blocking", None),
    };
    let mut next = database.clone();
    let id = new_id();
    next.properties.push(make_prop(
        id.clone(),
        free_name(database, forward),
        db_id,
        None,
        limit,
    ));
    next.properties.push(make_prop(
        new_id(),
        free_name(&next, reverse),
        db_id,
        Some(id.clone()),
        None,
    ));
    *slot(&mut next, key) = Some(id);
    next
}

fn make_prop(
    id: String,
    name: String,
    db_id: &str,
    reverse_of: Option<String>,
    limit: Option<u32>,
) -> PropDef {
    PropDef {
        id,
        name,
        kind: PropType::Relation,
        relation: Some(RelationDef {
            database: Some(db_id.into()),
            reverse_of,
            limit,
        }),
        ..PropDef::default()
    }
}

fn slot(database: &mut DatabaseDef, key: SelfRelation) -> &mut Option<String> {
    match key {
        SelfRelation::SubItems => &mut database.sub_items,
        SelfRelation::Dependencies => &mut database.dependencies,
    }
}

pub fn plan_turn_on(
    state: &WorkspaceState,
    db_id: &str,
    key: SelfRelation,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let database = database_of(state, db_id)?;
    let current = match key {
        SelfRelation::SubItems => &database.sub_items,
        SelfRelation::Dependencies => &database.dependencies,
    };
    let next = if current.is_some() {
        database.clone()
    } else {
        with_self_relation(database, db_id, key, new_id)
    };
    plan_database_set(state, db_id, next, &[], new_id, now)
}

#[cfg(test)]
mod tests;
