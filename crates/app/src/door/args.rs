//! Argument validation and decoding for all three doors.

use super::replies::Failure;
use super::table::{ArgSpec, CONFLICT_DEFAULT, Kind, Signature};
use basa_core::envelope::MAX_INPUT_BYTES;
use basa_core::ops::{Address, BlockOp, OnConflict, RejectCode};
use basa_core::vault_paths;
use basa_vault::session::PageRef;
use serde_json::{Map, Value};

/// The `on_conflict` argument of a write; `copy` when it is absent (a create has none: it never conflicts).
pub(super) fn on_conflict_of(m: &Map<String, Value>) -> OnConflict {
    match arg_str(m, "on_conflict").unwrap_or(CONFLICT_DEFAULT) {
        "reject" => OnConflict::Reject,
        _ => OnConflict::Copy,
    }
}

/// 64 lowercase hex characters.
pub fn is_revision(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `[A-Za-z0-9_-]{1,32}`.
pub fn valid_writer(writer: &str) -> bool {
    (1..=32).contains(&writer.len())
        && writer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `app`, `sync` and `hub` belong to the app, to adopts and to the hub: an agent that took one would
/// be left out of the Inbox. `--writer`, `basa mcp --writer` and `basa serve token add` refuse them.
pub fn reserved_writer(writer: &str) -> bool {
    basa_vault::versions::RESERVED_WRITERS.contains(&writer)
}

pub fn is_page_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(super) fn is_block_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Check `args` against `spec`: unknown, missing and mistyped arguments are `invalid`/`bad_argument`
/// (a malformed revision is `bad_revision`). Returns the known arguments.
pub fn validate_args(spec: &Signature, args: &Value) -> Result<Map<String, Value>, Failure> {
    validate(spec, args, true)
}

pub(super) fn validate(
    spec: &Signature,
    args: &Value,
    reply_flags: bool,
) -> Result<Map<String, Value>, Failure> {
    let empty = Map::new();
    let given = match args {
        Value::Null => &empty,
        Value::Object(map) => map,
        _ => {
            return Err(Failure::bad_argument(
                "arguments",
                "arguments must be a JSON object",
            ));
        }
    };
    for key in given.keys() {
        if !spec
            .args
            .iter()
            .any(|a| a.name == key && (reply_flags || a.kind != Kind::ReplyFlag))
        {
            return Err(Failure::bad_argument(
                key,
                format!("{} takes no argument {key}", spec.name),
            ));
        }
    }
    let mut out = Map::new();
    for a in spec.args {
        let Some(value) = given.get(a.name) else {
            if a.required {
                return Err(Failure::bad_argument(
                    a.name,
                    format!("{} requires {}", spec.name, a.name),
                ));
            }
            continue;
        };
        check_value(a, value)?;
        out.insert(a.name.to_string(), value.clone());
    }
    Ok(out)
}

fn mistyped(a: &ArgSpec, wanted: &str) -> Failure {
    Failure::bad_argument(a.name, format!("{} must be {wanted}", a.name))
}

fn check_value(a: &ArgSpec, value: &Value) -> Result<(), Failure> {
    match a.kind {
        Kind::Page | Kind::Text | Kind::FileText { .. } => value
            .is_string()
            .then_some(())
            .ok_or_else(|| mistyped(a, "a string")),
        Kind::NullablePage => (value.is_string() || value.is_null())
            .then_some(())
            .ok_or_else(|| mistyped(a, "a string or null")),
        Kind::Int { min, max } => {
            let n = value.as_i64().ok_or_else(|| mistyped(a, "an integer"))?;
            if (min..=max).contains(&n) {
                Ok(())
            } else {
                Err(Failure::bad_argument(
                    a.name,
                    format!("{} must be from {min} to {max}", a.name),
                ))
            }
        }
        Kind::Bool | Kind::ReplyFlag => value
            .is_boolean()
            .then_some(())
            .ok_or_else(|| mistyped(a, "a boolean")),
        Kind::TextList => match value {
            Value::Array(items) if items.iter().all(Value::is_string) => Ok(()),
            _ => Err(mistyped(a, "an array of strings")),
        },
        Kind::JsonArray(_) => match value {
            Value::Array(items) if items.iter().all(Value::is_object) => Ok(()),
            _ => Err(mistyped(a, "an array of objects")),
        },
        Kind::JsonObject { .. } => value
            .is_object()
            .then_some(())
            .ok_or_else(|| mistyped(a, "an object")),
        Kind::Revision | Kind::BaseRevision => match value {
            Value::String(s) if is_revision(s) => Ok(()),
            Value::Null if a.kind == Kind::BaseRevision => Ok(()),
            _ => Err(Failure::invalid(
                "bad_revision",
                format!("{} must be 64 lowercase hex characters", a.name),
            )
            .with("argument", a.name)),
        },
        Kind::Choice(options) => match value.as_str() {
            Some(s) if options.contains(&s) => Ok(()),
            _ => Err(mistyped(a, &format!("one of {}", options.join(", ")))),
        },
    }
}

pub(super) fn arg_str<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    m.get(key).and_then(Value::as_str)
}

pub(super) fn arg_int(m: &Map<String, Value>, key: &str) -> Option<i64> {
    m.get(key).and_then(Value::as_i64)
}

pub(super) fn arg_bool(m: &Map<String, Value>, key: &str) -> Option<bool> {
    m.get(key).and_then(Value::as_bool)
}

pub(super) fn arg_list(m: &Map<String, Value>, key: &str) -> Vec<String> {
    m.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Page references (section 3.1)
// ---------------------------------------------------------------------------------------------

/// A string ending in `.md` (any ASCII case) is a vault-relative path, anything else is an id.
pub fn parse_page_ref(text: &str, argument: &str) -> Result<PageRef, Failure> {
    let bytes = text.as_bytes();
    let is_path = bytes.len() >= 3 && bytes[bytes.len() - 3..].eq_ignore_ascii_case(b".md");
    if is_path {
        let bad_segment = text
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..");
        if bad_segment || text.contains('\\') || text.contains('\0') {
            return Err(Failure::bad_argument(
                argument,
                format!("{argument} is not a vault-relative path: {text}"),
            ));
        }
        Ok(PageRef::Path(text.to_string()))
    } else if is_page_id(text) {
        Ok(PageRef::Id(text.to_string()))
    } else {
        Err(Failure::bad_argument(
            argument,
            format!(
                "{argument} is neither a page id nor a path ending in .md (titles are not accepted): {text}"
            ),
        ))
    }
}

/// Conflict copy name to the path of the page it copies: `Plan (conflict cli 2026-11-12
/// 093015).md` beside `Projects/` names `Projects/Plan.md`.
pub fn conflict_of(path: &str) -> Option<String> {
    if !vault_paths::is_conflict_copy(path) {
        return None;
    }
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    let stem = name.strip_suffix(".md")?;
    let (original, _) = stem.rsplit_once(" (conflict ")?;
    Some(vault_paths::join_path(&[dir, &format!("{original}.md")]))
}

// ---------------------------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------------------------

/// LIM-2: Markdown over `MAX_INPUT_BYTES` is rejected, never cut.
pub(super) fn check_input_size(text: &str, argument: &str) -> Result<(), Failure> {
    if text.len() > MAX_INPUT_BYTES {
        return Err(Failure::new(
            RejectCode::OverLimit,
            "input_too_large",
            format!(
                "{argument} is {} bytes; the mapping reads at most {MAX_INPUT_BYTES} bytes",
                text.len()
            ),
        )
        .with("argument", argument)
        .with("limit_bytes", MAX_INPUT_BYTES)
        .with("actual_bytes", text.len()));
    }
    Ok(())
}

/// Markdown that goes into a block operation: non-empty and within LIM-2.
pub(super) fn check_markdown(text: &str, argument: &str) -> Result<(), Failure> {
    if text.is_empty() {
        return Err(
            Failure::invalid("empty_markdown", format!("{argument} must not be empty"))
                .with("argument", argument),
        );
    }
    check_input_size(text, argument)
}

// ---------------------------------------------------------------------------------------------
// Block operations from JSON (section 3.5)
// ---------------------------------------------------------------------------------------------

pub(super) fn reject_unknown_keys(
    object: &Map<String, Value>,
    allowed: &[&str],
    argument: &str,
) -> Result<(), Failure> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(Failure::bad_argument(
                argument,
                format!("{argument} has no field {key}"),
            ));
        }
    }
    Ok(())
}

