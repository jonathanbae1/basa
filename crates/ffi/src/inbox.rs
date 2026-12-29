//! The Inbox's read state, shared between devices through the hub (`basa_sync::inbox`), and the review feed that lists
//! agent changes and the assistant's actions together.
//!
//! The device's copy of the state is `<state>/inbox-state.json`. The shell never sends a whole state: it names the
//! changes it acts on (`inbox_mark`, `review_mark`), and the core merges that into the file under its own lock, after
//! any network reply. The exchange with the hub (`inbox_sync`) is not part of a sync cycle: a hold does not stop it and
//! a failure of it is not a failed cycle. A change is keyed `<page id>@<revision>`; an action's own marks stay in its
//! local record, so no action ever invents a revision or reaches the hub.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use basa_sync::HttpTransport;
use basa_sync::inbox::{Action, Entry, InboxError, Refusal};
use basa_vault::assistant::{
    ASSISTANT_WRITER, Action as EditAction, AssistantError, Edit, EditState, Origin, UnreadableEdit,
};
use basa_vault::journal::unix_ms;
use basa_vault::session::Vault;
use basa_vault::versions::AgentChange;

use crate::assistant::edit_out;
use crate::hub_sync;
use crate::{
    FfiAgentChange, FfiAssistantEdit, FfiAssistantEditState, FfiAssistantOperation,
    FfiAssistantOrigin, FfiChangeOrigin, FfiPageDiff, Shared, VaultError, VaultHandle, convert,
    lock, versions,
};

/// What the person last did with a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiInboxState {
    Read,
    Unread,
    /// Cleared from the Inbox: hidden, and counted as read.
    Cleared,
}

/// A change the person has acted on. `key` is `<page id>@<revision>`; `change_ms` is when the change was made, which
/// decides when the entry is forgotten (30 days later).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiInboxEntry {
    pub key: String,
    pub state: FfiInboxState,
    pub change_ms: u64,
}

fn action_of(state: FfiInboxState) -> Action {
    match state {
        FfiInboxState::Read => Action::Read,
        FfiInboxState::Unread => Action::Unread,
        FfiInboxState::Cleared => Action::Cleared,
    }
}

fn state_of(action: Action) -> FfiInboxState {
    match action {
        Action::Read => FfiInboxState::Read,
        Action::Unread => FfiInboxState::Unread,
        Action::Cleared => FfiInboxState::Cleared,
    }
}

fn error_of(error: InboxError) -> VaultError {
    match error {
        InboxError::Refused(Refusal::Invalid(message)) => VaultError::InvalidArgument {
            name: "keys".to_owned(),
            message,
        },
        InboxError::Refused(Refusal::TooMany) => VaultError::WriteRefused {
            message: error.to_string(),
        },
        InboxError::Io(message) => VaultError::Io {
            path: basa_sync::inbox::FILE.to_owned(),
            message,
        },
        InboxError::Transport(failure) => VaultError::Io {
            path: "/v1/inbox".to_owned(),
            message: failure.to_string(),
        },
    }
}

pub(crate) fn state(shared: &Shared) -> Result<Vec<FfiInboxEntry>, VaultError> {
    let inbox = shared.inbox.load(unix_ms()).map_err(error_of)?;
    Ok(inbox
        .entries
        .into_iter()
        .map(|(key, entry)| FfiInboxEntry {
            key,
            state: state_of(entry.s),
            change_ms: entry.ms,
        })
        .collect())
}

/// `state` for each of `keys`. A key whose change the journal lists is dated with the change; any other with now.
pub(crate) fn mark(
    shared: &Arc<Shared>,
    keys: Vec<String>,
    state: FfiInboxState,
) -> Result<(), VaultError> {
    let now = unix_ms();
    let times: HashMap<String, u64> = versions::agent_changes(shared, 0)?
        .into_iter()
        .filter_map(|change| {
            Some((
                format!("{}@{}", change.page_id, change.new_revision?),
                change.t_ms,
            ))
        })
        .collect();
    let changes: Vec<(String, u64)> = keys
        .into_iter()
        .map(|key| {
            let ms = times.get(&key).copied().unwrap_or(now);
            (key, ms)
        })
        .collect();
    shared
        .inbox
        .act(&changes, action_of(state), now)
        .map_err(error_of)
}

