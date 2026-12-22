//! The Inbox's read state, shared between devices through the hub (`basa_sync::inbox`).
//!
//! The device's copy is `<state>/inbox-state.json`. The shell never sends a whole state: it names the changes it acts
//! on (`inbox_mark`), and the core merges that into the file under its own lock, after any network reply. The exchange
//! with the hub (`inbox_sync`) is not part of a sync cycle: a hold does not stop it and a failure of it is not a failed
//! cycle.

use std::collections::HashMap;
use std::sync::Arc;

use basa_sync::HttpTransport;
use basa_sync::inbox::{Action, InboxError, Refusal};
use basa_vault::journal::unix_ms;

use crate::hub_sync;
use crate::{Shared, VaultError, versions};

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

    use basa_vault::session::OpenOptions;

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