/// An address object (section 3.4).
pub fn parse_address(value: &Value, argument: &str) -> Result<Address, Failure> {
    let Some(object) = value.as_object() else {
        return Err(Failure::bad_argument(
            argument,
            format!("{argument} must be an object"),
        ));
    };
    if let Some(id) = object.get("block_id") {
        if object.len() != 1 {
            return Err(Failure::bad_argument(
                argument,
                "block_id cannot be combined with other address fields",
            ));
        }
        return match id.as_str() {
            Some(id) if is_block_id(id) => Ok(Address::BlockId {
                block_id: id.to_string(),
            }),
            _ => Err(Failure::bad_argument(
                argument,
                "block_id is 1 to 64 characters of letters, digits and hyphens, without the ^",
            )),
        };
    }
    reject_unknown_keys(object, &["heading_path", "index", "occurrence"], argument)?;
    let heading_path = match object.get("heading_path") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| Failure::bad_argument(argument, "heading_path must hold strings"))?,
        _ => {
            return Err(Failure::bad_argument(
                argument,
                "an address has block_id or heading_path",
            ));
        }
    };
    let index = match object.get("index") {
        None => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| {
            Failure::bad_argument(argument, "index must be a non-negative integer")
        })? as usize),
    };
    let occurrence = match object.get("occurrence") {
        None => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| {
            Failure::bad_argument(argument, "occurrence must be a non-negative integer")
        })? as usize),
    };
    if heading_path.is_empty() && index.is_none() {
        return Err(Failure::bad_argument(
            argument,
            "an empty heading_path needs an index",
        ));
    }
    Ok(Address::HeadingPath {
        heading_path,
        index,
        occurrence,
    })
}

