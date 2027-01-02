//! Move/copy preflight and metadata forecasts (FORMAT KEY-11).
//! The vault, not these forecasts, chooses final disk paths and settles each subtree.

use crate::commands::{
    Command, PageFiles, Planned, apply_keys, check_new_id, folder_of, free_path, invalid,
    reorder_error, require_page,
};
use crate::database::row_ids;
use crate::model::{PageId, PageKind, PageMeta, WorkspaceState};
use crate::ops::Rejection;
use crate::reorder::{KeyWrite, ReorderError, SiblingKey, plan_reorder};
use crate::tree::{
    Pages, children_of, descendants_of, effective_parent, is_descendant_of, is_effectively_trashed,
};
use crate::vault_paths::{basename, dirname, is_in_trash, join_path};

pub(crate) fn in_trash(pages: &Pages, page: &PageMeta) -> bool {
    is_in_trash(&page.path) || is_effectively_trashed(pages, &page.id)
}

fn check_source<'a>(pages: &'a Pages, id: &str, moving: bool) -> Result<&'a PageMeta, Rejection> {
    let page = require_page(pages, id)?;
    let reason = if in_trash(pages, page) {
        (
            "in_trash",
            if moving {
                "a page in the trash is not moved"
            } else {
                "a page in the trash is not copied"
            },
        )
    } else if page.kind == PageKind::Canvas {
        (
            "canvas",
            if moving {
                "a canvas is not moved"
            } else {
                "a canvas is not copied"
            },
        )
    } else if page.kind == PageKind::Journal {
        (
            "journal",
            if moving {
                "the journal stays at the top level"
            } else {
                "the journal is not copied"
            },
        )
    } else if page.daily_date.is_some() {
        (
            "daily_note",
            if moving {
                "a daily note stays in its journal"
            } else {
                "a daily note is not copied"
            },
        )
    } else {
        return Ok(page);
    };
    Err(invalid(reason.0, reason.1))
}

fn destination_siblings<'a>(pages: &'a Pages, parent: Option<&PageId>) -> Vec<&'a PageMeta> {
    children_of(pages, parent.map(String::as_str), false)
        .into_iter()
        .filter(|page| !in_trash(pages, page))
        .collect()
}

struct MoveTarget<'a> {
    source: &'a PageMeta,
    parent: Option<&'a PageMeta>,
    siblings: Vec<&'a PageMeta>,
    same_parent: bool,
}

fn check_move<'a>(
    pages: &'a Pages,
    id: &PageId,
    parent_id: Option<&PageId>,
    index: Option<usize>,
) -> Result<MoveTarget<'a>, Rejection> {
    let source = check_source(pages, id, true)?;
    let parent = parent_id.map(|id| require_page(pages, id)).transpose()?;
    if let Some(parent) = parent {
        if in_trash(pages, parent) {
            return Err(invalid("in_trash", "a page is not moved into the trash"));
        }
        if &parent.id == id || is_descendant_of(pages, &parent.id, id) {
            return Err(invalid(
                "move_into_self",
                "a page cannot move into itself or its own subpages",
            ));
        }
    }
    let previous = effective_parent(pages, source);
    let same_parent = previous == parent_id;
    if !same_parent {
        if previous
            .and_then(|old| pages.get(old))
            .is_some_and(|old| old.kind == PageKind::Database)
        {
            return Err(invalid(
                "row_out_of_database",
                "a database row stays in its database; its values are read against that schema",
            ));
        }
        if parent.is_some_and(|parent| parent.kind == PageKind::Database) {
            return Err(invalid(
                "into_database",
                "a page does not move into a database; it would become a row read against that schema",
            ));
        }
    }
    let siblings = if same_parent && index.is_none() {
        Vec::new()
    } else {
        destination_siblings(pages, parent_id)
    };
    if let Some(index) = index
        && index >= siblings.len() + usize::from(!same_parent)
    {
        return Err(reorder_error(ReorderError::IndexOutOfRange {
            index,
            len: siblings.len(),
        }));
    }
    Ok(MoveTarget {
        source,
        parent,
        siblings,
        same_parent,
    })
}

pub(crate) fn plan(
    state: &WorkspaceState,
    _: &PageFiles,
    command: &Command,
) -> Option<Result<Vec<Planned>, Rejection>> {
    let pages = &state.pages;
    Some(match command {
        Command::PageMove {
            id,
            parent_id,
            index,
        } => check_move(pages, id, parent_id.as_ref(), *index).map(|target| {
            if target.same_parent && index.is_none() {
                Vec::new()
            } else {
                vec![Planned::Move {
                    id: id.clone(),
                    parent_id: parent_id.clone(),
                    index: *index,
                }]
            }
        }),
        Command::PageDuplicate { id, new_id, .. } => check_source(pages, id, false)
            .and_then(|_| check_new_id(pages, new_id))
            .map(|()| {
                vec![Planned::Duplicate {
                    id: id.clone(),
                    new_id: new_id.clone(),
                }]
            }),
        _ => return None,
    })
}