// ---------------------------------------------------------------- the review feed

/// What one row of the feed is; use it as the row's identity.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum FfiReviewId {
    /// An agent's change from the journal, `<page id>@<new revision>`.
    JournalChange { key: String },
    /// An assistant action, the id of its `FfiAssistantEdit`.
    AssistantAction { id: String },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiReviewItem {
    pub id: FfiReviewId,
    pub t_ms: u64,
    /// `None` for personal tasks and for a page not made yet.
    pub page_id: Option<String>,
    pub title: String,
    /// The page's path when the change was made; for an action, its path now.
    pub path: Option<String>,
    pub writer: String,
    pub mark: FfiInboxState,
    /// For a journal row.
    pub change: Option<FfiAgentChange>,
    /// For an action row.
    pub action: Option<FfiReviewAction>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiReviewAction {
    pub edit_id: String,
    pub operation: FfiAssistantOperation,
    pub origin: FfiAssistantOrigin,
    pub state: FfiAssistantEditState,
    pub summary: String,
    pub destination: Option<String>,
    pub creates_page: bool,
    pub warnings: Vec<String>,
    /// Accepting or undoing was interrupted and could not be verified.
    pub needs_attention: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FfiReviewDetail {
    JournalChange {
        change: FfiAgentChange,
        diff: FfiPageDiff,
    },
    AssistantAction {
        edit: FfiAssistantEdit,
    },
}

/// One item of `review_mark`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiReviewMarkResult {
    pub id: FfiReviewId,
    /// What to pass to `review_mark` to put it back.
    pub previous: FfiInboxState,
    pub error: Option<String>,
}

pub(crate) fn operation_of(edit: &Edit) -> FfiAssistantOperation {
    match &edit.action {
        Some(EditAction::PersonalTask) => FfiAssistantOperation::PersonalTask,
        Some(EditAction::Properties { .. }) => FfiAssistantOperation::Properties,
        Some(EditAction::Rename { .. }) => FfiAssistantOperation::Rename,
        Some(EditAction::Move { .. }) => FfiAssistantOperation::Move,
        Some(EditAction::Trash { .. }) => FfiAssistantOperation::Trash,
        None if edit.creates.is_some() => FfiAssistantOperation::Create,
        None => FfiAssistantOperation::Text,
    }
}

/// An interrupted action keeps the state it came from; its `problem` says why.
pub(crate) fn edit_state_of(state: EditState) -> FfiAssistantEditState {
    match state {
        EditState::Proposed | EditState::Applying => FfiAssistantEditState::Proposed,
        EditState::Applied | EditState::Undoing => FfiAssistantEditState::Applied,
        EditState::Undone => FfiAssistantEditState::Undone,
    }
}

fn assistant_error(error: AssistantError) -> VaultError {
    match error {
        AssistantError::Vault(error) => convert::page_error(error, ""),
        AssistantError::EditNotFound(_) => VaultError::InvalidArgument {
            name: "id".to_owned(),
            message: error.to_string(),
        },
        AssistantError::Stale(message) | AssistantError::Refused(message) => {
            VaultError::WriteRefused { message }
        }
    }
}

fn change_key(change: &AgentChange) -> Option<String> {
    Some(format!("{}@{}", change.page_id, change.new.as_ref()?))
}

/// The action a journal change belongs to: by the tag on its line, else, for a record made before there were tags, by
/// the one edit that names exactly that revision of that page.
fn owner<'a>(edits: &'a [Edit], change: &AgentChange) -> Option<&'a str> {
    if let Some(tag) = &change.action {
        let id = tag.rsplit_once(':').map_or(tag.as_str(), |(id, _)| id);
        return edits
            .iter()
            .find(|edit| edit.id == id)
            .map(|edit| edit.id.as_str());
    }
    if change.writer != ASSISTANT_WRITER {
        return None;
    }
    let mut made = edits.iter().filter(|edit| {
        edit.version < 2
            && matches!(edit.state, EditState::Applied | EditState::Undone)
            && matches!(edit.action, None | Some(EditAction::Properties { .. }))
            && edit.page_id == change.page_id
            && edit.new_revision == change.new
    });
    match (made.next(), made.next()) {
        (Some(edit), None) => Some(&edit.id),
        _ => None,
    }
}

