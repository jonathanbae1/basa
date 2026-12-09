//! The command side of trash. Physical paths, journal and history
//! belong to the vault. In the overlay only the entry root gains a trash timestamp.

use crate::commands::folder_of;
use crate::commands::{Command, PageFiles, Planned, invalid, require_page, write};
use crate::model::{PageId, PageMeta, WorkspaceState};
use crate::ops::{Change, Rejection};
use crate::tree::{Pages, descendants_of};
use crate::tree_commands::{in_trash, relocate};
use crate::vault_paths::{TRASH_DIR, basename, join_path};

fn live_entry<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    let page = require_page(pages, id)?;
    if in_trash(pages, page) {
        return Err(invalid("in_trash", "the page is already in the trash"));
    }
    Ok(page)
}

fn trash_entry<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    let page = require_page(pages, id)?;
    if !in_trash(pages, page) {
        return Err(invalid("not_in_trash", "the page is not in the trash"));
    }
    if page.trashed_at.is_none() {
        return Err(invalid(
            "trashed_with_parent",
            "the page was trashed with its parent page",
        ));
    }
    Ok(page)
}

pub(crate) fn plan(
    state: &WorkspaceState,
    files: &PageFiles,
    command: &Command,
) -> Option<Result<Vec<Planned>, Rejection>> {
    let pages = &state.pages;
    Some(match command {
        Command::PageTrash { id, .. } => live_entry(pages, id).map(|_| {
            vec![match files.get(id) {
                Some(file) => write(file, Change::Trash),
                None => Planned::TrashFolder { id: id.clone() },
            }]
        }),
        Command::PageRestore { id } => {
            trash_entry(pages, id).map(|_| vec![Planned::Restore { id: id.clone() }])
        }
        Command::PageDeleteForever { id } => {
            trash_entry(pages, id).map(|_| vec![Planned::DeleteForever { id: id.clone() }])
        }
        Command::TrashEmpty => Ok(vec![Planned::EmptyTrash]),
        _ => return None,
    })
}

pub(crate) fn reduce(
    pages: &mut Pages,
    command: &Command,
) -> Option<Result<Vec<PageId>, Rejection>> {
    Some(match command {
        Command::PageTrash { id, now } => (|| {
            let page = live_entry(pages, id)?;
            let path = join_path(&[TRASH_DIR, basename(&page.path)]);
            let changed = relocate(pages, id, path);
            pages.get_mut(id).unwrap().trashed_at = Some(*now);
            Ok(changed)
        })(),
        Command::PageRestore { id } => (|| {
            let entry = trash_entry(pages, id)?;
            let parent = entry
                .parent_id
                .as_ref()
                .and_then(|id| pages.get(id))
                .filter(|page| !in_trash(pages, page));
            let path = join_path(&[parent.map_or("", folder_of), basename(&entry.path)]);
            let parent_id = parent.map(|parent| parent.id.clone());
            let changed = relocate(pages, id, path);
            let entry = pages.get_mut(id).unwrap();
            entry.parent_id = parent_id;
            entry.trashed_at = None;
            Ok(changed)
        })(),
        Command::PageDeleteForever { id } => (|| {
            let entry = trash_entry(pages, id)?;
            let folder = format!("{}/", folder_of(entry));
            let mut removed: Vec<_> = descendants_of(pages, id)
                .into_iter()
                .filter(|page| page.path.starts_with(&folder))
                .map(|page| page.id.clone())
                .collect();
            removed.push(id.clone());
            for id in &removed {
                pages.remove(id);
            }
            Ok(removed)
        })(),
        Command::TrashEmpty => {
            let removed: Vec<_> = pages
                .values()
                .filter(|page| in_trash(pages, page))
                .map(|page| page.id.clone())
                .collect();
            for id in &removed {
                pages.remove(id);
            }
            Ok(removed)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::reduce;

    #[test]
    fn only_the_trashed_subtree_root_can_be_restored_or_deleted() {
        let pages = [
            PageMeta::new("outer".into(), None, "Outer.md".into()),
            PageMeta::new("root".into(), Some("outer".into()), "Outer/Root.md".into()),
            PageMeta::new(
                "child".into(),
                Some("root".into()),
                "Outer/Root/Child.md".into(),
            ),
        ]
        .into_iter()
        .map(|page| (page.id.clone(), page))
        .collect();
        let trash = Command::PageTrash {
            id: "root".into(),
            now: 1.0,
        };
        for action in [
            Command::PageRestore { id: "child".into() },
            Command::PageDeleteForever { id: "child".into() },
        ] {
            let failure = reduce(&pages, &[trash.clone(), action]).unwrap_err();
            assert_eq!(failure.reason(), Some("trashed_with_parent"));
        }
        for action in [
            Command::PageDeleteForever { id: "root".into() },
            Command::TrashEmpty,
        ] {
            let removed = reduce(&pages, &[trash.clone(), action]).unwrap();
            assert_eq!(
                removed,
                [("child".into(), None), ("root".into(), None)]
                    .into_iter()
                    .collect()
            );
        }
        let restored =
            reduce(&pages, &[trash, Command::PageRestore { id: "root".into() }]).unwrap();
        assert_eq!(restored["root"].as_ref().unwrap().path, "Outer/Root.md");
        assert_eq!(
            restored["child"].as_ref().unwrap().path,
            "Outer/Root/Child.md"
        );
    }

    #[test]
    fn a_separately_trashed_child_does_not_belong_to_its_former_parents_trash_entry() {
        let pages = [
            PageMeta::new("parent".into(), None, "Parent.md".into()),
            PageMeta::new(
                "child".into(),
                Some("parent".into()),
                "Parent/Child.md".into(),
            ),
        ]
        .into_iter()
        .map(|page| (page.id.clone(), page))
        .collect();
        let overlay = reduce(
            &pages,
            &[
                Command::PageTrash {
                    id: "child".into(),
                    now: 1.0,
                },
                Command::PageTrash {
                    id: "parent".into(),
                    now: 2.0,
                },
                Command::PageDeleteForever {
                    id: "parent".into(),
                },
                Command::PageRestore { id: "child".into() },
            ],
        )
        .unwrap();
        assert_eq!(overlay["parent"], None);
        let child = overlay["child"].as_ref().unwrap();
        assert_eq!(child.path, "Child.md");
        assert_eq!(child.parent_id, None);
        assert_eq!(child.trashed_at, None);
    }
}
