//! Accepting, undoing and dismissing reversible actions.
//!
//! One action lock serializes these across processes; it is always taken before the vault lock. The record says
//! `applying` or `undoing` before anything changes, and every journal line of the writes carries the action's tag. An
//! action found in one of those states is judged from the journal and the files: done, untouched, or left for the
//! person when that cannot be proven. Nothing is written to decide it.

use std::fs;

use basa_core::model::PageId;
use basa_core::ops::{Revision, revision_of};
use basa_core::report::Report;
use basa_core::vault_paths::is_in_trash;

use super::{
    Action, AssistantError, EDITS, Edit, EditState, FOLDER, KEEP_DECLINED, Origin, Result, UPKEEP,
    text_of,
};
use crate::journal::{Commit, Phase, unix_ms};
use crate::lock::LockGuard;
use crate::personal::Todo;
use crate::session::Vault;

/// The journal keeps seven days; with no line of an older action there is no telling whether it wrote.
const EVIDENCE_MS: u64 = 6 * 24 * 60 * 60 * 1000;
const INTERRUPTED: &str = "This change was interrupted and could not be verified. Check the page.";
const PARTLY: &str = "This change was interrupted. Check the page and links to it.";

/// Where an interrupted action stands.
pub(super) enum Probe {
    Untouched,
    Done,
    /// The main effect is proven and the rest is not: applied or undone, and the person has to look.
    Unverified(String),
    Unknown(String),
}

fn tag(id: &str, undo: bool) -> String {
    format!("{id}:{}", if undo { "undo" } else { "apply" })
}

/// Two proposals to make a new task that differ only in the id and position drawn for it.
fn same_new_task(a: &str, b: &str) -> bool {
    match (
        serde_json::from_str::<Todo>(a),
        serde_json::from_str::<Todo>(b),
    ) {
        (Ok(a), Ok(mut b)) => {
            b.id.clone_from(&a.id);
            b.order = a.order;
            a == b
        }
        _ => false,
    }
}

impl Vault {
    fn action_lock(&self) -> Result<LockGuard> {
        let dir = self.state_dir().join(FOLDER);
        fs::create_dir_all(&dir).map_err(|e| self.assistant_io(FOLDER, e))?;
        LockGuard::acquire(&dir).map_err(|e| AssistantError::Refused(e.to_string()))
    }

    /// Saves a new proposal, or returns the pending one of the same turn that already says the same: a repeated call
    /// of the model gives one card, not two. Different requests never share a proposal.
    pub(super) fn save_proposal(&self, edit: Edit) -> Result<Edit> {
        let same = |old: &Edit| {
            old.state == EditState::Proposed
                && old.turn == edit.turn
                && old.origin == edit.origin
                && old.action == edit.action
                && old.creates == edit.creates
                && old.destination == edit.destination
                && old.before == edit.before
                && if edit.action == Some(Action::PersonalTask) && edit.before.is_empty() {
                    same_new_task(&old.after, &edit.after)
                } else {
                    old.after == edit.after
                        && if edit.creates.is_some() {
                            old.title == edit.title
                        } else {
                            old.page_id == edit.page_id
                        }
                }
        };
        if let Some(old) = self.assistant_edits(None)?.into_iter().find(same) {
            return Ok(old);
        }
        self.save_edit(&edit)?;
        Ok(edit)
    }

    /// Makes a proposed edit and returns it with every page it changed. `Stale` leaves both the pages and the
    /// proposal as they were. Accepting again, or from a second window, returns the applied edit.
    pub fn apply_edit(&mut self, id: &str, seen: bool) -> Result<(Edit, Vec<PageId>)> {
        let _lock = self.action_lock()?;
        let mut edit = self.assistant_edit(id)?;
        let mut wrote = self.settle(&mut edit)?;
        match edit.state {
            EditState::Proposed => {}
            EditState::Applied => return Ok((edit, wrote)),
            EditState::Undone => {
                return Err(AssistantError::Refused("This edit was undone.".to_owned()));
            }
            EditState::Applying | EditState::Undoing => return Err(unsettled(&edit)),
        }
        if let Some(problem) = self.action_problem(&edit)? {
            return Err(AssistantError::Stale(problem));
        }
        self.begin(&mut edit, EditState::Applying)?;
        match self.correlated(&tag(&edit.id, false), |vault| vault.perform(&mut edit)) {
            Ok(changed) => {
                wrote.extend(changed);
                edit.seen = seen;
                self.complete(&mut edit, EditState::Applied)?;
            }
            Err(error) => {
                wrote.extend(self.after_failure(&mut edit, false)?);
                if edit.state != EditState::Applied {
                    return Err(error);
                }
                edit.seen = seen;
                self.save_edit(&edit)?;
            }
        }
        Ok((edit, wrote))
    }