/// The shared state of the row's keys wins, so that another device can read what this one cleared; among several keys
/// an un-read, then a clear. An action with no shared mark has its own record's.
fn mark_of(
    keys: &[String],
    entries: &BTreeMap<String, Entry>,
    seen: bool,
    cleared: bool,
) -> FfiInboxState {
    let shared = || keys.iter().filter_map(|key| entries.get(key).map(|e| e.s));
    if shared().next().is_some() {
        if shared().any(|state| state == Action::Unread) {
            FfiInboxState::Unread
        } else if shared().any(|state| state == Action::Cleared) {
            FfiInboxState::Cleared
        } else {
            FfiInboxState::Read
        }
    } else if cleared {
        FfiInboxState::Cleared
    } else if seen {
        FfiInboxState::Read
    } else {
        FfiInboxState::Unread
    }
}

/// `assistant_dismiss`: the vault declines or clears the edit, and a cleared one is cleared in the shared state of its
/// journal keys too.
pub(crate) fn dismiss(shared: &Shared, edit_id: &str) -> Result<(), AssistantError> {
    let mut vault = lock(&shared.vault);
    vault.dismiss_edit(edit_id)?;
    let now = unix_ms();
    let keys: Vec<(String, u64)> = vault
        .agent_changes(0)?
        .iter()
        .filter(|change| {
            change
                .action
                .as_deref()
                .and_then(|tag| tag.rsplit_once(':'))
                .is_some_and(|(id, _)| id == edit_id)
        })
        .filter_map(|change| Some((change_key(change)?, change.t_ms)))
        .collect();
    // A declined proposal wrote nothing and has no key.
    if keys.is_empty() {
        return Ok(());
    }
    shared
        .inbox
        .act(&keys, Action::Cleared, now)
        .map_err(|error| AssistantError::Refused(error_of(error).to_string()))
}

fn action_row(vault: &Vault, edit: &Edit) -> (FfiReviewItem, bool) {
    let has_page = edit.action != Some(EditAction::PersonalTask)
        && (edit.creates.is_none() || edit.state != EditState::Proposed);
    let page = has_page
        .then(|| vault.index().state.pages.get(&edit.page_id))
        .flatten();
    let interrupted = matches!(edit.state, EditState::Applying | EditState::Undoing);
    let open = interrupted || edit.attention.is_some() || edit.state == EditState::Proposed;
    let item = FfiReviewItem {
        id: FfiReviewId::AssistantAction {
            id: edit.id.clone(),
        },
        t_ms: edit.updated_ms.max(edit.t_ms),
        page_id: has_page.then(|| edit.page_id.clone()),
        title: page.map_or_else(
            || edit.title.clone(),
            |page| page.display_title().to_owned(),
        ),
        path: page.map(|page| page.path.clone()),
        writer: ASSISTANT_WRITER.to_owned(),
        mark: FfiInboxState::Unread,
        change: None,
        action: Some(FfiReviewAction {
            edit_id: edit.id.clone(),
            operation: operation_of(edit),
            origin: match edit.origin {
                Origin::Conversation => FfiAssistantOrigin::Conversation,
                Origin::Upkeep => FfiAssistantOrigin::Upkeep,
            },
            state: edit_state_of(edit.state),
            summary: edit.summary.clone(),
            destination: edit.destination.clone(),
            creates_page: edit.creates.is_some(),
            warnings: edit.warnings.clone(),
            needs_attention: interrupted || edit.attention.is_some(),
        }),
    };
    (item, open)
}