/// The `ops` array of `edit_page`.
pub(super) fn parse_ops(ops: &Value) -> Result<Vec<BlockOp>, Failure> {
    let Some(items) = ops.as_array() else {
        return Err(Failure::bad_argument("ops", "ops must be an array"));
    };
    if items.is_empty() {
        return Err(Failure::bad_argument("ops", "ops must not be empty"));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| parse_op(item, i))
        .collect()
}

fn parse_op(item: &Value, i: usize) -> Result<BlockOp, Failure> {
    let here = format!("ops[{i}]");
    let Some(object) = item.as_object() else {
        return Err(Failure::bad_argument(
            &here,
            format!("{here} must be an object"),
        ));
    };
    let name = object
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::bad_argument(&here, format!("{here} needs a string op")))?;
    let target = |required: bool| -> Result<Option<Address>, Failure> {
        match object.get("target") {
            Some(t) => parse_address(t, &format!("{here}.target")).map(Some),
            None if required => Err(Failure::bad_argument(
                &here,
                format!("{here} ({name}) needs a target"),
            )),
            None => Ok(None),
        }
    };
    let markdown = || -> Result<String, Failure> {
        let argument = format!("{here}.markdown");
        let text = object
            .get("markdown")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                Failure::bad_argument(&argument, format!("{argument} must be a string"))
            })?;
        check_markdown(text, &argument)?;
        Ok(text.to_string())
    };
    match name {
        "replace" | "insert_before" | "insert_after" => {
            reject_unknown_keys(object, &["op", "target", "markdown"], &here)?;
            let target = target(true)?.expect("required target");
            let markdown = markdown()?;
            Ok(match name {
                "replace" => BlockOp::Replace { target, markdown },
                "insert_before" => BlockOp::InsertBefore { target, markdown },
                _ => BlockOp::InsertAfter { target, markdown },
            })
        }
        "delete" | "assign_id" => {
            reject_unknown_keys(object, &["op", "target"], &here)?;
            let target = target(true)?.expect("required target");
            Ok(if name == "delete" {
                BlockOp::Delete { target }
            } else {
                BlockOp::AssignId { target }
            })
        }
        "append" => {
            reject_unknown_keys(object, &["op", "target", "markdown"], &here)?;
            Ok(BlockOp::Append {
                target: target(false)?,
                markdown: markdown()?,
            })
        }
        other => Err(Failure::bad_argument(
            &here,
            format!("{here}: unknown op {other}"),
        )),
    }
}

/// `resolves`: file names of conflict copies.
pub(super) fn parse_resolves(m: &Map<String, Value>) -> Result<Vec<String>, Failure> {
    let names = arg_list(m, "resolves");
    for name in &names {
        if name.contains('/') || !vault_paths::is_conflict_copy(name) {
            return Err(Failure::bad_argument(
                "resolves",
                format!("{name} is not the file name of a conflict copy"),
            ));
        }
    }
    Ok(names)
}

// ---------------------------------------------------------------------------------------------
// Dates (DAY-1) and ids
// ---------------------------------------------------------------------------------------------

/// DAY-1: `YYYY-MM-DD`, a real Gregorian date, year 0001 to 9999.
pub(super) fn valid_date(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let (year, month, day) = (
        text[0..4].parse::<u32>().unwrap_or(0),
        text[5..7].parse::<u32>().unwrap_or(0),
        text[8..10].parse::<u32>().unwrap_or(0),
    );
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= days
}