    /// Takes one applied edit back and keeps what was written after it. It refuses, and changes nothing, where that
    /// cannot be done exactly. No model is involved.
    pub fn undo_edit(&mut self, id: &str) -> Result<(Edit, Vec<PageId>)> {
        let _lock = self.action_lock()?;
        let mut edit = self.assistant_edit(id)?;
        let mut wrote = self.settle(&mut edit)?;
        match edit.state {
            EditState::Applied => {}
            EditState::Undone => return Ok((edit, wrote)),
            EditState::Proposed => {
                return Err(AssistantError::Refused(
                    "This change is not applied.".into(),
                ));
            }
            EditState::Applying | EditState::Undoing => return Err(unsettled(&edit)),
        }
        if let Some(problem) = self.action_problem(&edit)? {
            return Err(AssistantError::Stale(problem));
        }
        self.begin(&mut edit, EditState::Undoing)?;
        match self.correlated(&tag(&edit.id, true), |vault| vault.revert(&mut edit)) {
            Ok(changed) => {
                wrote.extend(changed);
                edit.seen = true;
                self.complete(&mut edit, EditState::Undone)?;
            }
            Err(error) => {
                wrote.extend(self.after_failure(&mut edit, true)?);
                if edit.state != EditState::Undone {
                    return Err(error);
                }
            }
        }
        Ok((edit, wrote))
    }

    /// Every vault write names itself in the journal before it renames anything, and the other writes are all or
    /// nothing: a failed step with no line wrote nothing. Anything else is judged from the files.
    fn after_failure(&mut self, edit: &mut Edit, undo: bool) -> Result<Vec<PageId>> {
        let wrote_nothing = self
            .journal
            .action_lines(&tag(&edit.id, undo))
            .map_err(|e| self.assistant_io("journal", e))?
            .is_empty();
        if !wrote_nothing {
            return self.settle(edit);
        }
        edit.state = if undo {
            EditState::Applied
        } else {
            EditState::Proposed
        };
        self.save_edit(edit)?;
        Ok(Vec::new())
    }

    /// Tells the person that unfinished actions could not be checked. The workspace stays usable.
    pub fn report_assistant_recovery(&mut self, error: &AssistantError) {
        self.index.reports.push(Report::Other {
            code: "assistant_recovery_failed".into(),
            message: error.to_string(),
        });
    }

    /// Settles actions that a crash or a failed write left half done, and notices a page put back from the Trash by
    /// hand. Returns the pages found to have changed. Run it when the vault is opened. A record that cannot be read
    /// or judged is reported and does not stop the others.
    pub fn reconcile_actions(&mut self) -> Result<Vec<PageId>> {
        let pending: Vec<String> = self
            .assistant_edits(None)?
            .into_iter()
            .filter(|edit| match edit.state {
                EditState::Applying | EditState::Undoing => true,
                EditState::Applied => matches!(edit.action, Some(Action::Trash { .. })),
                EditState::Proposed | EditState::Undone => false,
            })
            .map(|edit| edit.id)
            .collect();
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let _lock = self.action_lock()?;
        let (mut changed, mut failed) = (Vec::new(), Vec::new());
        for id in pending {
            match self
                .assistant_edit(&id)
                .and_then(|mut edit| self.settle(&mut edit))
            {
                Ok(pages) => changed.extend(pages),
                Err(error) => failed.push(error),
            }
        }
        // Settling rescans, which starts the reports over: add these last.
        for error in &failed {
            self.report_assistant_recovery(error);
        }
        Ok(changed)
    }