/// The rows since `since_ms`, newest first, each with the shared keys its mark covers.
fn collect(
    vault: &Vault,
    since_ms: u64,
    entries: &BTreeMap<String, Entry>,
) -> Result<Vec<(FfiReviewItem, Vec<String>)>, VaultError> {
    let (edits, unreadable) = vault.assistant_records().map_err(assistant_error)?;
    let changes = vault
        .agent_changes(0)
        .map_err(|error| convert::page_error(error, ""))?;
    let pages = &vault.index().state.pages;
    let mut owned: HashMap<&str, Vec<String>> = HashMap::new();
    let mut rows = Vec::new();
    for change in changes {
        let Some(key) = change_key(&change) else {
            continue;
        };
        if let Some(edit) = owner(&edits, &change) {
            owned.entry(edit).or_default().push(key);
        } else if change.t_ms >= since_ms {
            let change = versions::agent_change_record(pages, change);
            let keys = vec![key.clone()];
            let item = FfiReviewItem {
                id: FfiReviewId::JournalChange { key },
                t_ms: change.t_ms,
                page_id: Some(change.page_id.clone()),
                title: change.title.clone(),
                path: Some(change.path.clone()),
                writer: change.writer.clone(),
                mark: mark_of(&keys, entries, false, false),
                change: Some(change),
                action: None,
            };
            rows.push((item, keys));
        }
    }
    for edit in &edits {
        let (mut item, open) = action_row(vault, edit);
        if !open && item.t_ms < since_ms {
            continue;
        }
        let keys = owned.remove(edit.id.as_str()).unwrap_or_default();
        item.mark = mark_of(&keys, entries, edit.seen, edit.cleared);
        rows.push((item, keys));
    }
    rows.extend(
        unreadable
            .into_iter()
            .map(|bad| (unreadable_row(bad), Vec::new())),
    );
    rows.sort_by(|(a, _), (b, _)| {
        b.t_ms
            .cmp(&a.t_ms)
            .then_with(|| order_of(a).cmp(order_of(b)))
    });
    Ok(rows)
}

/// A damaged record is listed whatever its age, so that it can be seen and cleared.
fn unreadable_row(bad: UnreadableEdit) -> FfiReviewItem {
    FfiReviewItem {
        id: FfiReviewId::AssistantAction { id: bad.id.clone() },
        t_ms: bad.t_ms,
        page_id: None,
        title: "Unreadable assistant record".to_owned(),
        path: None,
        writer: ASSISTANT_WRITER.to_owned(),
        mark: FfiInboxState::Unread,
        change: None,
        action: Some(FfiReviewAction {
            edit_id: bad.id,
            operation: FfiAssistantOperation::Text,
            origin: FfiAssistantOrigin::Conversation,
            state: FfiAssistantEditState::Proposed,
            summary: bad.reason,
            destination: None,
            creates_page: false,
            warnings: Vec::new(),
            needs_attention: true,
        }),
    }
}

fn order_of(item: &FfiReviewItem) -> &str {
    match &item.id {
        FfiReviewId::JournalChange { key } => key,
        FfiReviewId::AssistantAction { id } => id,
    }
}

fn entries(shared: &Shared) -> Result<BTreeMap<String, Entry>, VaultError> {
    Ok(shared.inbox.load(unix_ms()).map_err(error_of)?.entries)
}

fn feed(shared: &Arc<Shared>, since_ms: u64) -> Result<Vec<FfiReviewItem>, VaultError> {
    let mut vault = lock(&shared.vault);
    let changed = vault.reconcile_actions().map_err(assistant_error)?;
    if !changed.is_empty() {
        shared.publish(
            &vault,
            changed,
            Vec::new(),
            Vec::new(),
            FfiChangeOrigin::Coordinated,
        );
    }
    let entries = entries(shared)?;
    Ok(collect(&vault, since_ms, &entries)?
        .into_iter()
        .map(|(item, _)| item)
        .collect())
}

