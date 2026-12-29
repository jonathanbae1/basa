//! Moving a page to the Trash as a reviewed, reversible action.
//!
//! The proposal inventories every file and folder that the move takes along, by path and revision. Accepting it reads
//! the inventory again under the vault lock and moves only when it is unchanged. Undo puts back exactly those renames,
//! and refuses when the Trash, the old location or the parent is not as the move left it. It never picks another name
//! or falls back to the top level, and it needs no journal record, which expires.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use basa_core::model::{PageId, PageMeta};
use basa_core::ops::{Revision, ensure_id, revision_of};
use basa_core::vault_paths::{
    ATTACHMENTS_DIR, TRASH_DIR, basename, dirname, is_conflict_copy, is_in_trash, strip_extension,
};
use serde::{Deserialize, Serialize};

use super::actions::Probe;
use super::{ASSISTANT_WRITER, Action, AssistantError, Edit, EditState, Place, Result, Source};
use crate::journal::{Commit, Kind, unix_ms};
use crate::session::{Vault, save_path_index};
use crate::trash::{acquire, move_planned, moved_path, plan_trash_moves};
use crate::versions::{APP_WRITER, HUB_WRITER, SYNC_WRITER};
use crate::write::copy_belongs_to;

/// The deepest folder an inventory follows; deeper is refused.
const MAX_DEPTH: usize = 64;
const CHANGED: &str = "Something under this page changed. Review a new proposal.";

/// What a move to the Trash would take along, for the caller to check against what was shared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashTargets {
    pub root: PageId,
    /// Every page that moves, the root first.
    pub pages: Vec<PageId>,
    /// More than the root page's own file moves: subpages, attachments, folders or conflict copies.
    pub subtree: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashFile {
    pub path: String,
    pub revision: Revision,
    /// The bytes of a page whose id is only in the path index, so that a hub writing the id can be told from an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}

type TrashContents = (BTreeMap<String, Vec<u8>>, Vec<String>);

/// The reviewed effect of a move to the Trash, and after the move what undoes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashManifest {
    pub parent: Option<PageId>,
    pub order_key: Option<String>,
    /// Every page that moves, the root first; conflict copies are not listed.
    pub pages: Vec<PageId>,
    /// Every file that moves, by the path before the move, sorted.
    pub files: Vec<TrashFile>,
    /// Every folder that moves, by the path before the move, sorted.
    pub dirs: Vec<String>,
    /// The ids of moving pages that are not written in their files, by path before the move.
    pub index_ids: BTreeMap<String, PageId>,
    /// The parent page's file and bytes when its id is only in the path index.
    #[serde(default)]
    pub parent_original: Option<(String, String)>,
    /// When the system last changed the entry the move put in the Trash, where it records that: another move to the
    /// same name changes it, long after the journal has forgotten.
    #[serde(default)]
    pub stamp: Option<(i64, i64)>,
    /// The renames into the Trash, chosen when the move starts; the page file last.
    #[serde(default)]
    pub moves: Vec<(String, String)>,
    /// When the move started.
    #[serde(default)]
    pub moved_ms: u64,
}

impl TrashManifest {
    /// Whether `now` moves the same things as the reviewed `self`.
    fn same_effect(&self, now: &Self) -> bool {
        self.parent == now.parent
            && self.order_key == now.order_key
            && self.pages == now.pages
            && self.files.len() == now.files.len()
            && self
                .files
                .iter()
                .zip(&now.files)
                .all(|(a, b)| a.path == b.path && a.revision == b.revision)
            && self.dirs == now.dirs
            && self.index_ids == now.index_ids
    }

    fn files_at(&self, at: impl Fn(&str) -> Option<String>) -> Vec<String> {
        self.files
            .iter()
            .filter_map(|file| at(&file.path))
            .collect()
    }

    /// The root page file, or the folder of a folder-only page: the last rename.
    fn root_move(&self) -> Option<&(String, String)> {
        self.moves.last()
    }
}

struct Inventory {
    manifest: TrashManifest,
    file: Option<String>,
    folder: String,
    copies: Vec<String>,
    subtree: bool,
}

fn refused(message: &str) -> AssistantError {
    AssistantError::Refused(message.to_owned())
}

fn unreadable() -> AssistantError {
    refused("Something under this page cannot be read safely. Move it to the Trash yourself.")
}

fn entry_type(root: &Path, rel: &str) -> Option<fs::FileType> {
    fs::symlink_metadata(root.join(rel))
        .ok()
        .map(|meta| meta.file_type())
}

#[cfg(unix)]
fn change_time(root: &Path, rel: &str) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(root.join(rel))
        .ok()
        .map(|meta| (meta.ctime(), meta.ctime_nsec()))
}