/// The machine's local calendar date, from `date(1)`, which honours the time zone settings.
#[cfg(unix)]
pub(super) fn local_date() -> Result<String, Failure> {
    let output = std::process::Command::new("date")
        .arg("+%Y-%m-%d")
        .output()
        .map_err(|e| Failure::internal(format!("cannot read the local date ({e}); pass date")))?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() && valid_date(&text) {
        Ok(text)
    } else {
        Err(Failure::internal("cannot read the local date; pass date"))
    }
}

/// The machine's local calendar date, from `GetLocalTime`, which honours the time zone settings.
#[cfg(windows)]
pub(super) fn local_date() -> Result<String, Failure> {
    /// `SYSTEMTIME`.
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut now = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    // SAFETY: `now` is a live `SYSTEMTIME` for the call to fill.
    unsafe { GetLocalTime(&mut now) };
    let text = format!("{:04}-{:02}-{:02}", now.year, now.month, now.day);
    if valid_date(&text) {
        Ok(text)
    } else {
        Err(Failure::internal("cannot read the local date; pass date"))
    }
}

/// `n` characters of `alphabet` (64 symbols) from the operating system's CSPRNG (ID-2).
pub fn random_id(n: usize) -> Result<String, Failure> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = vec![0u8; n];
    basa_vault::os_random::fill(&mut bytes)
        .map_err(|e| Failure::internal(format!("cannot read random bytes: {e}")))?;
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[(*b & 63) as usize] as char)
        .collect())
}

pub fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

#[cfg(test)]
mod tests {
    use super::super::table::tool_spec;
    use super::*;
    use serde_json::json;