fn detail(shared: &Arc<Shared>, id: FfiReviewId) -> Result<FfiReviewDetail, VaultError> {
    let vault = lock(&shared.vault);
    match id {
        FfiReviewId::AssistantAction { id } => {
            let edit = vault.assistant_edit(&id).map_err(assistant_error)?;
            let edit = edit_out(&vault, edit).map_err(|error| VaultError::Internal {
                message: error.to_string(),
            })?;
            Ok(FfiReviewDetail::AssistantAction { edit })
        }
        FfiReviewId::JournalChange { key } => {
            let change = vault
                .agent_changes(0)
                .map_err(|error| convert::page_error(error, ""))?
                .into_iter()
                .find(|change| change_key(change).as_deref() == Some(key.as_str()))
                .ok_or_else(|| VaultError::InvalidArgument {
                    name: "id".to_owned(),
                    message: "this change is no longer listed".to_owned(),
                })?;
            // Return the exact revision pair behind this diff even if the feed
            // changes while the client is loading its detail.
            let change = versions::agent_change_record(&vault.index().state.pages, change);
            drop(vault);
            let diff = versions::page_diff(
                shared,
                change.page_id.clone(),
                change.old_revision.clone(),
                change.new_revision.clone(),
            )?;
            Ok(FfiReviewDetail::JournalChange { change, diff })
        }
    }
}

fn review_mark(
    shared: &Arc<Shared>,
    ids: Vec<FfiReviewId>,
    state: FfiInboxState,
) -> Result<Vec<FfiReviewMarkResult>, VaultError> {
    let mut vault = lock(&shared.vault);
    let now = unix_ms();
    let entries = entries(shared)?;
    let rows = collect(&vault, 0, &entries)?;
    let by_id: HashMap<&FfiReviewId, &(FfiReviewItem, Vec<String>)> =
        rows.iter().map(|row| (&row.0.id, row)).collect();
    let seen = state != FfiInboxState::Unread;
    let cleared = state == FfiInboxState::Cleared;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        let row = by_id.get(&id);
        let previous = match (row, &id) {
            (Some((item, _)), _) => item.mark,
            (None, FfiReviewId::JournalChange { key }) => {
                mark_of(std::slice::from_ref(key), &entries, false, false)
            }
            (None, FfiReviewId::AssistantAction { .. }) => FfiInboxState::Unread,
        };
        let keys: Result<Vec<(String, u64)>, String> = match &id {
            // A change that was folded into an action or has left the journal is still a valid key.
            FfiReviewId::JournalChange { key } => {
                Ok(vec![(key.clone(), row.map_or(now, |(item, _)| item.t_ms))])
            }
            FfiReviewId::AssistantAction { id } => vault
                .mark_edit_review(id, seen, cleared)
                .map_err(|error| error.to_string())
                .map(|()| {
                    row.map_or_else(Vec::new, |(item, keys)| {
                        keys.iter().map(|key| (key.clone(), item.t_ms)).collect()
                    })
                }),
        };
        let error = keys
            .and_then(|keys| {
                if keys.is_empty() {
                    return Ok(());
                }
                shared
                    .inbox
                    .act(&keys, action_of(state), now)
                    .map_err(|error| error_of(error).to_string())
            })
            .err();
        results.push(FfiReviewMarkResult {
            id,
            previous,
            error,
        });
    }
    Ok(results)
}

#[uniffi::export]
impl VaultHandle {
    /// Agent changes and assistant actions since `since_ms`, newest first. A proposal and an interrupted action are
    /// listed whatever their age; 0 gives the whole history.
    pub fn review_feed(&self, since_ms: u64) -> Result<Vec<FfiReviewItem>, VaultError> {
        feed(&self.shared, since_ms)
    }

    /// The diff of one row; for an action also its problem and side effects.
    pub fn review_detail(&self, id: FfiReviewId) -> Result<FfiReviewDetail, VaultError> {
        detail(&self.shared, id)
    }

