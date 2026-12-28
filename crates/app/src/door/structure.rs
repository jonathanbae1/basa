//! `move_page`, `rename_page`, `untrash_page`, `duplicate_page` and `update_page_settings` (sections 4.25 to 4.27,
//! 4.34 and 4.35): the page operations of the app's sidebar, through the vault entry points the app runs for them
//! (`basa-ffi` `commands.rs`), so links are rewritten and copies are named exactly as the app does it.

use super::Door;
use super::args::{arg_bool, arg_int, arg_str, now_ms, on_conflict_of, parse_page_ref};
use super::replies::{
    Extras, Failure, PageInfo, from_rejection, render_outcome, vault_failure, write_failure,
};
use super::templates::copy_reply;
use basa_core::commands::{Command, PageFile, PageFiles, Planned, normalize_title, plan};
use basa_core::favorites::favorites;
use basa_core::model::MAX_TITLE_LENGTH;
use basa_core::ops::{
    Change, ConflictInfo, OnConflict, Outcome, RejectCode, WriteOutcome, WriteRequest,
};
use basa_core::tree;
use basa_vault::session::{PageRef, RenameOutcome, VaultError};
use basa_vault::trash::TrashOutcome;
use serde_json::{Map, Value, json};

/// Which tool a stale base is reported for: `detail.reason` of the conflict and `detail.why` of the refusal.
#[derive(Clone, Copy)]
enum Operation {
    Move,
    Rename,
}

/// The frontmatter keys to set on the page, and for each other favorite to renumber, its id and write.
type SettingsPatch = (Map<String, Value>, Vec<(String, WriteRequest)>);

impl Operation {
    fn stale(self) -> &'static str {
        match self {
            Operation::Move => "stale_move",
            Operation::Rename => "stale_rename",
        }
    }

    /// The key of the reply that names the path the page had.
    fn previous_path_key(self) -> &'static str {
        match self {
            Operation::Move => "moved_from",
            Operation::Rename => "renamed_from",
        }
    }
}

/// The reason a refusal of the vault is reported with: the vault says why in its message, and the code decides what
/// a caller can branch on.
fn refusal_reason(code: RejectCode) -> &'static str {
    match code {
        RejectCode::Exists => "name_taken",
        RejectCode::ReadOnly => "read_only",
        RejectCode::NotFound => "page",
        RejectCode::Invalid => "refused",
        RejectCode::LockTimeout => "lock_timeout",
        RejectCode::Io => "io",
        _ => "internal",
    }
}

