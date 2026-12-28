//! `apply_batch` and `idempotency_key`: the calls of a batch run on a scratch copy of the vault, and
//! the files they changed land together through the vault's batch record, or not at all.

use super::Door;
use super::replies::{Failure, code_str, exit_code};
use super::table::{Handler, TOOLS, ToolSpec, tool_spec};
use basa_core::ops::{RejectCode, revision_of};
use basa_sync::hold;
use basa_vault::batch::{BatchError, BatchMeta};
use basa_vault::session::Vault;
use serde_json::{Map, Value, json};

/// The most calls one batch holds.
pub const MAX_CALLS: usize = 100;
/// The longest `idempotency_key`.
const MAX_KEY_CHARS: usize = 200;

/// A batch cannot nest, manage its own sync hold or include non-page file operations.
const NOT_BATCHABLE: &[&str] = &[
    "apply_batch",
    "sync_hold",
    "sync_release",
    "add_attachment",
    "reschedule_personal_task",
    "create_personal_task",
    "update_personal_task",
];

/// Whether a batch may contain this tool: every tool that writes, except `NOT_BATCHABLE`.
pub fn is_batchable(spec: &ToolSpec) -> bool {
    spec.effect != super::table::Effect::Read && !NOT_BATCHABLE.contains(&spec.signature.name)
}

/// The names of the tools a batch may contain, in table order.
pub fn batchable_tools() -> Vec<&'static str> {
    TOOLS
        .iter()
        .filter(|spec| is_batchable(spec))
        .map(|spec| spec.signature.name)
        .collect()
}

/// The reply of a write that was refused: `{outcome: "rejected", code, message, detail}`.
pub(super) fn rejected_reply(failure: &Failure) -> Value {
    let mut reply = json!({
        "outcome": "rejected",
        "code": code_str(failure.code),
        "message": failure.message,
        "detail": failure.detail_value(),
    });
    if let Some(hint) = super::hints::for_error(code_str(failure.code), &failure.detail_value()) {
        reply["hint"] = json!(hint);
    }
    reply
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|key| (key.clone(), sorted(&map[key])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// The arguments' side of the key's identity: what the call means to do, not the state it was built on. The key, the
/// `base_revision` of a call (the revision the caller read, which a second filing reads again and finds moved on) and
/// `resolves` (conflict copies already deleted) are left out, at any depth of a batch.
fn intent_of(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "idempotency_key" | "base_revision" | "resolves"
                    )
                })
                .map(|(key, value)| (key.clone(), intent_of(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(intent_of).collect()),
        other => other.clone(),
    }
}

/// The hash a key is stored with: the tool and its arguments' intent.
pub(super) fn arguments_hash(tool: &str, arguments: &Map<String, Value>) -> String {
    let canonical =
        sorted(&json!({ "tool": tool, "arguments": intent_of(&Value::Object(arguments.clone())) }));
    revision_of(canonical.to_string().as_bytes())
}

/// The `idempotency_key` of a call, checked.
pub(super) fn key_of(arguments: &Map<String, Value>) -> Result<Option<&str>, Failure> {
    let Some(key) = arguments.get("idempotency_key").and_then(Value::as_str) else {
        return Ok(None);
    };
    if key.is_empty() || key.chars().count() > MAX_KEY_CHARS || key.chars().any(char::is_control) {
        return Err(Failure::bad_argument(
            "idempotency_key",
            format!("idempotency_key is 1 to {MAX_KEY_CHARS} characters with no control character"),
        ));
    }
    Ok(Some(key))
}

/// Whether a reply stands for a call that landed (or, for `todays_note`, a read that succeeded) even when it changed no
/// file: `applied` and `merged`. A call that changed files is remembered whatever its reply (a conflict copy is an
/// effect, and a retry must not write another); a call that changed nothing and did not land (a refusal, a conflict
/// that was rejected) is not, so a corrected retry runs.
pub(super) fn remembered(reply: &Value) -> bool {
    exit_code(reply) == 0
}