    fn spec(name: &str) -> &'static Signature {
        &tool_spec(name).unwrap().signature
    }

    #[test]
    fn page_refs_are_ids_or_md_paths() {
        assert_eq!(
            parse_page_ref("k3f9a2", "page").unwrap(),
            PageRef::Id("k3f9a2".into())
        );
        assert_eq!(
            parse_page_ref("Projects/Plan.md", "page").unwrap(),
            PageRef::Path("Projects/Plan.md".into())
        );
        assert_eq!(
            parse_page_ref("Projects/PLAN.MD", "page").unwrap(),
            PageRef::Path("Projects/PLAN.MD".into())
        );
        for bad in [
            "Plan title",
            "/abs.md",
            "../x.md",
            "a//b.md",
            "a/./b.md",
            "a\\b.md",
            "",
        ] {
            let f = parse_page_ref(bad, "page").unwrap_err();
            assert_eq!(f.reason, "bad_argument", "{bad}");
        }
    }

    #[test]
    fn conflict_copy_names_map_back_to_their_page() {
        assert_eq!(
            conflict_of("Projects/Plan (conflict cli 2026-11-12 093015).md").as_deref(),
            Some("Projects/Plan.md")
        );
        assert_eq!(conflict_of("Projects/Plan.md"), None);
    }

    #[test]
    fn validation_reports_unknown_missing_and_mistyped_arguments() {
        let read = spec("read_page");
        let ok = validate_args(read, &json!({"page": "k3f9a2", "format": "blocks"})).unwrap();
        assert_eq!(ok["format"], "blocks");
        let unknown = validate_args(read, &json!({"page": "a", "pagee": "b"})).unwrap_err();
        assert_eq!(
            (unknown.reason.as_str(), unknown.detail["argument"].clone()),
            ("bad_argument", json!("pagee"))
        );
        let missing = validate_args(read, &json!({})).unwrap_err();
        assert_eq!(missing.detail["argument"], "page");
        let mistyped = validate_args(spec("list_pages"), &json!({"limit": "5"})).unwrap_err();
        assert_eq!(mistyped.detail["argument"], "limit");
        let range = validate_args(spec("list_pages"), &json!({"limit": 1001})).unwrap_err();
        assert_eq!(range.reason, "bad_argument");
        let rev = validate_args(
            spec("trash_page"),
            &json!({"page": "a", "base_revision": "XYZ"}),
        )
        .unwrap_err();
        assert_eq!(rev.reason, "bad_revision");
        let not_object = validate_args(read, &json!([1])).unwrap_err();
        assert_eq!(not_object.reason, "bad_argument");
    }

    #[test]
    fn only_edit_page_takes_a_null_base() {
        let r1 = "0".repeat(64);
        assert!(
            validate_args(
                spec("edit_page"),
                &json!({"page":"a","base_revision":null,"content":"x"})
            )
            .is_ok()
        );
        assert!(
            validate_args(
                spec("edit_page"),
                &json!({"page":"a","base_revision":r1,"content":"x"})
            )
            .is_ok()
        );
        assert!(
            validate_args(
                spec("trash_page"),
                &json!({"page":"a","base_revision":null})
            )
            .is_err()
        );
    }

    #[test]
    fn ops_parse_into_block_ops() {
        let ops = parse_ops(&json!([
            {"op":"replace","target":{"heading_path":["Plan","Week 2"],"index":0},"markdown":"x"},
            {"op":"assign_id","target":{"block_id":"a1b2"}},
            {"op":"append","markdown":"tail"},
            {"op":"append","target":{"heading_path":["Plan"]},"markdown":"tail"},
            {"op":"delete","target":{"heading_path":[],"index":0}},
        ]))
        .unwrap();
        assert_eq!(ops.len(), 5);
        assert!(matches!(ops[1], BlockOp::AssignId { .. }));
        assert!(matches!(&ops[2], BlockOp::Append { target: None, .. }));
    }

    #[test]
    fn occurrence_is_passed_through() {
        let ops = parse_ops(
            &json!([{"op":"delete","target":{"heading_path":["A"],"index":0,"occurrence":2}}]),
        )
        .unwrap();
        assert_eq!(
            ops[0],
            BlockOp::Delete {
                target: Address::HeadingPath {
                    heading_path: vec!["A".into()],
                    index: Some(0),
                    occurrence: Some(2)
                }
            }
        );
    }

    #[test]
    fn bad_ops_are_invalid_not_dropped() {
        let reason = |v: Value| parse_ops(&v).unwrap_err();
        assert_eq!(reason(json!([])).reason, "bad_argument");
        assert_eq!(
            reason(json!([{"op":"replace","target":{"block_id":"a"},"markdown":""}])).reason,
            "empty_markdown"
        );
        assert_eq!(
            reason(json!([{"op":"zap","target":{"block_id":"a"}}])).reason,
            "bad_argument"
        );
        assert_eq!(
            reason(json!([{"op":"delete","target":{"block_id":"a"},"extra":1}])).reason,
            "bad_argument"
        );
        assert_eq!(
            reason(json!([{"op":"delete","target":{"block_id":"a","index":1}}])).reason,
            "bad_argument"
        );
        assert_eq!(
            reason(
                json!([{"op":"delete","target":{"heading_path":["A"],"index":0,"occurrence":"x"}}])
            )
            .reason,
            "bad_argument"
        );
        assert_eq!(
            reason(json!([{"op":"delete","target":{"heading_path":[]}}])).reason,
            "bad_argument"
        );
        assert_eq!(
            reason(json!([{"op":"replace","target":{"block_id":"a"}}])).reason,
            "bad_argument"
        );
    }

    #[test]
    fn over_limit_markdown_is_rejected_with_its_sizes() {
        let big = "x".repeat(MAX_INPUT_BYTES + 1);
        let f = check_input_size(&big, "content").unwrap_err();
        assert_eq!(f.code, RejectCode::OverLimit);
        assert_eq!(f.reason, "input_too_large");
        assert_eq!(f.detail["limit_bytes"], 4_000_000);
        assert_eq!(f.detail["actual_bytes"], 4_000_001);
        assert_eq!(f.detail["argument"], "content");
        assert!(check_input_size(&"x".repeat(MAX_INPUT_BYTES), "content").is_ok());
        let ops = json!([{"op":"append","markdown": big}]);
        let f = parse_ops(&ops).unwrap_err();
        assert_eq!(f.reason, "input_too_large");
        assert_eq!(f.detail["argument"], "ops[0].markdown");
    }

    #[test]
    fn dates_are_real_gregorian_dates() {
        for ok in ["2026-11-12", "2024-02-29", "0001-01-01", "9999-12-31"] {
            assert!(valid_date(ok), "{ok}");
        }
        for bad in [
            "2026-02-29",
            "2026-13-01",
            "2026-00-10",
            "0000-01-01",
            "2026-1-1",
            "26-11-12",
            "2026-11-31",
            "abcd-ef-gh",
            "",
        ] {
            assert!(!valid_date(bad), "{bad}");
        }
        assert!(valid_date("1900-02-28") && !valid_date("1900-02-29") && valid_date("2000-02-29"));
    }

    #[test]
    fn writer_names_are_one_to_32_letters_digits_underscores_and_hyphens() {
        assert!(valid_writer("cli") && valid_writer("agent_1-b"));
        assert!(!valid_writer("") && !valid_writer("a b") && !valid_writer(&"a".repeat(33)));
    }

    #[test]
    fn random_ids_are_16_valid_characters() {
        let id = random_id(16).unwrap();
        assert_eq!(id.len(), 16);
        assert!(is_page_id(&id));
        assert_ne!(id, random_id(16).unwrap());
    }
}
