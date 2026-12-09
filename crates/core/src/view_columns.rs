//! Property and group ordering in database views.
use crate::model::{DatabaseDef, ViewDef};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Before,
    After,
}

impl<'de> Deserialize<'de> for Side {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = Option::<String>::deserialize(d)?;
        Ok(if text.as_deref() == Some("after") {
            Self::After
        } else {
            Self::Before
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub id: String,
    #[serde(default)]
    pub side: Side,
}

impl Anchor {
    pub(crate) fn position(&self, ids: impl IntoIterator<Item = impl AsRef<str>>) -> Option<usize> {
        ids.into_iter()
            .position(|id| id.as_ref() == self.id)
            .map(|i| i + usize::from(self.side == Side::After))
    }
}

pub fn shown_indexes(database: &DatabaseDef, view: &ViewDef) -> Vec<usize> {
    let props = &database.properties;
    if let Some(ids) = &view.properties {
        let mut seen = HashSet::new();
        ids.iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| props.iter().position(|prop| prop.id == *id))
            .collect()
    } else {
        props
            .iter()
            .enumerate()
            .filter(|(_, prop)| !view.hidden.contains(&prop.id))
            .map(|(i, _)| i)
            .collect()
    }
}

pub fn shown_ids(database: &DatabaseDef, view: &ViewDef) -> Vec<String> {
    shown_indexes(database, view)
        .into_iter()
        .map(|i| database.properties[i].id.clone())
        .collect()
}

pub fn hidden_indexes(database: &DatabaseDef, view: &ViewDef) -> Vec<usize> {
    let shown: HashSet<_> = shown_indexes(database, view)
        .into_iter()
        .map(|i| &database.properties[i].id)
        .collect();
    database
        .properties
        .iter()
        .enumerate()
        .filter(|(_, prop)| !shown.contains(&prop.id))
        .map(|(i, _)| i)
        .collect()
}

pub fn with_shown(view: &ViewDef, ids: &[String]) -> ViewDef {
    replace_shown(view, ids.to_vec())
}

fn replace_shown(view: &ViewDef, ids: Vec<String>) -> ViewDef {
    ViewDef {
        properties: Some(ids),
        hidden: Vec::new(),
        ..view.clone()
    }
}

fn toggle(ids: &mut Vec<String>, id: &str) {
    if ids.iter().any(|item| item == id) {
        ids.retain(|item| item != id);
    } else {
        ids.push(id.to_owned());
    }
}

pub fn toggle_shown(database: &DatabaseDef, view: &ViewDef, prop_id: &str) -> ViewDef {
    if view.properties.is_some() {
        let mut ids = shown_ids(database, view);
        toggle(&mut ids, prop_id);
        replace_shown(view, ids)
    } else {
        let mut next = view.clone();
        toggle(&mut next.hidden, prop_id);
        next
    }
}

pub fn move_shown(
    database: &DatabaseDef,
    view: &ViewDef,
    prop_id: &str,
    anchor: &Anchor,
) -> Option<ViewDef> {
    let ids = shown_ids(database, view);
    let moved = moved_ids(&ids, prop_id, anchor)?;
    (moved != ids).then(|| replace_shown(view, moved))
}

fn moved_ids(ids: &[String], id: &str, anchor: &Anchor) -> Option<Vec<String>> {
    if id == anchor.id || !ids.iter().any(|item| item == id) {
        return None;
    }
    let mut remaining: Vec<_> = ids.iter().filter(|item| *item != id).collect();
    let at = anchor.position(remaining.iter())?;
    // Borrow the existing id; a successful move copies each retained string just once.
    let id = ids.iter().find(|item| *item == id)?;
    remaining.insert(at, id);
    Some(remaining.into_iter().cloned().collect())
}

pub fn with_added(view: &ViewDef, prop_id: &str, anchor: Option<&Anchor>) -> ViewDef {
    let mut next = view.clone();
    if let Some(ids) = &mut next.properties {
        ids.retain(|id| id != prop_id);
        let at = anchor
            .and_then(|anchor| anchor.position(ids.iter()))
            .unwrap_or(ids.len());
        ids.insert(at, prop_id.to_owned());
    }
    next
}

pub fn without_prop(view: &ViewDef, prop_id: &str) -> ViewDef {
    let mut next = view.clone();
    remove_visibility(&mut next, prop_id);
    next
}

pub(crate) fn remove_visibility(view: &mut ViewDef, prop_id: &str) {
    if let Some(ids) = &mut view.properties {
        ids.retain(|id| id != prop_id);
    }
    view.hidden.retain(|id| id != prop_id);
}

pub fn frozen_count(frozen: Option<i64>, shown: usize) -> usize {
    usize::try_from(frozen.unwrap_or(0).max(0))
        .unwrap_or(usize::MAX)
        .min(shown.saturating_add(1))
}

pub fn group_key_of(key: Option<&str>) -> &str {
    key.unwrap_or_default()
}

pub fn reorder_groups(keys: &[String], key: &str, anchor: &Anchor) -> Option<Vec<String>> {
    let moved = moved_ids(keys, key, anchor)?;
    (!keys.starts_with(&moved)).then_some(moved)
}

pub fn toggle_group_hidden(view: &ViewDef, key: &str) -> ViewDef {
    let mut next = view.clone();
    toggle(&mut next.group_hidden, key);
    next
}

pub fn with_calc(view: &ViewDef, key: &str, function: Option<&str>) -> ViewDef {
    let mut next = view.clone();
    if let Some(function) = function {
        next.calcs
            .get_or_insert_with(Default::default)
            .insert(key.into(), function.into());
    } else if let Some(calcs) = &mut next.calcs {
        calcs.remove(key);
        if calcs.is_empty() {
            next.calcs = None;
        }
    }
    next
}

#[cfg(test)]
mod tests;
