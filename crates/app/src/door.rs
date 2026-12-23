//! The shared agent door: one vault and writer, with CLI, MCP and HTTP tools from [`table`].
//! Calls use JSON arguments and return the same reply shape on every transport.

pub mod args;
mod batch;
mod files;
mod hints;
mod history;
mod output;
pub mod pages;
pub mod queries;
pub mod replies;
mod retrieve;
mod rows;
mod schema;
mod structure;
pub mod sync;
pub mod table;
mod tasks;
mod templates;

use args::{on_conflict_of, valid_writer};
use basa_core::ops::{Change, Snapshot, WriteRequest};
use basa_vault::session::{OpenOptions, Vault};
use replies::{Failure, vault_failure};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use table::{Effect, Handler, ToolSpec, tool_spec};

/// Only MCP accepts reply options on JSON calls. HTTP and nested batch entries take
/// operation arguments alone, so their results always retain every referenceable field.
pub enum Call {
    Mcp,
    Http,
    Batch,
}

/// One open vault and the writer name every write of this process carries.
pub struct Door {
    vault: Vault,
    writer: String,
    /// The hub's door: it has no sync hold.
    hub: bool,
    /// The person let this writer change a database's schema. Never an argument of a call: the writer's
    /// entry in `writers.json` (`crate::grants`) for the command line and `basa mcp`, or a hub token made with `--schema`.
    schema_granted: bool,
}

impl Door {
    /// Open the vault at `root`. `BASA_STATE_DIR` moves the local state directory (ST-1).
    /// `schema_granted` is the person's grant of schema changes to this writer.
    /// The reply of a failure is returned ready to print.
    pub fn open(root: &Path, writer: &str, schema_granted: bool) -> Result<Door, Value> {
        if !valid_writer(writer) {
            return Err(Failure::invalid(
                "bad_writer",
                format!("the writer {writer:?} does not match [A-Za-z0-9_-]{{1,32}}"),
            )
            .with("argument", "writer")
            .read_reply());
        }
        let options = OpenOptions {
            state_root: std::env::var_os("BASA_STATE_DIR").map(PathBuf::from),
        };
        match Vault::open(root, options) {
            Ok(vault) => Ok(Door {
                vault,
                writer: writer.to_string(),
                hub: false,
                schema_granted,
            }),
            Err(error) => {
                Err(vault_failure(&error, "vault", &root.display().to_string()).read_reply())
            }
        }
    }

    #[allow(dead_code)] // used by the MCP door
    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    #[allow(dead_code)] // used by the MCP door
    pub fn vault_mut(&mut self) -> &mut Vault {
        &mut self.vault
    }

    #[allow(dead_code)] // used by the MCP door
    pub fn writer(&self) -> &str {
        &self.writer
    }

    /// The writer of the writes that follow, and whether it holds the schema grant: the hub answers many tokens
    /// through one open vault, the writer of a write is the name of the token that made the request and the
    /// grant is that token's `schema` flag.
    pub fn set_caller(&mut self, writer: &str, schema_granted: bool) {
        debug_assert!(
            valid_writer(writer),
            "writer {writer:?} must match [A-Za-z0-9_-]{{1,32}}"
        );
        self.writer = writer.to_string();
        self.schema_granted = schema_granted;
    }

    /// This door is the hub's: the sync hold tools answer `not_supported`.
    pub fn serve_as_hub(&mut self) {
        self.hub = true;
    }

    /// Run a named tool on JSON arguments and return its reply.
    pub fn call(&mut self, source: Call, tool: &str, args: &Value) -> Value {
        let Some(spec) = tool_spec(tool) else {
            return Failure::bad_argument("tool", format!("unknown tool {tool}")).read_reply();
        };
        match args::validate(&spec.signature, args, matches!(source, Call::Mcp)) {
            Ok(arguments) => self.run(spec, spec.call, arguments),
            Err(failure) => failure.read_reply(),
        }
    }

    /// Run `call`, the handler of `spec`, on validated arguments: the vault first settles any batch that a killed
    /// process left committed and every call is refused while one cannot be settled; then a call with
    /// an `idempotency_key` runs as a batch of one (`run_keyed`), so that its key is answered, refused or remembered
    /// under the vault lock; `apply_batch` keeps its own key in the same way.
    pub fn run(
        &mut self,
        spec: &ToolSpec,
        call: Handler,
        mut arguments: Map<String, Value>,
    ) -> Value {
        if let Err(error) = self.vault.settle_batches() {
            let failure = vault_failure(&error, "vault", "");
            return if spec.effect == Effect::Read {
                failure.read_reply()
            } else {
                batch::rejected_reply(&failure)
            };
        }
        // The receipt and the key describe the write, not how the caller wants it displayed.
        let compact_edit = spec.signature.name == "edit_page"
            && arguments.remove("compact") == Some(Value::Bool(true))
            && arguments.contains_key("content");
        let mut reply = match batch::key_of(&arguments) {
            Ok(Some(_)) if spec.signature.name == "apply_batch" => call(self, &arguments),
            Ok(Some(key)) => self.run_keyed(spec, call, &arguments, key.to_owned()),
            Ok(None) => call(self, &arguments),
            Err(failure) => failure.read_reply(),
        };
        if compact_edit {
            self.compact_edit(&mut reply);
        }
        reply
    }

    /// The request of a write. `m` names `on_conflict` for the tools that take it; a create has no base, so it never
    /// conflicts and the argument is absent.
    fn request(
        &self,
        m: &Map<String, Value>,
        path: &str,
        base: Option<String>,
        change: Change,
        resolves: Vec<String>,
    ) -> WriteRequest {
        WriteRequest {
            path: path.to_string(),
            base,
            change,
            writer: self.writer.clone(),
            resolves,
            snapshot: Snapshot::IfDue,
            on_conflict: on_conflict_of(m),
            tag: None,
            conflict_name: None,
        }
    }
}