#[cfg(not(unix))]
fn change_time(_root: &Path, _rel: &str) -> Option<(i64, i64)> {
    None
}

/// Every file and folder below `rel`. Symlinks, special files and unreadable or non-UTF-8 entries are refused.
/// The Finder's `.DS_Store` moves along but is not part of the inventory.
fn walk(
    root: &Path,
    rel: &str,
    depth: usize,
    files: &mut Vec<String>,
    dirs: &mut Vec<String>,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(unreadable());
    }
    for entry in fs::read_dir(root.join(rel)).map_err(|_| unreadable())? {
        let entry = entry.map_err(|_| unreadable())?;
        let name = entry.file_name().into_string().map_err(|_| unreadable())?;
        if name == ".DS_Store" {
            continue;
        }
        let kind = entry.file_type().map_err(|_| unreadable())?;
        let child = format!("{rel}/{name}");
        if kind.is_dir() {
            dirs.push(child.clone());
            walk(root, &child, depth + 1, files, dirs)?;
        } else if kind.is_file() {
            files.push(child);
        } else {
            return Err(unreadable());
        }
    }
    Ok(())
}

impl Vault {
    fn page_folder(&self, meta: &PageMeta) -> String {
        if self.index().folder_only.contains(&meta.id) {
            meta.path.clone()
        } else {
            strip_extension(&meta.path).to_owned()
        }
    }

