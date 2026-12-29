use super::{ASSISTANT_WRITER, Action, AssistantError, Edit, EditState, Place, Result, Source};
use crate::{move_page, rename, session::Vault, versions::APP_WRITER};
use basa_core::vault_paths::{self, basename, dirname, strip_extension};
use basa_core::{
    commands,
    model::{PageId, PageKind, PageMeta},
    ops::{Outcome, RejectCode, Revision, revision_of},
    tree,
};

fn stem(path: &str) -> &str {
    basename(strip_extension(path))
}

fn stale() -> AssistantError {
    AssistantError::Stale("The page or its location has changed. Review a new proposal.".into())
}

impl Vault {
    /// Keep the location as well as the revision: moving a file need not change a single byte.
    pub fn propose_tree(
        &mut self,
        page: &PageId,
        before: &str,
        destination: Place,
        rename: Option<String>,
        source: Source,
    ) -> Result<Edit> {
        let meta = self.editable(page)?;
        let title = meta.display_title();
        let mut edit = self.new_edit(page.clone(), title.to_owned(), source)?;
        edit.old_revision = Some(revision_of(before.as_bytes()));
        let path = meta.path.clone();
        let parent = meta.parent_id.clone();
        if let Some(title_input) = rename {
            let to = commands::normalize_title(&title_input);
            if to.is_empty() || to == title {
                return Err(AssistantError::Refused(
                    "Choose a different, nonempty title.".into(),
                ));
            }
            let dir = dirname(&path);
            let name = rename::planned_name(self, meta, stem(&path), &to);
            let target = vault_paths::join_path(&[dir, &name]);
            edit.before = format!("Title: {title}\nPath: {path}");
            edit.after = format!("Title: {to}\nPath: {target}.md");
            edit.destination = Some(dir.to_owned());
            edit.action = Some(Action::Rename {
                from: title.to_owned(),
                to,
                parent,
                path,
                applied_path: None,
            });
        } else {
            let to = match destination {
                Place::Top => None,
                Place::Under(id) => Some(id),
                Place::Section(_) => {
                    return Err(AssistantError::Refused(
                        "Choose an existing parent or the top level.".into(),
                    ));
                }
            };
            if parent == to {
                return Err(AssistantError::Refused("The page is already there.".into()));
            }
            let dir = self.move_destination(meta, to.as_ref())?;
            let target = vault_paths::join_path(&[dir, basename(&path)]);
            edit.before = format!("Path: {path}");
            edit.after = format!("Path: {target}");
            edit.destination = Some(dir.to_owned());
            edit.action = Some(Action::Move {
                from: parent,
                to,
                path,
                applied_path: None,
            });
        }
        self.check_tree(&edit, false)?;
        edit.after
            .push_str("\nSubpages follow the page. Links to it may be updated.");
        self.save_proposal(edit)
    }

