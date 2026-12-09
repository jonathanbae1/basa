//! The named functions the editor calls: JSON arguments in, JSON result out.
//!
//! `run(name, args)` takes the function's name as the editor's TypeScript spells it and a JSON
//! array of its arguments, and returns `{"ok": value}` or `{"error": {"message", "report"?}}`.
//! Arguments follow the TypeScript signatures with two changes, both made by the JavaScript
//! loader (`js/core.ts`): a `WorkspaceState` or page record that is the registered mirror arrives
//! as `null` (the core then reads its own copy), and a function argument arrives as a flag
//! (`newId` is always the host's, the other callbacks are named in an options `host` list). A
//! function that returns pages returns their ids; the loader maps them back to its own objects.

mod database;
mod database_logic;
mod editor_tables;
mod lookups;
mod markdown;

use basa_core::model::{PageMeta, WorkspaceState};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// Why a call failed: a message, and the core's own finding where there is one.
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub report: Option<Value>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure {
            message,
            report: None,
        }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

pub type Res<T> = Result<T, Failure>;

/// The JSON arguments of one call.
pub struct Args<'a>(&'a [Value]);

impl Args<'_> {
    pub fn get(&self, index: usize) -> &Value {
        self.0.get(index).unwrap_or(&Value::Null)
    }

    pub fn str(&self, index: usize) -> Res<&str> {
        self.get(index)
            .as_str()
            .ok_or_else(|| format!("argument {index} must be a string").into())
    }

    pub fn usize(&self, index: usize) -> Res<usize> {
        self.get(index)
            .as_u64()
            .map(|n| n as usize)
            .ok_or_else(|| format!("argument {index} must be a non-negative integer").into())
    }

    pub fn i64(&self, index: usize) -> Res<i64> {
        self.get(index)
            .as_i64()
            .ok_or_else(|| format!("argument {index} must be an integer").into())
    }

    pub fn f64(&self, index: usize) -> Res<f64> {
        self.get(index)
            .as_f64()
            .ok_or_else(|| format!("argument {index} must be a number").into())
    }

    pub fn opt_i64(&self, index: usize) -> Res<Option<i64>> {
        if self.get(index).is_null() {
            Ok(None)
        } else {
            self.i64(index).map(Some)
        }
    }

    pub fn array(&self, index: usize) -> Res<&Vec<Value>> {
        self.get(index)
            .as_array()
            .ok_or_else(|| format!("argument {index} must be an array").into())
    }

    pub fn object(&self, index: usize) -> Res<&Map<String, Value>> {
        self.get(index)
            .as_object()
            .ok_or_else(|| format!("argument {index} must be an object").into())
    }

    /// A typed value; `null` and a missing argument are `None`.
    pub fn opt<T: DeserializeOwned>(&self, index: usize) -> Res<Option<T>> {
        match self.get(index) {
            Value::Null => Ok(None),
            value => decode(value, index).map(Some),
        }
    }

    pub fn typed<T: DeserializeOwned>(&self, index: usize) -> Res<T> {
        decode(self.get(index), index)
    }
}

fn decode<T: DeserializeOwned>(value: &Value, index: usize) -> Res<T> {
    T::deserialize(value).map_err(|e| format!("argument {index}: {e}").into())
}

