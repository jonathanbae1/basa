use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{rows_of, schema::property};
use crate::model::{DatabaseDef, PropType, WorkspaceState};
use crate::relation::{Resolved, Resolver, links_of};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SubItemNode {
    pub id: String,
    /// The visible parent, if the row was not promoted to the root level.
    pub parent: Option<String>,
    pub depth: usize,
    /// Direct visible children, not the number of descendants.
    pub children: usize,
    pub cyclic: bool,
}

pub fn sub_item_parents(
    workspace: &WorkspaceState,
    container: &str,
    schema: &DatabaseDef,
) -> BTreeMap<String, String> {
    let Some(prop) = schema
        .sub_items
        .as_deref()
        .and_then(|id| property(schema, id))
        .filter(|p| p.kind == PropType::Relation && !p.is_reverse_relation())
    else {
        return BTreeMap::new();
    };
    let rows = rows_of(workspace, container);
    let members: HashSet<_> = rows.iter().map(|p| p.id.as_str()).collect();
    let resolver = Resolver::new(workspace);
    rows.iter()
        .filter_map(|row| {
            let value = row.properties.get(&prop.id)?;
            for link in links_of(value) {
                if let Resolved::Page(parent) = resolver.resolve(prop, link)
                    && members.contains(parent.as_str())
                {
                    return Some((row.id.clone(), parent));
                }
            }
            None
        })
        .collect()
}

fn cycle_members(parents: &BTreeMap<String, String>) -> HashSet<&str> {
    let mut done = HashSet::new();
    let mut cyclic = HashSet::new();
    let mut visited = HashMap::new();
    let mut path = Vec::new();
    for row in parents.keys() {
        let mut id = row.as_str();
        while !done.contains(id) {
            if let Some(i) = visited.insert(id, path.len()) {
                cyclic.extend(&path[i..]);
                break;
            }
            path.push(id);
            let Some(parent) = parents.get(id) else { break };
            id = parent;
        }
        done.extend(path.drain(..));
        visited.clear();
    }
    cyclic
}

pub fn sub_item_tree(
    workspace: &WorkspaceState,
    container: &str,
    schema: &DatabaseDef,
    visible: Option<&[String]>,
) -> Vec<SubItemNode> {
    let mut members = HashSet::new();
    let ids: Vec<_> = match visible {
        Some(ids) => ids
            .iter()
            .map(String::as_str)
            .filter(|&id| members.insert(id))
            .collect(),
        None => rows_of(workspace, container)
            .into_iter()
            .map(|p| p.id.as_str())
            .filter(|&id| members.insert(id))
            .collect(),
    };
    if ids.is_empty() {
        return Vec::new();
    }
    let parents = sub_item_parents(workspace, container, schema);
    let cycles = cycle_members(&parents);
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut roots = Vec::new();
    for id in ids {
        let parent = parents.get(id).map(String::as_str);
        match parent {
            Some(parent) if !cycles.contains(id) && members.contains(parent) => {
                children.entry(parent).or_default().push(id);
            }
            _ => roots.push(id),
        }
    }
    let mut stack: Vec<_> = roots.into_iter().rev().map(|id| (id, None, 0)).collect();
    let mut nodes = Vec::with_capacity(members.len());
    while let Some((id, parent, depth)) = stack.pop() {
        let kids = children.get(id).map_or(&[][..], Vec::as_slice);
        nodes.push(SubItemNode {
            id: id.into(),
            parent: parent.map(str::to_owned),
            depth,
            children: kids.len(),
            cyclic: cycles.contains(id),
        });
        stack.extend(kids.iter().rev().map(|&child| (child, Some(id), depth + 1)));
    }
    nodes
}

pub fn would_cycle(
    workspace: &WorkspaceState,
    container: &str,
    schema: &DatabaseDef,
    child: &str,
    proposed_parent: &str,
) -> bool {
    child == proposed_parent
        || would_cycle_in(
            &sub_item_parents(workspace, container, schema),
            child,
            proposed_parent,
        )
}

pub fn would_cycle_in(parents: &BTreeMap<String, String>, row_id: &str, new_parent: &str) -> bool {
    let mut current = new_parent;
    let mut seen = HashSet::new();
    loop {
        if current == row_id {
            return true;
        }
        if !seen.insert(current) {
            return false;
        }
        let Some(parent) = parents.get(current) else {
            return false;
        };
        current = parent;
    }
}