/// Whether a call of a batch changed nothing: an outcome reports `noop: true`, and a daily note
/// that already existed reports `created: false` without an outcome.
fn call_noop(reply: &Value) -> bool {
    match reply.get("noop").and_then(Value::as_bool) {
        Some(noop) => noop,
        None => reply.get("outcome").is_none() && reply.get("created") == Some(&Value::Bool(false)),
    }
}

/// `{"$ref": "<index>.<field>"}` objects of `value` replaced by the field of an earlier call's reply.
fn resolve_refs(value: &Value, results: &[Value], call: usize) -> Result<Value, Failure> {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key("$ref") => {
            let bad = |why: String| {
                Failure::invalid("bad_ref", why)
                    .with("failed_call", call)
                    .with("argument", "calls")
            };
            let text = map["$ref"]
                .as_str()
                .ok_or_else(|| bad("$ref is a string like \"0.revision\"".into()))?;
            let (index, field) = text
                .split_once('.')
                .ok_or_else(|| bad(format!("$ref {text:?} is not \"<index>.<field>\"")))?;
            let index: usize = index
                .parse()
                .map_err(|_| bad(format!("$ref {text:?} does not start with a call index")))?;
            if !matches!(field, "revision" | "id" | "path") {
                return Err(bad(format!(
                    "$ref {text:?} names {field:?}; use revision, id or path"
                )));
            }
            if index >= call {
                return Err(bad(format!(
                    "$ref {text:?} names call {index}, which does not run before call {call}"
                )));
            }
            match results[index].get(field) {
                Some(found) if !found.is_null() => Ok(found.clone()),
                _ => Err(bad(format!("call {index} has no {field} in its reply"))),
            }
        }
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| Ok((key.clone(), resolve_refs(value, results, call)?)))
            .collect::<Result<Map<String, Value>, Failure>>()
            .map(Value::Object),
        Value::Array(items) => items
            .iter()
            .map(|item| resolve_refs(item, results, call))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

/// One call of a batch, checked without running it.
struct Call {
    spec: &'static ToolSpec,
    arguments: Map<String, Value>,
}

fn calls_of(m: &Map<String, Value>) -> Result<Vec<Call>, Failure> {
    let items = m
        .get("calls")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if items.is_empty() || items.len() > MAX_CALLS {
        return Err(Failure::bad_argument(
            "calls",
            format!("calls holds 1 to {MAX_CALLS} calls, not {}", items.len()),
        ));
    }
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let at = |why: String| Failure::bad_argument("calls", why).with("failed_call", index);
            let object = item.as_object().ok_or_else(|| at(format!("calls[{index}] is not an object")))?;
            if let Some(extra) = object.keys().find(|key| !matches!(key.as_str(), "tool" | "arguments")) {
                return Err(at(format!("calls[{index}] takes tool and arguments, not {extra}")));
            }
            let name = object
                .get("tool")
                .and_then(Value::as_str)
                .ok_or_else(|| at(format!("calls[{index}].tool is a tool name")))?;
            let spec = tool_spec(name).ok_or_else(|| at(format!("calls[{index}].tool: unknown tool {name}")))?;
            if !is_batchable(spec) {
                return Err(Failure::invalid(
                    "not_batchable",
                    format!(
                        "{name} cannot be a call of a batch; a batch holds write tools that change pages: {}",
                        batchable_tools().join(", ")
                    ),
                )
                .with("failed_call", index)
                .with("tool", name));
            }
            let arguments = match object.get("arguments") {
                None => Map::new(),
                Some(Value::Object(arguments)) => arguments.clone(),
                Some(_) => return Err(at(format!("calls[{index}].arguments is an object"))),
            };
            if arguments.contains_key("idempotency_key") {
                return Err(at(format!("calls[{index}] carries no idempotency_key: the batch has one")));
            }
            Ok(Call { spec, arguments })
        })
        .collect()
}

impl Door {
    /// Keeps sync cycles off this device while the batch runs: the batch waits for a running cycle
    /// to end and holds the cycle lock until it is done. Nothing on the hub: it has no cycle.
    fn pause_sync(&self) -> Result<Option<hold::CyclePause>, Failure> {
        if self.hub {
            return Ok(None);
        }
        hold::pause_cycles(self.vault.state_dir(), hold::LOCK_WAIT)
            .map(Some)
            .map_err(super::sync::hold_failure)
    }