    /// A trashed page was put back by the app's own restore: the move that took it there is settled for good.
    pub(crate) fn note_trash_restored(&mut self, page: &str) -> Result<()> {
        let restored = |edit: &Edit| {
            edit.page_id == page
                && edit.state == EditState::Applied
                && matches!(edit.action, Some(Action::Trash { .. }))
        };
        if !self.assistant_edits(Some(page))?.iter().any(restored) {
            return Ok(());
        }
        let _lock = self.action_lock()?;
        for mut edit in self.assistant_edits(Some(page))? {
            if restored(&edit) {
                edit.warnings.push("Restored from the Trash.".into());
                self.complete(&mut edit, EditState::Undone)?;
            }
        }
        Ok(())
    }

    /// Moves a damaged record aside, keeping its bytes; false when `id` names none.
    fn set_aside(&self, id: &str) -> Result<bool> {
        if !self.assistant_records()?.1.iter().any(|bad| bad.id == id) {
            return Ok(false);
        }
        let file = self.state_dir().join(Self::edit_file(id)?);
        fs::rename(&file, file.with_extension("unreadable"))
            .map_err(|e| self.assistant_io(EDITS, e))?;
        Ok(true)
    }

    /// Turns a proposal down, or clears a finished edit from the Inbox. A finished edit keeps its record and its undo.
    pub fn dismiss_edit(&mut self, id: &str) -> Result<()> {
        let _lock = self.action_lock()?;
        if self.set_aside(id)? {
            return Ok(());
        }
        let mut edit = self.assistant_edit(id)?;
        match edit.state {
            EditState::Proposed => {
                if edit.origin == Origin::Upkeep {
                    let mut upkeep = self.upkeep()?;
                    let declined = upkeep.declined.entry(edit.page_id).or_default();
                    declined.push(edit.summary);
                    let extra = declined.len().saturating_sub(KEEP_DECLINED);
                    declined.drain(..extra);
                    self.assistant_store(UPKEEP, &upkeep)?;
                }
                self.assistant_remove(&Self::edit_file(id)?)
            }
            EditState::Applied | EditState::Undone => {
                edit.seen = true;
                edit.cleared = true;
                edit.attention = None;
                self.save_edit(&edit)
            }
            EditState::Applying | EditState::Undoing => Err(unsettled(&edit)),
        }
    }

    pub fn mark_edits_seen(&mut self, ids: &[String]) -> Result<()> {
        let _lock = self.action_lock()?;
        for id in ids {
            let mut edit = self.assistant_edit(id)?;
            if !edit.seen {
                edit.seen = true;
                self.save_edit(&edit)?;
            }
        }
        Ok(())
    }

    /// The Inbox marks of one action. Clearing only hides it; the record and the undo stay.
    pub fn mark_edit_review(&mut self, id: &str, seen: bool, cleared: bool) -> Result<()> {
        let _lock = self.action_lock()?;
        if cleared && self.set_aside(id)? {
            return Ok(());
        }
        let mut edit = self.assistant_edit(id)?;
        edit.seen = seen;
        edit.cleared = cleared;
        self.save_edit(&edit)
    }

    fn begin(&self, edit: &mut Edit, state: EditState) -> Result<()> {
        edit.state = state;
        edit.attention = None;
        edit.updated_ms = unix_ms();
        self.save_edit(edit)
    }

    fn complete(&mut self, edit: &mut Edit, state: EditState) -> Result<()> {
        edit.state = state;
        edit.attention = None;
        edit.updated_ms = unix_ms();
        self.save_edit(edit)?;
        self.settle_upkeep(edit)
    }

    fn correlated<T>(&mut self, tag: &str, run: impl FnOnce(&mut Vault) -> T) -> T {
        self.journal.set_action(Some(tag.to_owned()));
        let out = run(self);
        self.journal.set_action(None);
        out
    }