    /// Marks rows read, unread or cleared, one result for each. Clearing never drops an action's record or undo.
    pub fn review_mark(
        &self,
        ids: Vec<FfiReviewId>,
        state: FfiInboxState,
    ) -> Result<Vec<FfiReviewMarkResult>, VaultError> {
        review_mark(&self.shared, ids, state)
    }
}

pub(crate) fn import(shared: &Shared, entries: Vec<FfiInboxEntry>) -> Result<bool, VaultError> {
    let entries: Vec<(String, Action, u64)> = entries
        .into_iter()
        .map(|entry| (entry.key, action_of(entry.state), entry.change_ms))
        .collect();
    shared.inbox.import(&entries, unix_ms()).map_err(error_of)
}

/// One exchange with the hub named in `hub.json`; whether an entry of the device's state changed.
pub(crate) fn sync(
    shared: &Shared,
    token: &str,
    expected_url: Option<&str>,
) -> Result<bool, VaultError> {
    let config = hub_sync::checked_config(shared, token, expected_url)?;
    let transport =
        HttpTransport::new(&config.url, token).map_err(|message| VaultError::InvalidArgument {
            name: "hub_url".to_owned(),
            message,
        })?;
    shared.inbox.sync(&transport, unix_ms()).map_err(error_of)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use basa_vault::assistant::Source;
    use basa_vault::session::{OpenOptions, PageRef};

    use super::*;
    use crate::VaultHandle;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn open() -> (Arc<VaultHandle>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-inbox-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("vault")).unwrap();
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        (handle, root)
    }

    fn key(digit: char) -> String {
        format!("page-1@{}", digit.to_string().repeat(64))
    }

    #[test]
    fn marks_accumulate_and_the_last_action_on_a_key_stands() {
        let (handle, root) = open();
        assert!(handle.inbox_state().unwrap().is_empty());
        handle
            .inbox_mark(vec![key('a'), key('b')], FfiInboxState::Read)
            .unwrap();
        handle
            .inbox_mark(vec![key('b')], FfiInboxState::Cleared)
            .unwrap();
        handle
            .inbox_mark(vec![key('a')], FfiInboxState::Unread)
            .unwrap();
        let state: Vec<(String, FfiInboxState)> = handle
            .inbox_state()
            .unwrap()
            .into_iter()
            .map(|entry| (entry.key, entry.state))
            .collect();
        assert_eq!(
            state,
            vec![
                (key('a'), FfiInboxState::Unread),
                (key('b'), FfiInboxState::Cleared)
            ]
        );
        // the state is in the vault's state directory, outside the vault
        let stored = fs::read_dir(root.join("state/vaults"))
            .unwrap()
            .any(|dir| dir.unwrap().path().join("inbox-state.json").is_file());
        assert!(stored);
        assert!(!root.join("vault/inbox-state.json").exists());
        // a key of another shape is refused whole
        let refused = handle.inbox_mark(vec![key('c'), "removed-1".into()], FfiInboxState::Read);
        assert!(
            matches!(refused, Err(VaultError::InvalidArgument { .. })),
            "{refused:?}"
        );
        assert_eq!(handle.inbox_state().unwrap().len(), 2);
        drop(handle);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_import_happens_once_and_a_later_open_keeps_the_state() {
        let (handle, root) = open();
        let entry = FfiInboxEntry {
            key: key('a'),
            state: FfiInboxState::Read,
            change_ms: unix_ms(),
        };
        assert!(handle.inbox_import(vec![entry.clone()]).unwrap());
        assert!(!handle.inbox_import(vec![]).unwrap());
        assert_eq!(handle.inbox_state().unwrap(), vec![entry]);
        drop(handle);
        let reopened = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        assert_eq!(reopened.inbox_state().unwrap().len(), 1);
        drop(reopened);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn one_mark_covers_edits_tasks_and_trash_and_the_synced_mark_wins() {
        let (handle, root) = open();
        fs::write(root.join("vault/Note.md"), "old\n").unwrap();
        fs::write(root.join("vault/Soup.md"), "soup\n").unwrap();
        {
            let mut vault = lock(&handle.shared.vault);
            vault.refresh(&[], &[]);
            let source = || Source {
                origin: Origin::Conversation,
                model: "test".into(),
                summary: "Change".into(),
                turn: None,
            };
            let note = vault.resolve(&PageRef::Path("Note.md".into())).unwrap();
            let (before, _) = vault.assistant_read(&note).unwrap();
            let after = before.replace("old", "new");
            let text = vault
                .propose_change(&note, before, after, source())
                .unwrap();
            let task = vault
                .propose_task(None, &serde_json::json!({"title": "Call"}), source())
                .unwrap();
            let soup = vault.resolve(&PageRef::Path("Soup.md".into())).unwrap();
            let trash = vault
                .propose_trash(&soup, "soup\n", &|_| true, source())
                .unwrap();
            for edit in [&text, &task, &trash] {
                vault.apply_edit(&edit.id, false).unwrap();
            }
        }
        let feed = handle.review_feed(0).unwrap();
        // one row each: the text edit's journal revision is folded into its action
        assert_eq!(feed.len(), 3, "{feed:?}");
        assert!(
            feed.iter()
                .all(|row| row.action.is_some() && row.mark == FfiInboxState::Unread)
        );
        let ids: Vec<FfiReviewId> = feed.iter().map(|row| row.id.clone()).collect();
        let marked = handle.review_mark(ids, FfiInboxState::Cleared).unwrap();
        assert!(
            marked
                .iter()
                .all(|item| item.error.is_none() && item.previous == FfiInboxState::Unread)
        );
        drop(handle);
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        let marks = |handle: &VaultHandle| {
            let mut marks: Vec<(FfiAssistantOperation, FfiInboxState)> = handle
                .review_feed(0)
                .unwrap()
                .into_iter()
                .map(|row| (row.action.unwrap().operation, row.mark))
                .collect();
            marks.sort_by_key(|(operation, _)| *operation as u8);
            marks
        };
        assert!(
            marks(&handle)
                .iter()
                .all(|(_, mark)| *mark == FfiInboxState::Cleared)
        );
        // only the text edit has a journal key; another device reading it brings that row back as read
        let keys: Vec<String> = handle
            .inbox_state()
            .unwrap()
            .into_iter()
            .map(|entry| entry.key)
            .collect();
        assert_eq!(keys.len(), 1);
        handle.inbox_mark(keys, FfiInboxState::Read).unwrap();
        for (operation, mark) in marks(&handle) {
            let expected = if operation == FfiAssistantOperation::Text {
                FfiInboxState::Read
            } else {
                FfiInboxState::Cleared
            };
            assert_eq!(mark, expected, "{operation:?}");
        }
        drop(handle);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_exchange_needs_a_hub_and_a_token() {
        let (handle, root) = open();
        let no_hub = handle.inbox_sync("token".into());
        assert!(
            matches!(no_hub, Err(VaultError::InvalidArgument { ref name, .. }) if name == "hub_url"),
            "{no_hub:?}"
        );
        handle
            .sync_configure("http://127.0.0.1:9".into(), "desk".into())
            .unwrap();
        let no_token = handle.inbox_sync(" ".into());
        assert!(
            matches!(no_token, Err(VaultError::InvalidArgument { ref name, .. }) if name == "token"),
            "{no_token:?}"
        );
        let moved = handle.inbox_sync_for("http://127.0.0.1:10".into(), "token".into());
        assert!(
            matches!(moved, Err(VaultError::InvalidArgument { ref name, .. }) if name == "hub_url"),
            "{moved:?}"
        );
        // nothing listens on the stored address: an error, and no state is made up
        let unreachable = handle.inbox_sync("token".into());
        assert!(
            matches!(unreachable, Err(VaultError::Io { .. })),
            "{unreachable:?}"
        );
        assert!(handle.inbox_state().unwrap().is_empty());
        drop(handle);
        let _ = fs::remove_dir_all(root);
    }
}