/// Keys a page needs that the editor's `PageMeta` does not carry or may leave out.
type Default = (&'static str, fn() -> Value);

const PAGE_DEFAULTS: &[Default] = &[
    ("title", || json!("")),
    ("kind", || json!("page")),
    ("order", || json!(0)),
    ("createdAt", || json!(0)),
    ("updatedAt", || json!(0)),
    ("hideTasks", || json!(false)),
    ("favorite", || json!(false)),
    ("tags", || json!([])),
    ("properties", || json!({})),
    ("extra", || json!({})),
    ("encrypted", || json!(false)),
    ("path", || json!("")),
    ("idStored", || json!(false)),
];

/// The `order:` key that sorts like the editor's numeric `order` of a page: the bits of the
/// number turned so that comparing the hex text byte by byte compares the numbers, negative ones
/// included. The core sorts siblings by this key and then by title; the editor's mirror and
/// records carry the position instead.
pub fn order_key_of(order: f64) -> String {
    let bits = order.to_bits();
    let sortable = if bits >> 63 == 1 {
        !bits
    } else {
        bits | 1 << 63
    };
    format!("{sortable:016x}")
}

/// A page as the editor holds it (`PageMeta` of `model.ts`). Confirmed pages include their
/// vault path; fields not sent take their defaults. A page with no `orderKey` is placed by its
/// numeric `order`.
pub fn page_from(value: &Value) -> Res<PageMeta> {
    let mut map = value.as_object().ok_or("a page must be an object")?.clone();
    for (key, default) in PAGE_DEFAULTS {
        map.entry(*key).or_insert_with(default);
    }
    if !map.contains_key("orderKey")
        && let Some(order) = map.get("order").and_then(Value::as_f64)
    {
        map.insert("orderKey".into(), json!(order_key_of(order)));
    }
    serde_json::from_value(Value::Object(map)).map_err(|e| format!("invalid page: {e}").into())
}

/// A record of pages by id (`Pages` of `tree.ts`) as a state with no documents.
pub fn state_from_pages(pages: &Value) -> Res<WorkspaceState> {
    let pages = pages.as_object().ok_or("pages must be an object")?;
    let mut state = WorkspaceState::default();
    for (id, page) in pages {
        state.pages.insert(id.clone(), page_from(page)?);
    }
    Ok(state)
}

/// Runs `f` on the pages the argument names: `null` is the mirror, a record is that record.
pub fn with_state<R>(pages: &Value, f: impl FnOnce(&WorkspaceState) -> R) -> Res<R> {
    if pages.is_null() {
        return Ok(crate::mirror::with(|mirror| f(&mirror.state)));
    }
    Ok(f(&state_from_pages(pages)?))
}

type Func = fn(&Args) -> Res<Value>;

/// All callable functions, including the former stand-in inventory and its additions.
fn table() -> impl Iterator<Item = &'static (&'static str, Func)> {
    [
        lookups::TABLE,
        database::TABLE,
        database_logic::TABLE,
        markdown::TABLE,
        editor_tables::TABLE,
        CONTROL,
    ]
    .into_iter()
    .flatten()
}

const CONTROL: &[(&str, Func)] = &[
    ("setMirror", set_mirror),
    ("applyCommands", apply_commands),
    ("exports", exports),
];

fn set_mirror(args: &Args) -> Res<Value> {
    let count = crate::mirror::set(args.get(0))?;
    Ok(json!(count))
}

fn apply_commands(args: &Args) -> Res<Value> {
    let commands: Vec<basa_core::commands::Command> = args.typed(1)?;
    let result = with_state(args.get(0), |state| {
        basa_core::commands::reduce(&state.pages, &commands)
    })?;
    let changed = result.map_err(|rejection| Failure {
        message: rejection.message,
        report: Some(json!({"code": rejection.code, "detail": rejection.detail})),
    })?;
    serde_json::to_value(changed).map_err(|e| e.to_string().into())
}

/// The names callable through `run`, and the names `constants` provides.
pub fn exports(_: &Args) -> Res<Value> {
    let functions: Vec<&str> = table().map(|(name, _)| *name).collect();
    let constants = lookups::constants(&Args(&[]))?;
    let constants: Vec<&String> = constants
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .collect();
    Ok(json!({ "functions": functions, "constants": constants }))
}

/// One call: the result text, `{"ok": …}` or `{"error": …}`.
pub fn run(name: &str, args: &str) -> String {
    let outcome = call(name, args);
    let envelope = match outcome {
        Ok(value) => json!({ "ok": value }),
        Err(failure) => {
            let mut error = json!({ "message": failure.message });
            if let Some(report) = failure.report {
                error["report"] = report;
            }
            json!({ "error": error })
        }
    };
    envelope.to_string()
}

fn call(name: &str, args: &str) -> Res<Value> {
    let args: Value =
        serde_json::from_str(args).map_err(|e| format!("arguments are not JSON: {e}"))?;
    let args = args.as_array().ok_or("arguments must be a JSON array")?;
    let (_, function) = table()
        .find(|(candidate, _)| *candidate == name)
        .ok_or_else(|| format!("unknown function {name}"))?;
    function(&Args(args))
}

#[cfg(test)]
mod database_computed_tests;
#[cfg(test)]
mod database_logic_tests;
#[cfg(test)]
mod tests;