    /// Moves an unfinished action to the state the files prove. Returns the pages it found changed.
    fn settle(&mut self, edit: &mut Edit) -> Result<Vec<PageId>> {
        let undo = match edit.state {
            EditState::Applying => false,
            EditState::Undoing => true,
            EditState::Applied => {
                // While the journal can still vouch for it, take over an id a hub wrote into a moved page.
                self.take_hub_ids(edit)?;
                let Some(Action::Trash { manifest }) = &edit.action else {
                    return Ok(Vec::new());
                };
                if !self.trash_restored_by_hand(manifest) {
                    return Ok(Vec::new());
                }
                let pages = manifest.pages.clone();
                edit.warnings.push("Restored from the Trash.".into());
                self.refresh(&[], &[]);
                self.complete(edit, EditState::Undone)?;
                return Ok(pages);
            }
            EditState::Proposed | EditState::Undone => return Ok(Vec::new()),
        };
        self.refresh(&[], &[]);
        let probe = self.probe(edit, undo)?;
        let doubt = match &probe {
            Probe::Unverified(reason) => Some(reason.clone()),
            _ => None,
        };
        match probe {
            Probe::Done | Probe::Unverified(_) => {
                if !undo {
                    self.stamp_trash(edit);
                }
                let pages = match &edit.action {
                    Some(Action::Trash { manifest }) => {
                        let manifest = manifest.clone();
                        self.keep_trash_ids(&manifest, undo);
                        manifest.pages
                    }
                    Some(Action::PersonalTask) => Vec::new(),
                    _ => vec![edit.page_id.clone()],
                };
                self.complete(
                    edit,
                    if undo {
                        EditState::Undone
                    } else {
                        EditState::Applied
                    },
                )?;
                if doubt.is_some() {
                    edit.attention = doubt;
                    self.save_edit(edit)?;
                }
                Ok(pages)
            }
            Probe::Untouched => {
                edit.state = if undo {
                    EditState::Applied
                } else {
                    EditState::Proposed
                };
                edit.attention = None;
                self.save_edit(edit)?;
                Ok(Vec::new())
            }
            Probe::Unknown(reason) => {
                edit.attention = Some(reason);
                self.save_edit(edit)?;
                Ok(Vec::new())
            }
        }
    }

    fn probe(&mut self, edit: &mut Edit, undo: bool) -> Result<Probe> {
        if edit.action == Some(Action::PersonalTask) {
            return self.probe_task(edit, undo);
        }
        if let Some(Action::Trash { manifest }) = &edit.action {
            return Ok(self.probe_trash(manifest, undo));
        }
        let lines = self
            .journal
            .action_lines(&tag(&edit.id, undo))
            .map_err(|e| self.assistant_io("journal", e))?;
        if lines.is_empty() {
            // Every write names itself in the journal before it renames anything.
            return Ok(if unix_ms().saturating_sub(edit.updated_ms) > EVIDENCE_MS {
                Probe::Unknown(INTERRUPTED.into())
            } else {
                Probe::Untouched
            });
        }
        match edit.action {
            Some(Action::Move { .. } | Action::Rename { .. }) => self.probe_tree(edit, undo),
            _ if edit.creates.is_some() => self.probe_created(edit, undo, &lines),
            _ => self.probe_text(edit, undo, &lines),
        }
    }

    fn probe_text(&self, edit: &mut Edit, undo: bool, lines: &[(Phase, Commit)]) -> Result<Probe> {
        let mut done: Option<(Revision, Revision)> =
            change_of(lines, Phase::Commit).map(|(_, old, new)| (old.clone(), new.clone()));
        if done.is_none() {
            let Some((path, old, new)) = change_of(lines, Phase::Intent) else {
                return Ok(Probe::Unknown(INTERRUPTED.into()));
            };
            let current = fs::read(self.root().join(path))
                .ok()
                .map(|bytes| revision_of(&bytes));
            if current.as_ref() == Some(old) {
                return Ok(Probe::Untouched);
            }
            if current.as_ref() != Some(new) {
                return Ok(Probe::Unknown(INTERRUPTED.into()));
            }
            done = Some((old.clone(), new.clone()));
        }
        if !undo && let Some((old, new)) = done {
            for (text, revision) in [(&mut edit.before, &old), (&mut edit.after, &new)] {
                if let Some(bytes) = self.read_revision(revision) {
                    *text = text_of(bytes)?;
                }
            }
            edit.old_revision = Some(old);
            edit.new_revision = Some(new);
        }
        Ok(Probe::Done)
    }