    /// A write that carries an `idempotency_key`, as a batch of one: the key is looked up under the vault lock, the
    /// call runs on the scratch copy, and the batch record (fsynced before any file changes, carrying the key, the
    /// arguments' hash and the reply) is the commit point. The receipt therefore exists exactly when the effect does:
    /// two callers with one key cannot both write, and a crash after the commit point is finished by the next process,
    /// which stores the receipt. The reply is the tool's own. A call that wrote nothing and did not land is not
    /// remembered; one that committed a file (a conflict copy) is, with its own reply.
    pub(super) fn run_keyed(
        &mut self,
        spec: &ToolSpec,
        call: Handler,
        arguments: &Map<String, Value>,
        key: String,
    ) -> Value {
        let hash = arguments_hash(spec.signature.name, arguments);
        let _pause = match self.pause_sync() {
            Ok(pause) => pause,
            Err(failure) => return rejected_reply(&failure),
        };
        let (plan, scratch) = match self.vault.begin_batch() {
            Ok(begun) => begun,
            Err(error) => return batch_error_reply(&error),
        };
        match basa_vault::idempotency::lookup(self.vault.state_dir(), &self.writer, &key) {
            Ok(Some(entry)) => return replayed(&entry, &hash),
            Ok(None) => {}
            Err(error) => {
                return rejected_reply(&Failure::new(
                    RejectCode::Io,
                    "idempotency",
                    error.to_string(),
                ));
            }
        }
        let mut planner = self.planner(scratch);
        let reply = call(&mut planner, arguments);
        let meta = BatchMeta {
            writer: self.writer.clone(),
            idempotency_key: Some(key),
            keep_without_effects: remembered(&reply),
            args_hash: Some(hash),
            reply,
        };
        match plan.commit(&mut self.vault, planner.vault, meta) {
            Ok(committed) => committed.reply,
            Err(error) => batch_error_reply(&error),
        }
    }

    /// A door on a scratch copy of this one's vault, for the calls of a batch to run on.
    fn planner(&self, scratch: Vault) -> Door {
        Door {
            vault: scratch,
            writer: self.writer.clone(),
            hub: self.hub,
            schema_granted: self.schema_granted,
        }
    }

    pub(super) fn apply_batch(&mut self, m: &Map<String, Value>) -> Value {
        let calls = match calls_of(m) {
            Ok(calls) => calls,
            Err(failure) => return rejected_or_read(&failure),
        };
        let key = match key_of(m) {
            Ok(key) => key.map(str::to_owned),
            Err(failure) => return failure.read_reply(),
        };
        let _pause = match self.pause_sync() {
            Ok(pause) => pause,
            Err(failure) => return rejected_reply(&failure),
        };
        self.run_batch(m, &calls, key)
    }

    fn run_batch(&mut self, m: &Map<String, Value>, calls: &[Call], key: Option<String>) -> Value {
        let hash = arguments_hash("apply_batch", m);
        let (plan, scratch) = match self.vault.begin_batch() {
            Ok(begun) => begun,
            Err(error) => return batch_error_reply(&error),
        };
        // the key is checked again under the lock: two processes with one key serialize here
        if let Some(key) = &key {
            match basa_vault::idempotency::lookup(self.vault.state_dir(), &self.writer, key) {
                Ok(Some(entry)) => return replayed(&entry, &hash),
                Ok(None) => {}
                Err(error) => {
                    return rejected_reply(&Failure::new(
                        RejectCode::Io,
                        "idempotency",
                        error.to_string(),
                    ));
                }
            }
        }
        let mut planner = self.planner(scratch);
        let mut results: Vec<Value> = Vec::with_capacity(calls.len());
        for (index, call) in calls.iter().enumerate() {
            let reply = match planner.plan_call(call, index, &results) {
                Ok(reply) => reply,
                Err(refusal) => return refusal,
            };
            results.push(reply);
        }
        let noop = results.iter().all(call_noop);
        let reply = json!({
            "outcome": "applied",
            "batch": plan.id(),
            "noop": noop,
            "results": results,
        });
        let meta = BatchMeta {
            writer: self.writer.clone(),
            idempotency_key: key,
            keep_without_effects: true,
            args_hash: Some(hash),
            reply,
        };
        match plan.commit(&mut self.vault, planner.vault, meta) {
            Ok(committed) => committed.reply,
            Err(error) => batch_error_reply(&error),
        }
    }