fn keys(
    siblings: &[&PageMeta],
    moved: &PageId,
    joining: bool,
    index: Option<usize>,
) -> Result<Vec<KeyWrite>, Rejection> {
    if index.is_none() && siblings.iter().all(|page| page.order_key.is_none()) {
        return Ok(Vec::new());
    }
    let new_index = index.unwrap_or(siblings.len());
    let mut set = Vec::with_capacity(siblings.len() + usize::from(joining));
    set.extend(siblings.iter().map(|page| SiblingKey {
        id: page.id.clone(),
        key: page.order_key.clone(),
        stored: true,
        writable: true,
        folder_only: false,
    }));
    if joining {
        set.push(SiblingKey {
            id: moved.clone(),
            key: None,
            stored: false,
            writable: true,
            folder_only: false,
        });
    }
    plan_reorder(&set, moved, new_index).map_err(reorder_error)
}

/// Rewrite only the subtree's own path prefix. `/` ensures `Old` cannot match `Older`.
pub(crate) fn relocate(pages: &mut Pages, id: &PageId, new_path: String) -> Vec<PageId> {
    let page = &pages[id];
    let old_prefix = format!("{}/", folder_of(page));
    let new_prefix = format!(
        "{}/",
        if crate::vault_paths::is_page_file(&new_path) {
            crate::vault_paths::strip_extension(&new_path)
        } else {
            &new_path
        }
    );
    let descendants: Vec<_> = descendants_of(pages, id)
        .into_iter()
        .filter_map(|page| {
            Some((
                page.id.clone(),
                format!("{new_prefix}{}", page.path.strip_prefix(&old_prefix)?),
            ))
        })
        .collect();
    pages.get_mut(id).unwrap().path = new_path;
    let mut changed = Vec::with_capacity(descendants.len() + 1);
    changed.push(id.clone());
    for (child, path) in descendants {
        pages.get_mut(&child).unwrap().path = path;
        changed.push(child);
    }
    changed
}

pub(crate) fn reduce(
    pages: &mut Pages,
    command: &Command,
) -> Option<Result<Vec<PageId>, Rejection>> {
    Some(match command {
        Command::PageMove {
            id,
            parent_id,
            index,
        } => (|| {
            let target = check_move(pages, id, parent_id.as_ref(), *index)?;
            if target.same_parent {
                return match index {
                    Some(at) => Ok(apply_keys(
                        pages,
                        keys(&target.siblings, id, false, Some(*at))?,
                    )),
                    None => Ok(Vec::new()),
                };
            }
            let path = join_path(&[
                target.parent.map_or("", folder_of),
                basename(&target.source.path),
            ]);
            let order = keys(&target.siblings, id, true, *index)?;
            let mut changed = relocate(pages, id, path);
            let page = pages.get_mut(id).unwrap();
            page.parent_id.clone_from(parent_id);
            page.order_key = None;
            changed.extend(
                apply_keys(pages, order)
                    .into_iter()
                    .filter(|touched| touched != id),
            );
            Ok(changed)
        })(),
        Command::PageDuplicate { id, new_id, now } => (|| {
            let source = check_source(pages, id, false)?;
            check_new_id(pages, new_id)?;
            let mut copy = source.clone();
            copy.id.clone_from(new_id);
            copy.title = format!("{} (copy)", source.display_title());
            copy.path = free_path(pages, dirname(&source.path), &copy.title);
            copy.created_at = *now;
            copy.updated_at = *now;
            if let Some(database) = copy
                .parent_id
                .as_ref()
                .and_then(|parent| pages.get(parent)?.database.as_ref())
            {
                row_ids::assign(
                    database,
                    pages
                        .values()
                        .filter(|page| page.parent_id == copy.parent_id),
                    &mut copy.properties,
                );
            }
            copy.id_stored = true;
            copy.favorite = false;
            copy.favorite_key = None;
            copy.order_key = None;
            copy.last_opened_at = None;
            copy.archived_at = None;
            let siblings = destination_siblings(pages, effective_parent(pages, source));
            let order = if siblings.iter().any(|page| page.order_key.is_some()) {
                let at = siblings
                    .iter()
                    .position(|page| page.id == *id)
                    .map_or(siblings.len(), |i| i + 1);
                keys(&siblings, new_id, true, Some(at))?
            } else {
                Vec::new()
            };
            pages.insert(new_id.clone(), copy);
            let mut changed = apply_keys(pages, order);
            if !changed.contains(new_id) {
                changed.push(new_id.clone());
            }
            Ok(changed)
        })(),
        _ => return None,
    })
}