    fn probe_created(
        &self,
        edit: &mut Edit,
        undo: bool,
        lines: &[(Phase, Commit)],
    ) -> Result<Probe> {
        let page = self.index().state.pages.get(&edit.page_id);
        let trashed = page.is_some_and(|page| is_in_trash(&page.path));
        if undo {
            return Ok(if trashed {
                Probe::Done
            } else if page.is_some() {
                Probe::Untouched
            } else {
                Probe::Unknown(INTERRUPTED.into())
            });
        }
        let Some(page) = page else {
            return Ok(Probe::Untouched);
        };
        // The page holds the id drawn for this proposal, so this action made it. Its creation revision is what the
        // journal says was written there, never what the file holds now: Undo must see later writing as a change.
        let made = [Phase::Commit, Phase::Intent]
            .into_iter()
            .find_map(|phase| {
                lines
                    .iter()
                    .find(|(at, line)| *at == phase && line.old.is_none() && line.path == page.path)
                    .and_then(|(_, line)| line.new.clone())
            });
        let Some(revision) = made else {
            return Ok(Probe::Unknown(INTERRUPTED.into()));
        };
        if let Some(bytes) = self.read_revision(&revision) {
            edit.after = text_of(bytes)?;
        }
        edit.new_revision = Some(revision);
        Ok(Probe::Done)
    }

    fn probe_tree(&self, edit: &mut Edit, undo: bool) -> Result<Probe> {
        let Some(meta) = self.index().state.pages.get(&edit.page_id) else {
            return Ok(Probe::Unknown(INTERRUPTED.into()));
        };
        let title = meta.display_title();
        let (started, done) = match &edit.action {
            Some(Action::Move { from, to, path, .. }) => {
                let at_origin = meta.parent_id == *from && meta.path == *path;
                let moved = meta.parent_id == *to && meta.path != *path;
                if undo {
                    (moved, at_origin)
                } else {
                    (at_origin, moved)
                }
            }
            Some(Action::Rename { from, to, path, .. }) => {
                let original = title == from && meta.path == *path;
                let renamed = title == to;
                if undo {
                    (renamed, original)
                } else {
                    (original, renamed)
                }
            }
            _ => (false, false),
        };
        if started {
            return Ok(Probe::Untouched);
        }
        if !done {
            return Ok(Probe::Unknown(PARTLY.into()));
        }
        if !undo {
            let path = meta.path.clone();
            edit.new_revision = self.assistant_read(&edit.page_id).ok().map(|(_, r)| r);
            if let Some(Action::Move { applied_path, .. } | Action::Rename { applied_path, .. }) =
                &mut edit.action
            {
                *applied_path = Some(path);
            }
        }
        // The page is where it should be; link and ordering updates that follow the move cannot be proven.
        Ok(Probe::Unverified(PARTLY.into()))
    }
}

/// The first line of `phase` that replaced a page's bytes: its path, and the revisions before and after.
fn change_of(lines: &[(Phase, Commit)], phase: Phase) -> Option<(&str, &Revision, &Revision)> {
    lines
        .iter()
        .filter(|(at, _)| *at == phase)
        .find_map(|(_, line)| Some((line.path.as_str(), line.old.as_ref()?, line.new.as_ref()?)))
}

fn unsettled(edit: &Edit) -> AssistantError {
    AssistantError::Stale(edit.attention.clone().unwrap_or_else(|| INTERRUPTED.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::{Place, Source};
    use crate::move_page::support::{fixture, open, text};

    #[test]
    fn a_recovered_creation_is_not_undone_over_what_was_written_since() {
        let (dir, mut vault) = fixture("create-crash", &[("Note.md", "one\n")]);
        let source = Source {
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Make".into(),
            turn: None,
        };
        let edit = vault
            .propose_page("Made", Place::Top, "from the assistant\n", source)
            .unwrap();
        let (mut applied, _) = vault.apply_edit(&edit.id, true).unwrap();
        let made = applied.new_revision.clone();
        // Stopped after the page was written, before the receipt was saved; then the person wrote in it.
        applied.state = EditState::Applying;
        applied.new_revision = None;
        vault.save_edit(&applied).unwrap();
        let written = format!("{}mine\n", text(&vault, "Made.md"));
        dir.write("vault/Made.md", written.as_bytes());
        drop(vault);

        let mut vault = open(&dir);
        vault.reconcile_actions().unwrap();
        let recovered = vault.assistant_edit(&edit.id).unwrap();
        assert_eq!(recovered.state, EditState::Applied);
        assert_eq!(recovered.new_revision, made);
        assert!(matches!(
            vault.undo_edit(&edit.id),
            Err(AssistantError::Stale(_))
        ));
        assert_eq!(text(&vault, "Made.md"), written);
    }
}
