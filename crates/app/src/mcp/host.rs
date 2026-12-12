//! The tools of the server: `door::Door` runs them, this adapts it to the protocol layer.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use basa_core::ops::RejectCode;
use basa_core::{model::PageKind, vault_paths};
use serde_json::Value;

use crate::door::replies::{Failure, is_error};
use crate::door::{Call, Door};

use super::server::{Reply, ToolHost};

pub struct Host {
    door: Door,
    tools: Option<Vec<&'static str>>,
}

impl Host {
    /// Opens the vault with the writer name of this server process, and the person's schema grant. The
    /// `Err` is a reply object.
    pub fn open(
        root: &Path,
        writer: &str,
        schema_granted: bool,
        tools: Option<Vec<&'static str>>,
    ) -> Result<Host, Value> {
        Ok(Host {
            door: Door::open(root, writer, schema_granted)?,
            tools,
        })
    }
}

impl ToolHost for Host {
    fn includes_tool(&self, name: &str) -> bool {
        self.tools
            .as_ref()
            .is_none_or(|names| names.contains(&name))
    }

    fn call(&mut self, name: &str, arguments: &Value) -> Reply {
        DoorHost(&mut self.door).call(name, arguments)
    }

    fn resource_page_path(&self, id: &str, schema: bool) -> Option<&str> {
        resource_page_path(&self.door, id, schema)
    }

    fn observe(&mut self, changed: &[String], removed: &[String]) {
        DoorHost(&mut self.door).observe(changed, removed);
    }
}

/// The tool host over a door someone else owns: the hub serves every HTTP request through the one
/// open vault it keeps behind a mutex, so it borrows the door per request.
pub struct DoorHost<'a>(pub &'a mut Door);

impl DoorHost<'_> {
    pub fn invoke(&mut self, source: Call, name: &str, arguments: &Value) -> Reply {
        let door = &mut *self.0;
        // a defect in a tool must not take the server down or leave the client waiting
        let body = catch_unwind(AssertUnwindSafe(|| door.call(source, name, arguments)))
            .unwrap_or_else(|panic| {
                let message = panic
                    .downcast_ref::<&str>()
                    .map(std::string::ToString::to_string)
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".into());
                Failure::new(
                    RejectCode::Internal,
                    "panic",
                    format!("{name} failed inside the server: {message}"),
                )
                .read_reply()
            });
        Reply {
            is_error: is_error(&body),
            body,
        }
    }
}

impl ToolHost for DoorHost<'_> {
    fn call(&mut self, name: &str, arguments: &Value) -> Reply {
        self.invoke(Call::Mcp, name, arguments)
    }

    fn resource_page_path(&self, id: &str, schema: bool) -> Option<&str> {
        resource_page_path(self.0, id, schema)
    }

    fn observe(&mut self, changed: &[String], removed: &[String]) {
        // the vault records what it sees as direct writes; a failed refresh is not fatal. A batch that a killed
        // process left half applied is finished first, so the change batch the watcher reports is not taken for the
        // direct writes of a person; one that cannot be finished is not observed.
        let vault = self.0.vault_mut();
        if let Err(error) = vault.settle_batches() {
            eprintln!("basa mcp: {error}");
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| vault.refresh(changed, removed))).is_err() {
            eprintln!("basa mcp: refresh after a file change failed");
        }
    }
}

/// Resolve only an active file in the current index; the resource body itself goes through Door.
fn resource_page_path<'a>(door: &'a Door, id: &str, schema: bool) -> Option<&'a str> {
    let index = door.vault().index();
    let meta = index.state.pages.get(id)?;
    (!index.folder_only.contains(id)
        && meta.trashed_at.is_none()
        && !vault_paths::is_in_trash(&meta.path)
        && (!schema || (meta.kind == PageKind::Database && meta.database.is_some())))
    .then_some(meta.path.as_str())
}