    fn move_destination<'a>(&'a self, meta: &PageMeta, parent: Option<&PageId>) -> Result<&'a str> {
        let index = self.index();
        let pages = &index.state.pages;
        if meta.daily_date.is_some()
            || meta.kind == PageKind::Journal
            || meta
                .parent_id
                .as_ref()
                .and_then(|id| pages.get(id))
                .is_some_and(|p| p.database.is_some())
        {
            return Err(AssistantError::Refused(
                "This page must stay in its current location.".into(),
            ));
        }
        let Some(id) = parent else {
            return Ok("");
        };
        let target = pages.get(id).ok_or_else(stale)?;
        // A scan can outlive a parent deleted by another writer. Never recreate it by moving underneath it.
        let disk = crate::paths::resolve(&self.root, &target.path).map_err(|_| stale())?;
        let present = if index.folder_only.contains(id) {
            disk.is_dir()
        } else {
            disk.is_file()
        };
        if !present {
            return Err(stale());
        }
        if id == &meta.id || tree::is_descendant_of(pages, id, &meta.id) {
            return Err(AssistantError::Refused(
                "A page cannot move under itself or its subpages.".into(),
            ));
        }
        if tree::is_effectively_trashed(pages, id)
            || vault_paths::is_in_trash(&target.path)
            || target.database.is_some()
            || index.pages.get(id).is_some_and(|p| p.read_only.is_some())
        {
            return Err(AssistantError::Refused(
                "Choose a writable parent outside the trash and databases.".into(),
            ));
        }
        Ok(index.layout.get(id).map_or_else(
            || strip_extension(&target.path),
            |layout| layout.folder.as_str(),
        ))
    }

    fn check_tree(&self, edit: &Edit, undo: bool) -> Result<Revision> {
        let expected = match (edit.state, undo) {
            (EditState::Proposed | EditState::Applying, false) => &edit.old_revision,
            (EditState::Applied | EditState::Undoing, true) => &edit.new_revision,
            _ => return Err(stale()),
        };
        let meta = self.editable(&edit.page_id)?;
        let (path, applied, parent) = match edit.action.as_ref() {
            Some(Action::Rename {
                path,
                applied_path,
                parent,
                ..
            }) => (path, applied_path, parent),
            Some(Action::Move {
                path,
                applied_path,
                from,
                to,
            }) => (path, applied_path, if undo { to } else { from }),
            _ => return Err(stale()),
        };
        let at = if undo {
            applied.as_ref().ok_or_else(stale)?
        } else {
            path
        };
        if &meta.path != at || &meta.parent_id != parent || !at.ends_with(".md") {
            return Err(stale());
        }
        let (_, revision) = self.assistant_read(&edit.page_id)?;
        if expected.as_ref() != Some(&revision) {
            return Err(stale());
        }
        let dir = match edit.action.as_ref() {
            Some(Action::Rename { from, to, .. }) => {
                if meta.display_title() != if undo { to } else { from } || from == to {
                    return Err(stale());
                }
                let dir = dirname(at);
                let old = stem(at);
                let name = if undo {
                    stem(path).to_owned()
                } else {
                    rename::planned_name(self, meta, old, to)
                };
                if name != old
                    && rename::taken(self, &edit.page_id, dir, &name, [old, basename(at)]).is_some()
                {
                    return Err(AssistantError::Stale("That name is already in use.".into()));
                }
                dir
            }
            Some(Action::Move { from, to, .. }) => {
                let dir = self.move_destination(meta, if undo { from } else { to }.as_ref())?;
                if from == to || (undo && (dir != dirname(path) || basename(at) != basename(path)))
                {
                    return Err(stale());
                }
                // The ordinary move can choose a numbered name. Do not accept a different path from the preview.
                let name = stem(at);
                if move_page::free_name(self, dir, name).map_err(|e| self.assistant_io(dir, e))?
                    != name
                {
                    return Err(AssistantError::Stale(
                        "A page with that name already exists there.".into(),
                    ));
                }
                dir
            }
            _ => return Err(stale()),
        };
        if !undo && edit.destination.as_deref() != Some(dir) {
            return Err(stale());
        }
        Ok(revision)
    }

    pub(super) fn tree_problem(&self, edit: &Edit) -> Result<Option<String>> {
        if edit.state == EditState::Undone {
            return Ok(None);
        }
        match self.check_tree(edit, edit.state == EditState::Applied) {
            Ok(_) => Ok(None),
            Err(AssistantError::Stale(reason) | AssistantError::Refused(reason)) => {
                Ok(Some(reason))
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn apply_tree(&mut self, edit: &mut Edit, undo: bool) -> Result<Vec<PageId>> {
        let revision = self.check_tree(edit, undo)?;
        let id = &edit.page_id;
        let writer = if undo { APP_WRITER } else { ASSISTANT_WRITER };
        let (result, applied_path) = match edit.action.as_mut() {
            Some(Action::Rename {
                from,
                to,
                path,
                applied_path,
                ..
            }) => {
                let result = if undo {
                    rename::rename_page(self, id, from, writer, Some(&revision), Some(stem(path)))
                } else {
                    self.rename_page_expecting(id, to, writer, &revision)
                };
                (result, applied_path)
            }
            Some(Action::Move {
                from,
                to,
                path,
                applied_path,
            }) => {
                let (parent, route) = if undo {
                    (
                        from,
                        (applied_path.as_deref().ok_or_else(stale)?, dirname(path)),
                    )
                } else {
                    (
                        to,
                        (
                            path.as_str(),
                            edit.destination.as_deref().ok_or_else(stale)?,
                        ),
                    )
                };
                let expected = move_page::Expected {
                    revision: Some(&revision),
                    route: Some(route),
                };
                (
                    move_page::move_page(self, id, parent.as_ref(), None, writer, expected),
                    applied_path,
                )
            }
            _ => return Err(stale()),
        };
        if result.outcome == Outcome::Rejected {
            let message = result
                .message
                .unwrap_or_else(|| "The page could not be changed.".into());
            return Err(if result.code == Some(RejectCode::Conflict) {
                AssistantError::Stale(message)
            } else {
                AssistantError::Refused(message)
            });
        }
        // The file move commits before link and title writes. Even a title conflict must report the move.
        rename::merge_warnings(&mut edit.warnings, &result.warnings);
        if !undo {
            *applied_path = Some(result.path);
            edit.new_revision = result.revisions.get(id).cloned();
        }
        let mut changed = match &edit.action {
            Some(Action::Rename {
                path,
                applied_path: Some(after),
                ..
            }) if path == after => vec![id.clone()],
            _ => move_page::subtree(self, id),
        };
        changed.extend(result.revisions.keys().filter(|page| *page != id).cloned());
        changed.sort_unstable();
        changed.dedup();
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Origin;
    use crate::move_page::support::{fixture, id_at, text};

    fn propose(vault: &mut Vault, place: Place, title: Option<&str>) -> Result<Edit> {
        propose_at(vault, "Note.md", place, title)
    }

    fn propose_at(
        vault: &mut Vault,
        path: &str,
        place: Place,
        title: Option<&str>,
    ) -> Result<Edit> {
        let id = id_at(vault, path);
        let before = text(vault, path);
        vault.propose_tree(
            &id,
            &before,
            place,
            title.map(str::to_owned),
            Source {
                turn: None,
                origin: Origin::Conversation,
                model: "test".into(),
                summary: "Organize".into(),
            },
        )
    }

    #[test]
    fn refuses_no_ops_cycles_and_implicit_sections() {
        let (_dir, mut vault) = fixture(
            "tree-refuse",
            &[("Note.md", "one"), ("Note/Child.md", "two")],
        );
        let child = id_at(&vault, "Note/Child.md");
        for place in [
            Place::Top,
            Place::Under(child),
            Place::Section("New".into()),
        ] {
            assert!(propose(&mut vault, place, None).is_err());
        }
        assert!(propose(&mut vault, Place::Top, Some(" Note ")).is_err());
        assert!(vault.assistant_edits(None).unwrap().is_empty());
    }

    #[test]
    fn rename_reports_links_and_children_and_does_not_replace_a_reused_name() {
        let (_dir, mut vault) = fixture(
            "tree-rename",
            &[
                ("Note.md", "one"),
                ("Note/Child.md", "two"),
                ("Link.md", "[[Note]]\n"),
                ("Other.md", "three"),
            ],
        );
        let link = id_at(&vault, "Link.md");
        let child = id_at(&vault, "Note/Child.md");
        let other = id_at(&vault, "Other.md");
        let edit = propose(&mut vault, Place::Top, Some("New")).unwrap();
        let (_, changed) = vault.apply_edit(&edit.id, true).unwrap();
        assert!(changed.contains(&child) && changed.contains(&link));
        assert_eq!(id_at(&vault, "New/Child.md"), child);
        assert_eq!(
            vault.rename_page(&other, "Note", APP_WRITER).outcome,
            Outcome::Applied
        );
        assert!(vault.undo_edit(&edit.id).is_err());
        assert_eq!(id_at(&vault, "Note.md"), other);
        assert_eq!(id_at(&vault, "New.md"), edit.page_id);
    }

    #[test]
    fn moving_the_destination_invalidates_review_and_applying() {
        let (_dir, mut vault) = fixture("tree-dest", &[("Note.md", "one"), ("Folder.md", "two")]);
        let folder = id_at(&vault, "Folder.md");
        let edit = propose(&mut vault, Place::Under(folder.clone()), None).unwrap();
        assert_eq!(
            vault.rename_page(&folder, "Elsewhere", APP_WRITER).outcome,
            Outcome::Applied
        );
        assert!(vault.tree_problem(&edit).unwrap().is_some());
        assert!(vault.apply_edit(&edit.id, true).is_err());
        assert_eq!(id_at(&vault, "Note.md"), edit.page_id);
    }

    #[test]
    fn a_move_never_substitutes_a_numbered_file_for_the_reviewed_path() {
        let (dir, mut vault) = fixture(
            "tree-collision",
            &[("Note.md", "one"), ("Folder.md", "two")],
        );
        let folder = id_at(&vault, "Folder.md");
        let edit = propose(&mut vault, Place::Under(folder.clone()), None).unwrap();
        dir.write("vault/Folder/Note.md", b"unrelated");
        // Directly exercise the under-lock check, as if the new file arrived after preflight.
        let outcome = move_page::move_page(
            &mut vault,
            &edit.page_id,
            Some(&folder),
            None,
            ASSISTANT_WRITER,
            move_page::Expected {
                revision: edit.old_revision.as_ref(),
                route: Some(("Note.md", "Folder")),
            },
        );
        assert_eq!(outcome.code, Some(RejectCode::Conflict));
        assert!(vault.apply_edit(&edit.id, true).is_err());
        assert_eq!(text(&vault, "Folder/Note.md"), "unrelated");
        assert_eq!(text(&vault, "Note.md"), "one");
        assert!(!vault.root().join("Folder/Note 2.md").exists());
    }

    #[test]
    fn unchanged_bytes_do_not_authorize_undo_after_another_move() {
        let (_dir, mut vault) = fixture(
            "tree-undo",
            &[
                ("Note.md", "one"),
                ("Folder.md", "two"),
                ("Other.md", "three"),
            ],
        );
        let folder = id_at(&vault, "Folder.md");
        let other = id_at(&vault, "Other.md");
        let edit = propose(&mut vault, Place::Under(folder), None).unwrap();
        let (applied, _) = vault.apply_edit(&edit.id, true).unwrap();
        assert_eq!(
            vault
                .move_page(&edit.page_id, Some(&other), None, APP_WRITER)
                .outcome,
            Outcome::Applied
        );
        assert_eq!(
            Some(vault.assistant_read(&edit.page_id).unwrap().1),
            applied.new_revision
        );
        assert!(vault.undo_edit(&edit.id).is_err());
        assert_eq!(id_at(&vault, "Other/Note.md"), edit.page_id);
    }

    #[test]
    fn undo_restores_the_original_file_name_and_explicit_title() {
        let (_dir, mut vault) = fixture(
            "tree-title",
            &[("Note.md", "---\ntitle: Custom\n---\nbody\n")],
        );
        let edit = propose(&mut vault, Place::Top, Some("New")).unwrap();
        vault.apply_edit(&edit.id, true).unwrap();
        vault.undo_edit(&edit.id).unwrap();
        assert_eq!(id_at(&vault, "Note.md"), edit.page_id);
        assert_eq!(
            vault.editable(&edit.page_id).unwrap().display_title(),
            "Custom"
        );
    }

    #[test]
    fn undo_restores_a_file_name_longer_than_a_rename_makes() {
        let long = format!("{}.md", "n".repeat(150));
        let (_dir, mut vault) = fixture("tree-long", &[(&long, "body\n")]);
        let id = id_at(&vault, &long);
        let edit = propose_at(&mut vault, &long, Place::Top, Some("Short")).unwrap();
        vault.apply_edit(&edit.id, true).unwrap();
        vault.undo_edit(&edit.id).unwrap();
        assert_eq!(id_at(&vault, &long), id);
    }

    #[test]
    fn a_page_that_took_the_file_of_another_is_not_read_for_it() {
        let (dir, vault) = fixture(
            "tree-swapped",
            &[
                ("Kept.md", "---\nid: kept\n---\nmine\n"),
                ("Plain.md", "mine\n"),
            ],
        );
        let plain = id_at(&vault, "Plain.md");
        assert!(vault.assistant_read("kept").is_ok() && vault.assistant_read(&plain).is_ok());
        dir.write("vault/Kept.md", b"---\nid: other\n---\nprivate\n");
        dir.write("vault/Plain.md", b"private\n");
        assert!(vault.assistant_read("kept").is_err());
        assert!(vault.assistant_read(&plain).is_err());
    }

    #[test]
    fn guarded_rename_checks_disk_even_without_a_rescan() {
        let (dir, mut vault) = fixture("tree-stale", &[("Note.md", "one")]);
        let id = id_at(&vault, "Note.md");
        let (_, revision) = vault.assistant_read(&id).unwrap();
        dir.write("vault/Note.md", b"new content");
        let result = vault.rename_page_expecting(&id, "New", ASSISTANT_WRITER, &revision);
        assert_eq!(result.code, Some(RejectCode::Conflict));
        assert_eq!(text(&vault, "Note.md"), "new content");
    }
}
