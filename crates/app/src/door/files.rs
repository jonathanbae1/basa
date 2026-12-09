//! Store a text attachment and report its saved name, size and revision.

use super::Door;
use super::args::{arg_str, check_input_size};
use super::replies::{Failure, vault_failure};
use basa_core::ops::{RejectCode, revision_of};
use basa_vault::session::VaultError;
use serde_json::{Map, Value, json};

impl Door {
    /// Stores `content` as a new file under `attachments/` (an agent's HTML dashboards, for one). A taken name gets
    /// a number, as the app's attachments do; the reply names what was stored. The write is journaled under the
    /// writer, so the hub's commit and a device's adopt name it; the Inbox lists pages only, so the agent's edit of
    /// the page that links the file is what the person sees and can revert there.
    pub(super) fn add_attachment(&mut self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let name = arg_str(m, "name").unwrap_or_default().trim();
        let content = arg_str(m, "content").unwrap_or_default();
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
            return Err(Failure::bad_argument(
                "name",
                "name must be a file name with no folder and no leading dot, like dashboard.html",
            ));
        }
        // a page's name (`.md`, `.canvas`) is refused by the vault, on the name it would store (section 4.18)
        if content.is_empty() {
            return Err(Failure::bad_argument(
                "content",
                "content must not be empty",
            ));
        }
        check_input_size(content, "content")?;
        let stored = self
            .vault
            .store_attachment(name, content.as_bytes(), &self.writer)
            .map_err(|error| attachment_failure(&error, name))?;
        Ok(json!({
            "path": stored.id,
            "name": stored.name,
            "size": stored.size,
            "revision": revision_of(content.as_bytes()),
        }))
    }
}

/// A `Failure` for an attachment the vault did not store: a name it cannot use is the argument's fault, a lock it
/// could not take is `lock_timeout`, anything else is the vault's own error.
fn attachment_failure(error: &VaultError, name: &str) -> Failure {
    match error {
        VaultError::Io { source, .. } if source.kind() == std::io::ErrorKind::InvalidInput => {
            Failure::bad_argument("name", format!("the vault cannot store {name:?}: {source}"))
        }
        VaultError::Io { source, .. } if source.kind() == std::io::ErrorKind::TimedOut => {
            Failure::new(
                RejectCode::LockTimeout,
                "vault_lock",
                format!(
                    "another writer held the vault's lock; nothing was stored, try again ({source})"
                ),
            )
        }
        _ => vault_failure(error, "name", name),
    }
}