    fn trash_inventory(&self, id: &str) -> Result<Inventory> {
        let pages = &self.index().state.pages;
        let meta = pages
            .get(id)
            .filter(|meta| meta.trashed_at.is_none() && !is_in_trash(&meta.path))
            .ok_or_else(|| AssistantError::Stale("This page no longer exists.".into()))?;
        let folder_only = self.index().folder_only.contains(id);
        let folder = self.page_folder(meta);
        if folder.is_empty() || folder.eq_ignore_ascii_case(ATTACHMENTS_DIR) {
            return Err(refused("This folder holds files that pages link to."));
        }
        let root = &self.root;
        let file = (!folder_only).then(|| meta.path.clone());
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        let mut copies = Vec::new();
        if let Some(file) = &file {
            if !file.ends_with(".md") || !entry_type(root, file).is_some_and(|t| t.is_file()) {
                return Err(AssistantError::Stale(
                    "This page's file changed. Try again.".into(),
                ));
            }
            files.push(file.clone());
            let dir = dirname(file);
            for entry in fs::read_dir(root.join(dir)).map_err(|_| unreadable())? {
                let entry = entry.map_err(|_| unreadable())?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if !copy_belongs_to(file, &name) {
                    continue;
                }
                if !entry.file_type().is_ok_and(|t| t.is_file()) {
                    return Err(unreadable());
                }
                copies.push(if dir.is_empty() {
                    name
                } else {
                    format!("{dir}/{name}")
                });
            }
            copies.sort();
            files.extend(copies.iter().cloned());
        }
        match entry_type(root, &folder) {
            Some(kind) if kind.is_dir() => {
                dirs.push(folder.clone());
                walk(root, &folder, 0, &mut files, &mut dirs)?;
            }
            Some(kind) if kind.is_symlink() => return Err(unreadable()),
            _ if folder_only => {
                return Err(AssistantError::Stale(
                    "This folder no longer exists.".into(),
                ));
            }
            _ => {}
        }
        files.sort();
        dirs.sort();

        let moving = |path: &str| {
            file.as_deref() == Some(path)
                || copies.iter().any(|copy| copy == path)
                || path == folder
                || path
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        let mut below: Vec<&PageMeta> = pages.values().filter(|page| moving(&page.path)).collect();
        below.sort_by(|a, b| (a.id != id, &a.path).cmp(&(b.id != id, &b.path)));
        let index_ids: BTreeMap<String, PageId> = below
            .iter()
            .filter(|page| !page.id_stored)
            .map(|page| (page.path.clone(), page.id.clone()))
            .collect();
        let targets = below
            .iter()
            .filter(|page| !is_conflict_copy(&page.path))
            .map(|page| page.id.clone())
            .collect();
        let files = files
            .into_iter()
            .map(|path| {
                let bytes = fs::read(root.join(&path)).map_err(|_| unreadable())?;
                Ok(TrashFile {
                    revision: revision_of(&bytes),
                    original: index_ids
                        .contains_key(&path)
                        .then(|| String::from_utf8(bytes).ok())
                        .flatten(),
                    path,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let subtree = folder_only || files.len() > 1 || dirs.len() > 1;
        let parent_original = meta
            .parent_id
            .as_ref()
            .and_then(|id| pages.get(id))
            .filter(|parent| !parent.id_stored && !self.index().folder_only.contains(&parent.id))
            .and_then(|parent| {
                let text = fs::read_to_string(root.join(&parent.path)).ok()?;
                Some((parent.path.clone(), text))
            });
        Ok(Inventory {
            manifest: TrashManifest {
                parent: meta.parent_id.clone(),
                order_key: meta.order_key.clone(),
                pages: targets,
                files,
                dirs,
                index_ids,
                parent_original,
                stamp: None,
                moves: Vec::new(),
                moved_ms: 0,
            },
            file,
            folder,
            copies,
            subtree,
        })
    }

    /// Proposes moving `page` to the Trash. `before` is the file text the model read, or empty for a folder-only page.
    /// `granted` says whether everything that would move was shared; if not, nothing about it is revealed or saved.
    pub fn propose_trash(
        &self,
        page: &PageId,
        before: &str,
        granted: &dyn Fn(&TrashTargets) -> bool,
        source: Source,
    ) -> Result<Edit> {
        let folder_only = self.index().folder_only.contains(page);
        let revision = if folder_only {
            None
        } else {
            let (_, revision) = self.assistant_read(page)?;
            if revision != revision_of(before.as_bytes()) {
                return Err(AssistantError::Stale(
                    "This page changed since it was read.".into(),
                ));
            }
            Some(revision)
        };
        let inventory = self.trash_inventory(page)?;
        let targets = TrashTargets {
            root: page.clone(),
            pages: inventory.manifest.pages.clone(),
            subtree: inventory.subtree,
        };
        if !granted(&targets) {
            return Err(refused(
                "Moving this page would also move items the assistant was not given. Give it access to \
                 everything under the page, or move it yourself.",
            ));
        }
        let manifest = inventory.manifest;
        let meta = &self.index().state.pages[page];
        let title = meta.display_title().to_owned();
        let destination = match &meta.parent_id {
            Some(parent) => self.destination(&Place::Under(parent.clone()))?,
            None => "Workspace root".into(),
        };
        let mut edit = self.new_edit(page.clone(), title, source)?;
        edit.before = manifest
            .files
            .iter()
            .map(|file| format!("{}\n", file.path))
            .collect();
        if edit.before.is_empty() {
            edit.before = manifest
                .dirs
                .iter()
                .map(|dir| format!("{dir}/\n"))
                .collect();
        }
        edit.destination = Some(destination);
        edit.old_revision = revision;
        edit.action = Some(Action::Trash { manifest });
        self.save_proposal(edit)
    }

    pub(super) fn apply_trash(&mut self, edit: &mut Edit) -> Result<Vec<PageId>> {
        let Some(Action::Trash { manifest }) = &edit.action else {
            return Err(refused("This is not a move to the Trash."));
        };
        let reviewed = manifest.clone();
        self.refresh(&[], &[]);
        let guard = acquire(self, ASSISTANT_WRITER).map_err(|outcome| {
            AssistantError::Refused(outcome.message.unwrap_or_else(|| "Try again.".into()))
        })?;
        let inventory = self.trash_inventory(&edit.page_id)?;
        if !reviewed.same_effect(&inventory.manifest) {
            return Err(AssistantError::Stale(CHANGED.into()));
        }
        let moves = plan_trash_moves(
            &self.root,
            inventory.file.as_deref(),
            &inventory.folder,
            &inventory.copies,
        )
        .map_err(|e| self.assistant_io(TRASH_DIR, e))?;
        let mut manifest = inventory.manifest;
        manifest.moves = moves;
        manifest.moved_ms = unix_ms();
        let files = manifest.files_at(|path| Some(path.to_owned()));
        let changed = manifest.pages.clone();
        let moves = manifest.moves.clone();
        // As an ordinary move to the Trash does, keep the page's bytes in its history.
        if let (Some(file), Some(id)) = (&inventory.file, manifest.pages.first()) {
            let bytes = fs::read(self.root.join(file)).map_err(|e| self.assistant_io(file, e))?;
            self.history
                .save(&guard, id, &bytes)
                .map_err(|e| self.assistant_io("history", e))?;
        }
        edit.action = Some(Action::Trash { manifest });
        // The planned renames are on disk before anything moves, so that an interrupted move can be judged.
        self.save_edit(edit)?;
        let warnings = move_planned(self, &guard, &moves, &files, ASSISTANT_WRITER)
            .map_err(|(_, message)| AssistantError::Refused(message))?;
        drop(guard);
        crate::rename::merge_warnings(&mut edit.warnings, &warnings);
        self.refresh(&[], &[]);
        self.stamp_trash(edit);
        if let Some(Action::Trash { manifest }) = &edit.action {
            // A writer that does not take the vault lock can add a file between the inventory and the rename.
            if !self.trash_holds(manifest) {
                edit.warnings.push(
                    "Files changed while the page was moved. Check the Trash before restoring."
                        .into(),
                );
            }
        }
        edit.new_revision = edit.old_revision.clone();
        Ok(changed)
    }

    /// Remembers the entry the move just put in the Trash.
    pub(super) fn stamp_trash(&self, edit: &mut Edit) {
        if let Some(Action::Trash { manifest }) = &mut edit.action {
            manifest.stamp = manifest
                .moves
                .last()
                .and_then(|(_, to)| change_time(&self.root, to));
        }
    }

    pub(super) fn restore_trash(&mut self, edit: &Edit) -> Result<Vec<PageId>> {
        let Some(Action::Trash { manifest }) = &edit.action else {
            return Err(refused("This is not a move to the Trash."));
        };
        self.refresh(&[], &[]);
        let guard = acquire(self, APP_WRITER).map_err(|outcome| {
            AssistantError::Refused(outcome.message.unwrap_or_else(|| "Try again.".into()))
        })?;
        if let Some(problem) = self.restore_problem(&edit.id, manifest)? {
            return Err(AssistantError::Stale(problem));
        }
        let back: Vec<(String, String)> = manifest
            .moves
            .iter()
            .map(|(from, to)| (to.clone(), from.clone()))
            .collect();
        let files = manifest.files_at(|path| moved_path(path, &manifest.moves));
        move_planned(self, &guard, &back, &files, APP_WRITER)
            .map_err(|(_, message)| AssistantError::Refused(message))?;
        drop(guard);
        self.refresh(&[], &[]);
        Ok(manifest.pages.clone())
    }

    /// The files of the moved tree as they are in the Trash, keyed by the path they had before. `None` when an entry
    /// is missing or the tree cannot be read safely.
    fn trash_contents(&self, manifest: &TrashManifest) -> Option<TrashContents> {
        let mut files = BTreeMap::new();
        let mut dirs = Vec::new();
        for (from, to) in &manifest.moves {
            let kind = entry_type(&self.root, to)?;
            let mut found = Vec::new();
            let mut folders = Vec::new();
            if kind.is_dir() {
                folders.push(to.clone());
                walk(&self.root, to, 0, &mut found, &mut folders).ok()?;
            } else if kind.is_file() {
                found.push(to.clone());
            } else {
                return None;
            }
            let back = |path: &str| format!("{from}{}", &path[to.len()..]);
            for path in found {
                files.insert(back(&path), fs::read(self.root.join(&path)).ok()?);
            }
            dirs.extend(folders.iter().map(|path| back(path)));
        }
        dirs.sort();
        Some((files, dirs))
    }

    /// Takes over the ids that the hub wrote into moved pages that had none, and into the parent. Only a write the
    /// journal shows as made by the hub or its sync, directly on the reviewed bytes, adding the id and nothing else,
    /// counts: the manifest then names the page as the hub does. Returns whether anything was taken over.
    fn adopt_hub_ids(&self, manifest: &mut TrashManifest) -> Result<bool> {
        if manifest.parent_original.is_none()
            && manifest.files.iter().all(|file| file.original.is_none())
        {
            return Ok(false);
        }
        let commits: Vec<Commit> = self
            .journal
            .commits(manifest.moved_ms)
            .map_err(|e| self.assistant_io("journal", e))?
            .into_iter()
            .filter(|commit| {
                commit.action.is_none()
                    && [SYNC_WRITER, HUB_WRITER].contains(&commit.writer.as_str())
            })
            .collect();
        if commits.is_empty() {
            return Ok(false);
        }
        let adopted = |at: &str, original: &str| -> Option<(PageId, Revision)> {
            let bytes = fs::read(self.root.join(at)).ok()?;
            let (before, after) = (revision_of(original.as_bytes()), revision_of(&bytes));
            commits.iter().find(|commit| {
                commit.path == at
                    && commit.old.as_ref() == Some(&before)
                    && commit.new.as_ref() == Some(&after)
            })?;
            let page = self
                .index()
                .state
                .pages
                .values()
                .find(|page| page.id_stored && page.path == at)?;
            (ensure_id(original.as_bytes(), &page.id) == bytes).then(|| (page.id.clone(), after))
        };
        let root_to = manifest.root_move().map(|(_, to)| to.clone());
        let folder_root = manifest
            .root_move()
            .is_some_and(|(from, _)| manifest.files.iter().all(|file| file.path != *from));
        let (mut changed, mut root_changed) = (false, false);
        for file in &mut manifest.files {
            let Some(original) = &file.original else {
                continue;
            };
            let Some(at) = moved_path(&file.path, &manifest.moves) else {
                continue;
            };
            let Some((id, revision)) = adopted(&at, original) else {
                continue;
            };
            if let Some(old) = manifest.index_ids.remove(&file.path) {
                for page in manifest.pages.iter_mut().filter(|page| **page == old) {
                    page.clone_from(&id);
                }
            }
            file.revision = revision;
            file.original = None;
            changed = true;
            root_changed |= folder_root || root_to.as_ref() == Some(&at);
        }
        if let Some((path, original)) = &manifest.parent_original
            && let Some((id, _)) = adopted(path, original)
        {
            manifest.parent = Some(id);
            manifest.parent_original = None;
            changed = true;
        }
        // The hub's write is the change the entry's time shows.
        if root_changed {
            manifest.stamp = root_to.and_then(|to| change_time(&self.root, &to));
        }
        Ok(changed)
    }

    /// Records, while the journal still shows who wrote them, the ids a hub gave the pages of an applied move.
    pub(super) fn take_hub_ids(&self, edit: &mut Edit) -> Result<()> {
        let Some(Action::Trash { manifest }) = &edit.action else {
            return Ok(());
        };
        let mut adopted = manifest.clone();
        if !self.adopt_hub_ids(&mut adopted)? {
            return Ok(());
        }
        if let Some(root) = adopted.pages.first() {
            edit.page_id.clone_from(root);
        }
        edit.action = Some(Action::Trash { manifest: adopted });
        self.save_edit(edit)
    }

    /// Whether the Trash holds exactly what the move put there.
    fn trash_holds(&self, manifest: &TrashManifest) -> bool {
        self.trash_contents(manifest).is_some_and(|(files, dirs)| {
            dirs == manifest.dirs
                && files.len() == manifest.files.len()
                && manifest.files.iter().all(|expected| {
                    files
                        .get(&expected.path)
                        .is_some_and(|bytes| revision_of(bytes) == expected.revision)
                })
        })
    }

    /// Why the move cannot be undone exactly, as things are now.
    fn restore_problem(&self, edit_id: &str, manifest: &TrashManifest) -> Result<Option<String>> {
        let mut manifest = manifest.clone();
        self.adopt_hub_ids(&mut manifest)?;
        let manifest = &manifest;
        let exists = |rel: &str| entry_type(&self.root, rel).is_some();
        let Some((original, _)) = manifest.root_move() else {
            return Ok(Some("Nothing was moved.".into()));
        };
        if manifest.moves.iter().any(|(_, to)| !exists(to)) {
            return Ok(Some(
                "The page is no longer in the Trash. It may have been restored or permanently deleted."
                    .into(),
            ));
        }
        let dir = dirname(original);
        let stem = if manifest.files.iter().any(|file| file.path == *original) {
            basename(strip_extension(original))
        } else {
            basename(original)
        };
        let taken = manifest.moves.iter().any(|(from, _)| exists(from))
            || crate::move_page::free_name(self, dir, stem)
                .map_err(|e| self.assistant_io(dir, e))?
                != stem;
        if taken {
            return Ok(Some(
                "Something else now has this page's place or name. Open the Trash to restore it elsewhere."
                    .into(),
            ));
        }
        let live_here = |page: &PageMeta| {
            page.trashed_at.is_none() && !is_in_trash(&page.path) && self.page_folder(page) == dir
        };
        let parent_stands = match &manifest.parent {
            Some(id) => self.index().state.pages.get(id).is_some_and(live_here),
            None => dir.is_empty(),
        };
        if !parent_stands {
            return Ok(Some(
                "The page it was under has moved or is gone. Open the Trash to restore it elsewhere."
                    .into(),
            ));
        }
        let order_changed = manifest
            .pages
            .first()
            .and_then(|id| self.index().state.pages.get(id))
            .is_some_and(|page| page.order_key != manifest.order_key);
        if order_changed || !self.trash_holds(manifest) {
            return Ok(Some(
                "Something in the Trash changed since. Open the Trash to restore it.".into(),
            ));
        }
        // A later restore and another move to the Trash leave the same names and bytes; the entry's change time and
        // the journal still tell.
        let moved_again = manifest.stamp.is_some()
            && manifest
                .root_move()
                .and_then(|(_, to)| change_time(&self.root, to))
                != manifest.stamp;
        let apply = format!("{edit_id}:apply");
        let landed: Vec<String> = manifest.files_at(|path| moved_path(path, &manifest.moves));
        let moved_since = self
            .journal
            .commits(manifest.moved_ms)
            .map_err(|e| self.assistant_io("journal", e))?
            .into_iter()
            .any(|commit| {
                commit.kind == Kind::Deleted
                    && commit.action.as_deref() != Some(apply.as_str())
                    && landed.contains(&commit.path)
            });
        Ok((moved_again || moved_since)
            .then(|| "The page was moved again since. Open the Trash to restore it.".into()))
    }

    pub(super) fn trash_problem(&self, edit: &Edit) -> Result<Option<String>> {
        let Some(Action::Trash { manifest }) = &edit.action else {
            return Ok(None);
        };
        match edit.state {
            EditState::Proposed => match self.trash_inventory(&edit.page_id) {
                Ok(now) => Ok((!manifest.same_effect(&now.manifest)).then(|| CHANGED.into())),
                Err(AssistantError::Stale(reason) | AssistantError::Refused(reason)) => {
                    Ok(Some(reason))
                }
                Err(error) => Err(error),
            },
            EditState::Applied => self.restore_problem(&edit.id, manifest),
            EditState::Applying | EditState::Undoing | EditState::Undone => Ok(None),
        }
    }

    /// The person put the page back themselves: everything is where it was, byte for byte, and nothing is in the Trash.
    pub(super) fn trash_restored_by_hand(&self, manifest: &TrashManifest) -> bool {
        !manifest.moves.is_empty()
            && manifest.moves.iter().all(|(from, to)| {
                entry_type(&self.root, to).is_none() && entry_type(&self.root, from).is_some()
            })
            && manifest.files.iter().all(|file| {
                fs::read(self.root.join(&file.path))
                    .is_ok_and(|bytes| revision_of(&bytes) == file.revision)
            })
    }

    /// Judges an interrupted move or restore by where the planned renames stand.
    pub(super) fn probe_trash(&self, manifest: &TrashManifest, undo: bool) -> Probe {
        if manifest.moves.is_empty() {
            return Probe::Untouched;
        }
        let there = |rel: &str| entry_type(&self.root, rel).is_some();
        let before = manifest
            .moves
            .iter()
            .all(|(from, to)| there(from) && !there(to));
        let after = manifest
            .moves
            .iter()
            .all(|(from, to)| !there(from) && there(to));
        match (before, after, undo) {
            (true, false, false) | (false, true, true) => Probe::Untouched,
            (false, true, false) | (true, false, true) => Probe::Done,
            _ => Probe::Unknown(
                "The move was interrupted: some items are in the Trash and some are not. Check the Trash."
                    .into(),
            ),
        }
    }

    /// Gives pages whose ids are only in the path index their ids back after an interrupted move.
    pub(super) fn keep_trash_ids(&mut self, manifest: &TrashManifest, restored: bool) {
        let ids: Vec<(String, PageId)> = manifest
            .index_ids
            .iter()
            .filter_map(|(path, id)| {
                let at = if restored {
                    path.clone()
                } else {
                    moved_path(path, &manifest.moves)?
                };
                Some((at, id.clone()))
            })
            .collect();
        let index = &mut self.index.path_index;
        let mut changed = false;
        for (path, id) in ids {
            changed |= index.ids.insert(path, id.clone()) != Some(id);
        }
        if changed && save_path_index(&self.state_dir, &self.index.path_index).is_ok() {
            self.refresh(&[], &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Origin;
    use crate::move_page::support::{exists, fixture, id_at, open, text, tree};
    use crate::paths::test_support::TempDir;

    fn kitchen(label: &str) -> (TempDir, Vault) {
        fixture(
            label,
            &[
                ("Meals.md", "meals\n"),
                ("Meals/Soup.md", "soup\n"),
                ("Meals/Soup/Stock.md", "stock\n"),
                ("Meals/Soup/pot.txt", "an attachment\n"),
                (
                    "Meals/Soup (conflict app 2026-01-01 120000).md",
                    "other soup\n",
                ),
            ],
        )
    }

    fn propose(vault: &mut Vault, path: &str) -> Edit {
        let (id, before) = (id_at(vault, path), text(vault, path));
        vault
            .propose_trash(
                &id,
                &before,
                &|_| true,
                Source {
                    origin: Origin::Conversation,
                    model: "test".into(),
                    summary: "Trash".into(),
                    turn: None,
                },
            )
            .unwrap()
    }

    #[test]
    fn a_trashed_tree_comes_back_exactly_after_a_restart() {
        let (dir, mut vault) = kitchen("trash-round");
        let before = tree(&vault, "Meals");
        let (soup, stock) = (
            id_at(&vault, "Meals/Soup.md"),
            id_at(&vault, "Meals/Soup/Stock.md"),
        );
        let edit = propose(&mut vault, "Meals/Soup.md");
        assert_eq!(tree(&vault, "Meals"), before, "a proposal moves nothing");
        let (applied, changed) = vault.apply_edit(&edit.id, true).unwrap();
        assert_eq!(applied.state, EditState::Applied);
        assert!(changed.contains(&stock) && !exists(&vault, "Meals/Soup"));
        assert!(!exists(&vault, "Meals/Soup.md"));
        assert!(vault.apply_edit(&edit.id, true).unwrap().1.is_empty());
        drop(vault);

        let mut vault = open(&dir);
        assert_eq!(
            vault.undo_edit(&edit.id).unwrap().0.state,
            EditState::Undone
        );
        assert_eq!(tree(&vault, "Meals"), before);
        assert_eq!(id_at(&vault, "Meals/Soup.md"), soup);
        assert_eq!(id_at(&vault, "Meals/Soup/Stock.md"), stock);
        assert_eq!(text(&vault, "Meals/Soup.md"), "soup\n");
        assert_eq!(
            vault.undo_edit(&edit.id).unwrap().0.state,
            EditState::Undone
        );
    }

    #[test]
    fn what_was_not_shared_blocks_the_proposal_and_is_not_saved() {
        let (_dir, vault) = kitchen("trash-grant");
        let id = id_at(&vault, "Meals/Soup.md");
        let source = Source {
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Trash".into(),
            turn: None,
        };
        let refused = vault.propose_trash(&id, "soup\n", &|t| !t.subtree, source);
        assert!(matches!(refused, Err(AssistantError::Refused(_))));
        assert!(vault.assistant_edits(None).unwrap().is_empty());
        let leaf = id_at(&vault, "Meals/Soup/Stock.md");
        let source = Source {
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Trash".into(),
            turn: None,
        };
        vault
            .propose_trash(&leaf, "stock\n", &|t| !t.subtree, source)
            .unwrap();
    }

    #[test]
    fn a_tree_that_changed_since_review_is_not_moved() {
        let (dir, mut vault) = kitchen("trash-changed");
        let edit = propose(&mut vault, "Meals/Soup.md");
        dir.write("vault/Meals/Soup/New.md", b"new\n");
        assert!(matches!(
            vault.apply_edit(&edit.id, true),
            Err(AssistantError::Stale(_))
        ));
        assert!(exists(&vault, "Meals/Soup.md") && exists(&vault, "Meals/Soup/New.md"));
        assert_eq!(
            vault.assistant_edit(&edit.id).unwrap().state,
            EditState::Proposed
        );
    }

    #[test]
    fn restore_lets_a_hub_id_through_and_nothing_else() {
        let (_dir, mut vault) = kitchen("trash-hub-id");
        let soup = id_at(&vault, "Meals/Soup.md");
        let edit = propose(&mut vault, "Meals/Soup.md");
        vault.apply_edit(&edit.id, true).unwrap();
        vault.write_lazy_ids("hub");
        vault.undo_edit(&edit.id).unwrap();
        assert!(text(&vault, "Meals/Soup.md").contains(&soup));
        assert_eq!(id_at(&vault, "Meals/Soup.md"), soup);

        let edit = propose(&mut vault, "Meals/Soup.md");
        vault.apply_edit(&edit.id, true).unwrap();
        let Some(Action::Trash { manifest }) = vault.assistant_edit(&edit.id).unwrap().action
        else {
            panic!("a trash action");
        };
        let trashed = manifest.root_move().unwrap().1.clone();
        std::fs::write(vault.root().join(&trashed), "rewritten\n").unwrap();
        assert!(matches!(
            vault.undo_edit(&edit.id),
            Err(AssistantError::Stale(_))
        ));
        assert_eq!(
            vault.assistant_edit(&edit.id).unwrap().state,
            EditState::Applied
        );
        assert!(!exists(&vault, "Meals/Soup.md"));
    }

    #[test]
    fn another_page_with_the_same_bytes_and_another_id_is_not_the_one_that_was_moved() {
        let (_dir, mut vault) = kitchen("trash-impostor");
        let edit = propose(&mut vault, "Meals/Soup.md");
        vault.apply_edit(&edit.id, true).unwrap();
        let Some(Action::Trash { manifest }) = vault.assistant_edit(&edit.id).unwrap().action
        else {
            panic!("a trash action");
        };
        let trashed = manifest.root_move().unwrap().1.clone();
        // Exactly the reviewed bytes plus an id, but written by neither the hub nor its sync.
        std::fs::write(
            vault.root().join(&trashed),
            ensure_id(b"soup\n", "someoneelse00001"),
        )
        .unwrap();
        vault.refresh(&[], &[]);
        vault.reconcile_actions().unwrap();
        assert!(matches!(
            vault.undo_edit(&edit.id),
            Err(AssistantError::Stale(_))
        ));
        assert!(!exists(&vault, "Meals/Soup.md"));
    }

    #[test]
    fn restore_refuses_a_taken_name_or_a_moved_parent() {
        let (dir, mut vault) = kitchen("trash-taken");
        let edit = propose(&mut vault, "Meals/Soup.md");
        vault.apply_edit(&edit.id, true).unwrap();
        dir.write("vault/Meals/soup.md", b"someone else\n");
        assert!(vault.undo_edit(&edit.id).is_err());
        std::fs::remove_file(vault.root().join("Meals/soup.md")).unwrap();
        vault.refresh(&[], &[]);
        let meals = id_at(&vault, "Meals.md");
        assert_eq!(
            vault.rename_page(&meals, "Food", APP_WRITER).outcome,
            basa_core::ops::Outcome::Applied
        );
        assert!(vault.undo_edit(&edit.id).is_err());
        assert!(!exists(&vault, "Meals/Soup.md"));
    }

    #[test]
    fn an_interrupted_move_is_judged_from_the_files() {
        let (dir, mut vault) = kitchen("trash-crash");
        let edit = propose(&mut vault, "Meals/Soup.md");
        let (mut applied, _) = vault.apply_edit(&edit.id, true).unwrap();
        // Stopped after the last rename, before the record said so.
        applied.state = EditState::Applying;
        vault.save_edit(&applied).unwrap();
        drop(vault);
        let mut vault = open(&dir);
        vault.reconcile_actions().unwrap();
        assert_eq!(
            vault.assistant_edit(&edit.id).unwrap().state,
            EditState::Applied
        );

        // Stopped between renames: the page is back where it was and the folder is not.
        let Some(Action::Trash { manifest }) = &applied.action else {
            panic!("a trash action");
        };
        let (from, to) = manifest.root_move().unwrap();
        std::fs::rename(vault.root().join(to), vault.root().join(from)).unwrap();
        vault.save_edit(&applied).unwrap();
        vault.reconcile_actions().unwrap();
        let stuck = vault.assistant_edit(&edit.id).unwrap();
        assert_eq!(stuck.state, EditState::Applying);
        assert!(stuck.attention.is_some());
        assert!(vault.apply_edit(&edit.id, true).is_err());
        assert!(vault.undo_edit(&edit.id).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_move_out_and_back_that_no_journal_saw_is_not_the_reviewed_one() {
        let (_dir, mut vault) = kitchen("trash-again");
        let edit = propose(&mut vault, "Meals/Soup.md");
        let (applied, _) = vault.apply_edit(&edit.id, true).unwrap();
        let Some(Action::Trash { manifest }) = &applied.action else {
            panic!("a trash action");
        };
        let (from, to) = manifest.root_move().unwrap();
        // Coarse file clocks: give the later rename a later time.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (from, to) = (vault.root().join(from), vault.root().join(to));
        std::fs::rename(&to, &from).unwrap();
        std::fs::rename(&from, &to).unwrap();
        assert!(matches!(
            vault.undo_edit(&edit.id),
            Err(AssistantError::Stale(_))
        ));
        assert!(!from.exists());
    }

    #[test]
    fn a_damaged_record_hides_only_itself_and_clearing_moves_it_aside() {
        let (_dir, mut vault) = kitchen("trash-damaged");
        let edit = propose(&mut vault, "Meals/Soup.md");
        let edits = vault.state_dir().join("assistant/edits");
        std::fs::write(edits.join("badrecord0000001.json"), b"{").unwrap();
        vault.reconcile_actions().unwrap();
        let (readable, damaged) = vault.assistant_records().unwrap();
        assert_eq!(readable[0].id, edit.id);
        assert_eq!(damaged[0].id, "badrecord0000001");
        vault
            .mark_edit_review("badrecord0000001", true, true)
            .unwrap();
        assert!(vault.assistant_records().unwrap().1.is_empty());
        assert!(edits.join("badrecord0000001.unreadable").exists());
    }

    #[test]
    fn a_restore_by_hand_settles_the_action_and_a_later_trash_is_not_it() {
        let (_dir, mut vault) = kitchen("trash-hand");
        let soup = id_at(&vault, "Meals/Soup.md");
        let edit = propose(&mut vault, "Meals/Soup.md");
        vault.apply_edit(&edit.id, true).unwrap();
        assert_eq!(
            crate::trash::restore_page(&mut vault, &soup, APP_WRITER).outcome,
            basa_core::ops::Outcome::Applied
        );
        vault.reconcile_actions().unwrap();
        assert_eq!(
            vault.assistant_edit(&edit.id).unwrap().state,
            EditState::Undone
        );
    }
}