impl Door {
    pub(super) fn move_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        if let Some(f) = folder_only_refusal(&target.info.title, target.folder_only, "move") {
            return fail(f);
        }
        let parent = match m.get("parent") {
            Some(Value::String(text)) => match self.lookup(text, "parent") {
                Ok(meta) => Some(meta.id.clone()),
                Err(f) => return fail(f),
            },
            _ => None,
        };
        let index = arg_int(m, "position").map(|n| n as usize);
        if let Some(reply) = self.stale_base(
            m,
            &target.info.id,
            &target.path,
            base.as_deref(),
            Operation::Move,
        ) {
            return reply;
        }
        self.move_under_lock(
            m,
            &target.info,
            &target.path,
            base.as_deref(),
            parent.as_ref(),
            index,
        )
    }

    /// The vault's move, which checks `base` itself under the vault lock: a writer of another process can commit
    /// between `stale_base` and the lock, and the move is not applied to a page the caller never read. The reply of
    /// that refusal is the one `stale_base` gives for the page as it is now.
    fn move_under_lock(
        &mut self,
        m: &Map<String, Value>,
        info: &PageInfo,
        path: &str,
        base: Option<&str>,
        parent: Option<&String>,
        index: Option<usize>,
    ) -> Value {
        let writer = self.writer.clone();
        let outcome = match base {
            Some(base) => {
                self.vault
                    .move_page_expecting(&info.id, parent, index, &writer, &base.to_string())
            }
            None => self.vault.move_page(&info.id, parent, index, &writer),
        };
        if outcome.code == Some(RejectCode::Conflict)
            && let Some(current) = outcome.revisions.get(&info.id)
        {
            return self.conflict_reply(m, info, path, base, current, Operation::Move);
        }
        self.page_operation_reply(info, base, path, outcome, Operation::Move)
    }

    pub(super) fn rename_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        if let Some(f) = folder_only_refusal(&target.info.title, target.folder_only, "rename") {
            return fail(f);
        }
        // The same rule as `create_page`'s title; the vault then names the file after the normalized title.
        let title = arg_str(m, "title").unwrap_or_default();
        if title.trim().is_empty() || title.trim().chars().count() > MAX_TITLE_LENGTH {
            return Failure::invalid(
                "bad_title",
                format!("title must be 1 to {MAX_TITLE_LENGTH} characters after trimming"),
            )
            .with("argument", "title")
            .read_reply();
        }
        if let Some(reply) = self.stale_base(
            m,
            &target.info.id,
            &target.path,
            base.as_deref(),
            Operation::Rename,
        ) {
            return reply;
        }
        self.rename_under_lock(
            m,
            &target.info,
            &target.path,
            base.as_deref(),
            &normalize_title(title),
        )
    }

    /// The vault's rename, which checks `base` itself under the vault lock: a writer of another
    /// process can commit between `stale_base` and the lock, and the rename is not applied to a
    /// page the caller never read.
    fn rename_under_lock(
        &mut self,
        m: &Map<String, Value>,
        info: &PageInfo,
        path: &str,
        base: Option<&str>,
        title: &str,
    ) -> Value {
        let writer = self.writer.clone();
        let outcome = match base {
            Some(base) => {
                self.vault
                    .rename_page_expecting(&info.id, title, &writer, &base.to_string())
            }
            None => self.vault.rename_page(&info.id, title, &writer),
        };
        if outcome.code == Some(RejectCode::Conflict)
            && let Some(current) = outcome.revisions.get(&info.id)
        {
            return self.conflict_reply(m, info, path, base, current, Operation::Rename);
        }
        self.page_operation_reply(info, base, path, outcome, Operation::Rename)
    }

    /// `duplicate_page`: the app's `page.duplicate`, a copy beside the page.
    pub(super) fn duplicate_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let id = match self.lookup(text, "page") {
            Ok(meta) => meta.id.clone(),
            Err(f) => return write_failure(&f, text, None, None),
        };
        let new_id = self.vault.next_page_id();
        let command = Command::PageDuplicate {
            id: id.clone(),
            new_id: new_id.clone(),
            now: now_ms(),
        };
        if let Err(rejection) = plan(&self.vault.index().state, &PageFiles::default(), &command) {
            return write_failure(&from_rejection(rejection), text, None, None);
        }
        let result = self.vault.duplicate_page(&id, &new_id, &self.writer);
        copy_reply(&new_id, result)
    }

    /// `update_page_settings`: the app's `page.setIcon`, `page.setCover`, `page.setFavorite`,
    /// `page.setHideTasks` and `page.setFolder`, as one write of the page's frontmatter.
    pub(super) fn update_page_settings(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        if target.folder_only {
            return fail(
                Failure::invalid(
                    "folder_only_page",
                    "this page is a folder with no file, so it has no frontmatter to change",
                )
                .with("argument", "page"),
            );
        }
        let (set, siblings) = match self.settings_patch(m, &target.info.id, &target.path) {
            Ok(planned) => planned,
            Err(f) => return fail(f),
        };
        let request = self.request(
            m,
            &target.path,
            base,
            Change::FrontmatterPatch { set },
            Vec::new(),
        );
        let out = self.vault.write(request);
        let mut reply = render_outcome(&out, Some(&target.info), Extras::default());
        if !matches!(out.outcome, Outcome::Applied | Outcome::Merged) {
            return reply;
        }
        let (mut reordered, mut not_reordered) = (Vec::new(), Vec::new());
        for (id, mut write) in siblings {
            write.writer.clone_from(&self.writer);
            write.on_conflict = OnConflict::Reject;
            let out = self.vault.write(write);
            if matches!(out.outcome, Outcome::Applied | Outcome::Merged) {
                reordered.push(json!({ "id": id, "path": out.path, "revision": out.revision }));
            } else {
                not_reordered.push(json!({
                    "path": out.path,
                    "code": out.code.map(super::replies::code_str),
                    "message": out.message,
                }));
            }
        }
        for (key, pages) in [("reordered", reordered), ("not_reordered", not_reordered)] {
            if !pages.is_empty() {
                reply[key] = Value::Array(pages);
            }
        }
        reply
    }

    /// The frontmatter keys the given settings change, and the writes of the other favorites whose place a new
    /// favorite moved.
    fn settings_patch(
        &self,
        m: &Map<String, Value>,
        id: &str,
        path: &str,
    ) -> Result<SettingsPatch, Failure> {
        let now = now_ms();
        let text = |name| arg_str(m, name).map(str::to_owned);
        let mut commands = Vec::new();
        if let Some(icon) = text("icon") {
            commands.push(Command::PageSetIcon {
                id: id.to_owned(),
                icon: Some(icon),
                now,
            });
        }
        if let Some(cover) = text("cover") {
            commands.push(Command::PageSetCover {
                id: id.to_owned(),
                cover: Some(cover),
                now,
            });
        }
        let favorite = arg_bool(m, "favorite");
        if let Some(favorite) = favorite {
            commands.push(Command::PageSetFavorite {
                id: id.to_owned(),
                favorite,
                index: None,
            });
        }
        if let Some(hide) = arg_bool(m, "hide_tasks") {
            commands.push(Command::PageSetHideTasks {
                id: id.to_owned(),
                hide,
                now,
            });
        }
        if let Some(folder) = arg_bool(m, "folder") {
            commands.push(Command::PageSetFolder {
                id: id.to_owned(),
                folder,
                now,
            });
        }
        if commands.is_empty() {
            return Err(Failure::bad_argument(
                "icon",
                "give at least one of icon, cover, favorite, hide_tasks and folder",
            ));
        }
        let state = &self.vault.index().state;
        let read = |id: &str| {
            let read = self.vault.read_page(&PageRef::Id(id.to_owned()))?;
            Ok(PageFile {
                path: read.path,
                revision: read.revision,
                bytes: read.bytes,
            })
        };
        let mut files = PageFiles::default();
        let own = read(id).map_err(|e: VaultError| vault_failure(&e, "page", id))?;
        files.files.insert(id.to_owned(), own);
        if favorite == Some(true) {
            for other in favorites(&state.pages) {
                // A favorite that cannot be read matters only when its place has to be rewritten, and then the
                // planner refuses, naming it.
                if other.id != id
                    && !self.is_folder_only(&other.id)
                    && let Ok(file) = read(&other.id)
                {
                    files.files.insert(other.id.clone(), file);
                }
            }
        }
        let (mut set, mut siblings) = (Map::new(), Vec::new());
        for command in &commands {
            for step in plan(state, &files, command).map_err(from_rejection)? {
                let Planned::Write(write) = step else {
                    return Err(Failure::internal(
                        "a page setting planned something other than a write",
                    ));
                };
                if write.path != path {
                    let id = files
                        .files
                        .iter()
                        .find(|(_, file)| file.path == write.path)
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default();
                    siblings.push((id, write));
                } else if let Change::FrontmatterPatch { set: keys } = write.change {
                    set.extend(keys);
                }
            }
        }
        Ok((set, siblings))
    }

    pub(super) fn untrash_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let reference = match parse_page_ref(text, "page") {
            Ok(r) => r,
            Err(f) => return write_failure(&f, text, None, None),
        };
        let Some(id) = self.vault.resolve(&reference) else {
            let f = Failure::new(
                RejectCode::NotFound,
                "page",
                format!("no page named {text}"),
            )
            .with("argument", "page")
            .with("value", text);
            return write_failure(&f, text, None, None);
        };
        let Some(meta) = self.vault.index().state.pages.get(&id) else {
            return Failure::internal("the index lost the page").read_reply();
        };
        let trash_path = meta.path.clone();
        let info = PageInfo {
            id: id.clone(),
            id_persisted: meta.id_stored,
            title: meta.display_title().to_string(),
        };
        let writer = self.writer.clone();
        let outcome = self.vault.restore_page(&id, &writer);
        self.restore_reply(&info, &trash_path, outcome)
    }

    /// The reply of a stale `base_revision` (section 4.25, 4.26), the one of a stale `trash_page`: a `conflict` without a
    /// copy, or with `on_conflict: reject` a `rejected` with code `conflict`. `None` when the file is at `base`.
    /// A move or a rename never merges: it carries no change that could be applied to a newer version.
    fn stale_base(
        &self,
        m: &Map<String, Value>,
        id: &str,
        path: &str,
        base: Option<&str>,
        operation: Operation,
    ) -> Option<Value> {
        let info = self.page_info_of(id)?;
        let read = match self.vault.read_page(&PageRef::Id(id.to_string())) {
            Ok(read) => read,
            Err(error) => {
                return Some(write_failure(
                    &vault_failure(&error, "page", id),
                    path,
                    base,
                    Some(&info),
                ));
            }
        };
        if Some(read.revision.as_str()) == base {
            return None;
        }
        Some(self.conflict_reply(m, &info, path, base, &read.revision, operation))
    }

    /// The reply of the page at `path` being at `current` and not at `base`, whichever check found it: `stale_base`
    /// before the vault lock, or the vault under it. The page has a file here, since a folder-only page is refused
    /// before either check.
    fn conflict_reply(
        &self,
        m: &Map<String, Value>,
        info: &PageInfo,
        path: &str,
        base: Option<&str>,
        current: &str,
        operation: Operation,
    ) -> Value {
        let mut out = WriteOutcome::rejected(path, RejectCode::Conflict, "");
        out.revision = Some(current.to_string());
        out.base = base.map(str::to_string);
        if on_conflict_of(m) == OnConflict::Reject {
            out.message = Some(
                "the page changed since base_revision and on_conflict is reject: nothing was changed".to_string(),
            );
            out.detail = Some(json!({ "reason": "conflict", "why": operation.stale() }));
        } else {
            out.outcome = Outcome::Conflict;
            out.code = None;
            out.message = None;
            out.against = Some(current.to_string());
            out.against_class = self.vault.class_of(path, current);
            out.conflict = Some(ConflictInfo {
                file: None,
                base_missing: false,
                regions: Vec::new(),
            });
            out.detail = Some(json!({ "reason": operation.stale() }));
        }
        render_outcome(&out, Some(info), Extras::default())
    }

    fn page_info_of(&self, id: &str) -> Option<PageInfo> {
        let meta = self.vault.index().state.pages.get(id)?;
        Some(PageInfo {
            id: id.to_string(),
            id_persisted: meta.id_stored && !self.is_folder_only(id),
            title: meta.display_title().to_string(),
        })
    }

    /// The reply of a move or a rename: the outcome of section 3.3 for the page itself, the pages whose links the
    /// operation rewrote with their new revisions, the siblings whose order keys it wrote, and the pages it tried to
    /// rewrite and could not.
    fn page_operation_reply(
        &self,
        info: &PageInfo,
        base: Option<&str>,
        before: &str,
        outcome: RenameOutcome,
        operation: Operation,
    ) -> Value {
        if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
            let code = outcome.code.unwrap_or(RejectCode::Internal);
            let message = outcome.message.clone().unwrap_or_default();
            let f = Failure::new(code, refusal_reason(code), message);
            let mut reply = write_failure(&f, &outcome.path, base, Some(info));
            // The call read the file at `base` and changed nothing: that is still its revision.
            if let Some(fields) = reply.as_object_mut() {
                fields.insert("revision".into(), json!(base));
            }
            return reply;
        }
        let state = &self.vault.index().state;
        let page = state.pages.get(&info.id);
        let title = page.map_or_else(
            || info.title.clone(),
            |meta| meta.display_title().to_string(),
        );
        let revision = outcome.revisions.get(&info.id).cloned().or_else(|| {
            self.vault
                .read_page(&PageRef::Id(info.id.clone()))
                .ok()
                .map(|read| read.revision)
        });
        // The pages whose links were rewritten, with the revision their files have now.
        let ids_by_path: std::collections::HashMap<&str, &String> = state
            .pages
            .values()
            .map(|meta| (meta.path.as_str(), &meta.id))
            .collect();
        let mut retargeted: Vec<(&str, &String, &String)> = outcome
            .retargeted
            .iter()
            .filter(|write| {
                matches!(write.outcome, Outcome::Applied | Outcome::Merged) && !write.noop
            })
            .filter_map(|write| {
                let id = ids_by_path.get(write.path.as_str())?;
                Some((write.path.as_str(), *id, write.revision.as_ref()?))
            })
            .collect();
        retargeted.sort();
        // The other pages the operation wrote: the siblings whose `order:` keys a position changed.
        let reordered: Vec<Value> = {
            let mut others: Vec<(&str, &String, &String)> = outcome
                .revisions
                .iter()
                .filter(|(id, _)| {
                    **id != info.id && !retargeted.iter().any(|(_, linked, _)| linked == id)
                })
                .filter_map(|(id, revision)| {
                    state
                        .pages
                        .get(id)
                        .map(|meta| (meta.path.as_str(), id, revision))
                })
                .collect();
            others.sort();
            others
                .into_iter()
                .map(|(path, id, revision)| json!({ "id": id, "path": path, "revision": revision }))
                .collect()
        };
        let retargeted: Vec<Value> = retargeted
            .into_iter()
            .map(|(path, id, revision)| json!({ "id": id, "path": path, "revision": revision }))
            .collect();
        let not_retargeted: Vec<Value> = outcome
            .retargeted
            .iter()
            .filter(|write| !matches!(write.outcome, Outcome::Applied | Outcome::Merged))
            .map(|write| {
                json!({
                    "path": write.path,
                    "code": write.code.map(super::replies::code_str),
                    "message": write.message,
                })
            })
            .collect();
        let noop = outcome.path == before
            && retargeted.is_empty()
            && reordered.is_empty()
            && revision.as_deref() == base;
        let mut out = WriteOutcome::rejected(&outcome.path, RejectCode::Internal, "");
        out.outcome = outcome.outcome;
        out.code = None;
        out.message = None;
        out.revision = revision;
        out.base = base.map(str::to_string);
        out.noop = noop;
        out.warnings = outcome.warnings;
        let renamed = PageInfo {
            title,
            ..info.clone()
        };
        let mut reply = render_outcome(&out, Some(&renamed), Extras::default());
        let persisted = page.is_some_and(|meta| meta.id_stored);
        let fields = reply.as_object_mut().expect("a write reply is an object");
        fields.insert("id_persisted".into(), json!(persisted));
        fields.insert(operation.previous_path_key().into(), json!(before));
        fields.insert("retargeted".into(), Value::Array(retargeted));
        if !not_retargeted.is_empty() {
            fields.insert("not_retargeted".into(), Value::Array(not_retargeted));
        }
        if !reordered.is_empty() {
            fields.insert("reordered".into(), Value::Array(reordered));
        }
        reply
    }

    /// The reply of `untrash_page`: the outcome of section 3.3 for the restored page, where it was in `.trash/`, and
    /// the subpages that came back with it.
    fn restore_reply(&self, info: &PageInfo, trash_path: &str, outcome: TrashOutcome) -> Value {
        if outcome.outcome != Outcome::Applied {
            let code = outcome.code.unwrap_or(RejectCode::Internal);
            let reason = outcome
                .reason
                .clone()
                .unwrap_or_else(|| refusal_reason(code).to_string());
            let f = Failure::new(code, &reason, outcome.message.clone().unwrap_or_default());
            return write_failure(&f, trash_path, None, Some(info));
        }
        let state = &self.vault.index().state;
        let page = state.pages.get(&info.id);
        let path = page.map_or_else(
            || outcome.paths.first().cloned().unwrap_or_default(),
            |meta| meta.path.clone(),
        );
        let mut subpages: Vec<(String, &String)> = tree::descendants_of(&state.pages, &info.id)
            .into_iter()
            .map(|meta| (meta.path.clone(), &meta.id))
            .collect();
        subpages.sort();
        let subpages: Vec<Value> = subpages
            .into_iter()
            .map(|(path, id)| json!({ "id": id, "path": path }))
            .collect();
        let mut out = WriteOutcome::rejected(&path, RejectCode::Internal, "");
        out.outcome = Outcome::Applied;
        out.code = None;
        out.message = None;
        out.revision = outcome.revisions.get(&info.id).cloned();
        out.warnings = outcome.warnings;
        let restored = PageInfo {
            title: page.map_or_else(
                || info.title.clone(),
                |meta| meta.display_title().to_string(),
            ),
            ..info.clone()
        };
        let mut reply = render_outcome(&out, Some(&restored), Extras::default());
        let persisted = page.is_some_and(|meta| meta.id_stored);
        let fields = reply.as_object_mut().expect("a write reply is an object");
        fields.insert("id_persisted".into(), json!(persisted));
        fields.insert("restored_from".into(), json!(trash_path));
        fields.insert("subpages".into(), Value::Array(subpages));
        reply
    }
}

