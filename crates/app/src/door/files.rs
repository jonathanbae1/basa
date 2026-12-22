//! The vault's files that are not pages: list them, read one's text, and store a text attachment.

use super::Door;
use super::args::{arg_int, arg_str, check_input_size};
use super::replies::{Failure, vault_failure};
use super::table::{OFFSET_DEFAULT, PAGE_LIMIT_DEFAULT};
use basa_core::envelope::MAX_INPUT_BYTES;
use basa_core::ops::{RejectCode, revision_of};
use basa_core::vault_paths::basename;
use basa_vault::files::{is_listed_file, list_files};
use basa_vault::session::VaultError;
use basa_vault::{paths, read};
use serde_json::{Map, Value, json};

/// The folder of My tasks, whose files the personal task tools read and write.
const PERSONAL_TASKS: &str = "basa tasks/";

/// Whether the file tools show a file at `path`: one the app's Files screen lists that is not a personal task.
fn is_shown(path: &str) -> bool {
    is_listed_file(path) && !path.to_lowercase().starts_with(PERSONAL_TASKS)
}

impl Door {
    /// The files are read on a device only: an agent's hub token reaches pages, and the hub's file routes take
    /// device tokens.
    fn device_files(&self) -> Result<(), Failure> {
        if self.hub {
            return Err(Failure::invalid(
                "local_only",
                "list and read attachments on a device that has the workspace",
            ));
        }
        Ok(())
    }

    pub(super) fn list_files(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        self.device_files()?;
        let mut files = list_files(self.vault.root())
            .map_err(|e| Failure::new(RejectCode::Io, "io", e.to_string()))?;
        files.retain(|file| is_shown(&file.path));
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        let links = self.vault.file_links();
        let pages = &self.vault.index().state.pages;
        let listed: Vec<Value> = files
            .iter()
            .skip(offset)
            .take(limit)
            .map(|file| {
                let linked_from: Vec<Value> = links
                    .get(&file.path)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| pages.get(id))
                    .map(|page| json!({ "id": page.id, "path": page.path, "title": page.display_title() }))
                    .collect();
                json!({
                    "path": file.path,
                    "size": file.size,
                    "modified_ms": file.modified_ms,
                    "linked_from": linked_from,
                })
            })
            .collect();
        Ok(json!({ "total": files.len(), "files": listed }))
    }

    pub(super) fn read_file(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        self.device_files()?;
        let path = arg_str(m, "path").unwrap_or_default();
        if !is_shown(path) {
            return Err(Failure::bad_argument(
                "path",
                "path must be a file list_files shows; pages are read with read_page and My tasks with list_personal_tasks",
            ));
        }
        let too_large = |size: u64| {
            Failure::new(
                RejectCode::OverLimit,
                "file_too_large",
                format!("{path} is {size} bytes; read_file returns at most {MAX_INPUT_BYTES}"),
            )
            .with("limit_bytes", MAX_INPUT_BYTES)
            .with("actual_bytes", size)
        };
        let bytes = read::read_file(self.vault.root(), path).map_err(|error| match error {
            paths::Error::TooLarge { size, .. } => too_large(size),
            paths::Error::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
                Failure::new(RejectCode::NotFound, "file", format!("no file at {path}"))
                    .with("argument", "path")
                    .with("value", path)
            }
            paths::Error::Io { .. } => Failure::new(RejectCode::Io, "io", error.to_string()),
            _ => Failure::bad_argument("path", error.to_string()),
        })?;
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(too_large(bytes.len() as u64));
        }
        let (size, revision) = (bytes.len(), revision_of(&bytes));
        let content = String::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0'));
        Ok(json!({
            "path": path,
            "name": basename(path),
            "size": size,
            "revision": revision,
            "binary": content.is_none(),
            "content": content,
        }))
    }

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
            Failure::bad_argument(
                "name",
                format!("the workspace cannot store {name:?}: {source}"),
            )
        }
        VaultError::Io { source, .. } if source.kind() == std::io::ErrorKind::TimedOut => {
            Failure::new(
                RejectCode::LockTimeout,
                "vault_lock",
                format!(
                    "another writer held the workspace's lock; nothing was stored, try again ({source})"
                ),
            )
        }
        _ => vault_failure(error, "name", name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::Call;

    /// An agent's hub token reaches pages. Files, My tasks and a device's sync state stay on the device.
    #[test]
    fn the_hub_refuses_the_tools_that_only_a_device_answers() {
        let dir =
            std::env::temp_dir().join(format!("basa-door-device-only-{}", std::process::id()));
        let vault = dir.join("vault");
        std::fs::create_dir_all(vault.join("attachments")).unwrap();
        std::fs::write(vault.join("attachments/a.txt"), "text").unwrap();
        let options = basa_vault::session::OpenOptions {
            state_root: Some(dir.join("state")),
        };
        let mut door = Door {
            vault: basa_vault::session::Vault::open(&vault, options).unwrap(),
            writer: "agent".into(),
            hub: true,
            schema_granted: false,
        };
        for (tool, args, reason) in [
            ("list_files", json!({}), "local_only"),
            (
                "read_file",
                json!({ "path": "attachments/a.txt" }),
                "local_only",
            ),
            (
                "create_personal_task",
                json!({ "title": "x" }),
                "local_only",
            ),
            (
                "update_personal_task",
                json!({ "id": "x", "base_revision": "a".repeat(64), "done": true }),
                "local_only",
            ),
            ("sync_status", json!({}), "not_supported"),
        ] {
            let reply = door.call(Call::Http, tool, &args);
            assert_eq!(reply["detail"]["reason"], reason, "{tool}: {reply}");
        }
        assert!(!vault.join("Basa Tasks").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