    /// Runs one call of a batch on this (scratch) door. A call that does not land is the refusal of the batch.
    fn plan_call(&mut self, call: &Call, index: usize, results: &[Value]) -> Result<Value, Value> {
        let refuse = |failure: Failure| rejected_reply(&failure.with("failed_call", index));
        let mut arguments =
            match resolve_refs(&Value::Object(call.arguments.clone()), results, index) {
                Ok(Value::Object(arguments)) => arguments,
                Ok(_) => unreachable!("an object resolves to an object"),
                Err(failure) => return Err(refuse(failure)),
            };
        if call
            .spec
            .signature
            .args
            .iter()
            .any(|arg| arg.name == "on_conflict")
        {
            match arguments.get("on_conflict").and_then(Value::as_str) {
                None | Some("reject") => {
                    arguments.insert("on_conflict".into(), json!("reject"));
                }
                Some(_) => {
                    return Err(refuse(Failure::bad_argument(
                        "on_conflict",
                        "a batch never leaves a conflict copy: inside it on_conflict is reject",
                    )));
                }
            }
        }
        let reply = self.call(
            super::Call::Batch,
            call.spec.signature.name,
            &Value::Object(arguments),
        );
        if exit_code(&reply) == 0 {
            return Ok(reply);
        }
        let code = reply.get("code").and_then(Value::as_str).unwrap_or(
            if reply.get("outcome") == Some(&json!("conflict")) {
                "conflict"
            } else {
                "invalid"
            },
        );
        let mut refusal = json!({
            "outcome": "rejected",
            "code": code,
            "message": format!(
                "call {index} ({}) did not land, so the batch changed nothing: {}",
                call.spec.signature.name,
                reply.get("message").and_then(Value::as_str).unwrap_or("see call_reply")
            ),
            "detail": { "reason": "call_failed", "failed_call": index, "call_reply": reply },
        });
        if let Some(hint) = reply.get("hint") {
            refusal["hint"] = hint.clone();
        }
        Err(refusal)
    }
}

/// `read_reply` for an argument-level failure, the rejected outcome for the rest.
fn rejected_or_read(failure: &Failure) -> Value {
    if failure.reason == "bad_argument" {
        failure.read_reply()
    } else {
        rejected_reply(failure)
    }
}

/// The reply of a batch that could not begin, or could not finish after its commit point.
pub(super) fn batch_error_reply(error: &BatchError) -> Value {
    let failure = match error {
        BatchError::Lock(lock) if lock.is_timeout() => {
            Failure::new(RejectCode::LockTimeout, "lock_timeout", error.to_string())
        }
        BatchError::Pending { id, cause } => Failure::new(
            RejectCode::Io,
            "batch_pending",
            format!("batch {id} is committed and not finished: {cause}; every door refuses this workspace until it is settled"),
        )
        .with("batch", id.clone()),
        _ => Failure::new(RejectCode::Io, "batch_io", error.to_string()),
    };
    rejected_reply(&failure)
}

/// The stored reply of a key, with `replayed: true`; a key used with other arguments is refused.
pub(super) fn replayed(entry: &basa_vault::idempotency::Entry, hash: &str) -> Value {
    if entry.args_hash != hash {
        return rejected_reply(
            &Failure::invalid(
                "idempotency_mismatch",
                format!(
                    "idempotency_key {:?} was used for a call with other arguments; a key names one call, so use a new key for a different call",
                    entry.key
                ),
            )
            .with("idempotency_key", entry.key.clone()),
        );
    }
    let mut reply = entry.reply.clone();
    if let Some(object) = reply.as_object_mut() {
        object.insert("replayed".into(), json!(true));
    }
    reply
}