/// A folder-only page has no file, so no revision to name: `move_page` and `rename_page` do not take it, as
/// `trash_page` does not.
fn folder_only_refusal(title: &str, folder_only: bool, verb: &str) -> Option<Failure> {
    folder_only.then(|| {
        Failure::invalid(
            "folder_only_page",
            format!("{title} is a folder with no file, so it has no revision to name; a person {verb}s it in the app"),
        )
        .with("argument", "page")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_core::ops::{Change, Snapshot, WriteRequest};
    use basa_vault::session::{OpenOptions, Vault};
    use std::path::{Path, PathBuf};

    fn open_vault(root: &Path, state: &Path) -> Vault {
        Vault::open(
            root,
            OpenOptions {
                state_root: Some(state.to_path_buf()),
            },
        )
        .unwrap()
    }

    /// A vault of two pages in a temporary directory, removed on drop.
    struct Fixture {
        dir: PathBuf,
    }

    impl Fixture {
        fn new(label: &str) -> Fixture {
            let dir =
                std::env::temp_dir().join(format!("basa-door-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("vault")).unwrap();
            std::fs::write(
                dir.join("vault/Archive.md"),
                "---\nid: archive\n---\nThe new parent.\n",
            )
            .unwrap();
            std::fs::write(dir.join("vault/Plan.md"), "---\nid: plan\n---\nShip it.\n").unwrap();
            Fixture { dir }
        }

        fn root(&self) -> PathBuf {
            self.dir.join("vault").canonicalize().unwrap()
        }

        fn vault(&self) -> Vault {
            open_vault(&self.root(), &self.dir.join("state"))
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Another process commits to the page after the door's early check and before the vault lock: the door sends the
    /// move with the revision it checked, and the vault refuses it under the lock with the reply `stale_base` gives for
    /// the page as it is then. A second session of the same vault stands for the other process.
    #[test]
    fn a_write_between_the_early_check_and_the_lock_is_answered_as_a_stale_base() {
        for on_conflict in ["copy", "reject"] {
            let fixture = Fixture::new(on_conflict);
            let mut door = Door {
                vault: fixture.vault(),
                writer: "agent".into(),
                hub: false,
                schema_granted: false,
            };
            let mut args = Map::new();
            args.insert("on_conflict".into(), json!(on_conflict));
            let base = door
                .vault
                .read_page(&PageRef::Id("plan".into()))
                .unwrap()
                .revision;
            let info = door.page_info_of("plan").unwrap();
            assert!(
                door.stale_base(&args, "plan", "Plan.md", Some(&base), Operation::Move)
                    .is_none(),
                "the early check passes at the revision the caller read"
            );

            let mut other = fixture.vault();
            let landed = other.write(WriteRequest {
                path: "Plan.md".into(),
                base: Some(base.clone()),
                change: Change::Replace {
                    bytes: b"---\nid: plan\n---\nChanged elsewhere.\n".to_vec(),
                },
                writer: "elsewhere".into(),
                resolves: vec![],
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            assert_eq!(landed.outcome, Outcome::Applied, "{landed:?}");
            let on_disk = std::fs::read(fixture.root().join("Plan.md")).unwrap();

            let reply = door.move_under_lock(
                &args,
                &info,
                "Plan.md",
                Some(&base),
                Some(&"archive".to_string()),
                None,
            );
            let current = basa_core::ops::revision_of(&on_disk);
            assert_eq!(reply["revision"], json!(current), "{reply}");
            assert_eq!(reply["moved_from"], Value::Null, "nothing moved: {reply}");
            if on_conflict == "reject" {
                assert_eq!(
                    (reply["outcome"].as_str(), reply["code"].as_str()),
                    (Some("rejected"), Some("conflict")),
                    "{reply}"
                );
                assert_eq!(reply["detail"]["why"], json!("stale_move"), "{reply}");
            } else {
                assert_eq!(reply["outcome"], json!("conflict"), "{reply}");
                assert_eq!(reply["detail"]["reason"], json!("stale_move"), "{reply}");
            }
            // exactly the reply the early check gives for the page at this moment
            let early = door.stale_base(&args, "plan", "Plan.md", Some(&base), Operation::Move);
            assert_eq!(Some(&reply), early.as_ref());
            assert_eq!(
                std::fs::read(fixture.root().join("Plan.md")).unwrap(),
                on_disk
            );
            assert!(!fixture.root().join("Archive/Plan.md").exists());
            assert_eq!(door.vault.index().state.pages["plan"].path, "Plan.md");
        }
    }

    #[test]
    fn a_move_at_the_current_revision_is_applied_through_the_locked_step() {
        let fixture = Fixture::new("applied");
        let mut door = Door {
            vault: fixture.vault(),
            writer: "agent".into(),
            hub: false,
            schema_granted: false,
        };
        let base = door
            .vault
            .read_page(&PageRef::Id("plan".into()))
            .unwrap()
            .revision;
        let info = door.page_info_of("plan").unwrap();
        let reply = door.move_under_lock(
            &Map::new(),
            &info,
            "Plan.md",
            Some(&base),
            Some(&"archive".to_string()),
            None,
        );
        assert_eq!(reply["outcome"], json!("applied"), "{reply}");
        assert_eq!(reply["moved_from"], json!("Plan.md"), "{reply}");
        assert!(
            fixture.root().join("Archive/Plan.md").exists()
                && !fixture.root().join("Plan.md").exists()
        );
    }

    /// Another process commits to the page after the door's early check and before the vault
    /// lock: the rename must refuse the stale base instead of renaming the newer page.
    #[test]
    fn a_write_between_the_early_check_and_the_lock_is_answered_as_a_stale_rename() {
        for on_conflict in ["copy", "reject"] {
            let fixture = Fixture::new(&format!("rename-{on_conflict}"));
            let mut door = Door {
                vault: fixture.vault(),
                writer: "agent".into(),
                hub: false,
                schema_granted: false,
            };
            let mut args = Map::new();
            args.insert("on_conflict".into(), json!(on_conflict));
            let base = door
                .vault
                .read_page(&PageRef::Id("plan".into()))
                .unwrap()
                .revision;
            let info = door.page_info_of("plan").unwrap();
            assert!(
                door.stale_base(&args, "plan", "Plan.md", Some(&base), Operation::Rename)
                    .is_none(),
                "the early check passes at the revision the caller read"
            );

            let mut other = fixture.vault();
            let landed = other.write(WriteRequest {
                path: "Plan.md".into(),
                base: Some(base.clone()),
                change: Change::Replace {
                    bytes: b"---\nid: plan\n---\nChanged elsewhere.\n".to_vec(),
                },
                writer: "elsewhere".into(),
                resolves: vec![],
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            assert_eq!(landed.outcome, Outcome::Applied, "{landed:?}");
            let on_disk = std::fs::read(fixture.root().join("Plan.md")).unwrap();

            let reply = door.rename_under_lock(&args, &info, "Plan.md", Some(&base), "Renamed");
            let current = basa_core::ops::revision_of(&on_disk);
            assert_eq!(reply["revision"], json!(current), "{reply}");
            assert_eq!(
                reply["renamed_from"],
                Value::Null,
                "nothing renamed: {reply}"
            );
            if on_conflict == "reject" {
                assert_eq!(
                    (reply["outcome"].as_str(), reply["code"].as_str()),
                    (Some("rejected"), Some("conflict")),
                    "{reply}"
                );
                assert_eq!(reply["detail"]["why"], json!("stale_rename"), "{reply}");
            } else {
                assert_eq!(reply["outcome"], json!("conflict"), "{reply}");
                assert_eq!(reply["detail"]["reason"], json!("stale_rename"), "{reply}");
            }
            let early = door.stale_base(&args, "plan", "Plan.md", Some(&base), Operation::Rename);
            assert_eq!(Some(&reply), early.as_ref());
            assert_eq!(
                std::fs::read(fixture.root().join("Plan.md")).unwrap(),
                on_disk
            );
            assert!(!fixture.root().join("Renamed.md").exists());
            assert_eq!(door.vault.index().state.pages["plan"].path, "Plan.md");
        }
    }
}
