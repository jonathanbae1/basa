//! Failure replies, write outcomes, and their CLI and MCP classifications.

use super::hints;
use basa_core::ops::{ConflictInfo, Outcome, RejectCode, Rejection, WriteOutcome, WriterClass};
use basa_vault::session::VaultError;
use serde_json::{Map, Value, json};

/// Why a call failed, before it becomes a reply. `reason` and `detail` are `detail.reason` and the
/// other fields of `detail` (section 3.7).
#[derive(Debug, Clone)]
pub struct Failure {
    pub code: RejectCode,
    pub reason: String,
    pub message: String,
    pub detail: Map<String, Value>,
}

/// `detail.reason` values that mean the arguments themselves were wrong. A write that fails this way
/// has no page to speak of, so its reply is the plain error shape (section 3.7), not an outcome.
const ARGUMENT_REASONS: &[&str] = &[
    "bad_argument",
    "bad_revision",
    "bad_json",
    "bad_utf8",
    "content_and_ops",
    "empty_markdown",
    "bad_title",
    "bad_date",
    "bad_writer",
];

impl Failure {
    pub fn new(code: RejectCode, reason: &str, message: impl Into<String>) -> Self {
        Failure {
            code,
            reason: reason.to_string(),
            message: message.into(),
            detail: Map::new(),
        }
    }

    pub fn invalid(reason: &str, message: impl Into<String>) -> Self {
        Failure::new(RejectCode::Invalid, reason, message)
    }

    /// An unknown, missing or mistyped argument.
    pub fn bad_argument(argument: &str, message: impl Into<String>) -> Self {
        Failure::invalid("bad_argument", message).with("argument", argument)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Failure::new(RejectCode::Internal, "internal", message)
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.detail.insert(key.to_string(), value.into());
        self
    }

    pub fn detail_value(&self) -> Value {
        let mut detail = Map::new();
        detail.insert("reason".into(), Value::String(self.reason.clone()));
        for (k, v) in &self.detail {
            detail.insert(k.clone(), v.clone());
        }
        Value::Object(detail)
    }

    /// `{ "code", "message", "detail", "hint"? }`: the reply of a read that failed.
    pub fn read_reply(&self) -> Value {
        let detail = self.detail_value();
        let mut reply = json!({
            "code": code_str(self.code),
            "message": self.message,
            "detail": detail,
        });
        if let Some(hint) = hints::for_error(code_str(self.code), &detail) {
            reply["hint"] = json!(hint);
        }
        reply
    }

    fn is_argument_level(&self) -> bool {
        self.code == RejectCode::Invalid && ARGUMENT_REASONS.contains(&self.reason.as_str())
    }
}

pub fn code_str(code: RejectCode) -> &'static str {
    match code {
        RejectCode::Conflict => "conflict",
        RejectCode::LockTimeout => "lock_timeout",
        RejectCode::ReadOnly => "read_only",
        RejectCode::OverLimit => "over_limit",
        RejectCode::Address => "address",
        RejectCode::Exists => "exists",
        RejectCode::NotFound => "not_found",
        RejectCode::Invalid => "invalid",
        RejectCode::Io => "io",
        RejectCode::Internal => "internal",
    }
}

/// The exit code of a reply `code` (section 3.7).
fn exit_for_code(code: &str) -> i32 {
    match code {
        "invalid" => 2,
        // a write `on_conflict: reject` refused: the same next step as an `outcome: conflict` (read again)
        "conflict" => 3,
        "read_only" | "over_limit" | "address" | "exists" | "not_found" => 4,
        _ => 1,
    }
}

/// The CLI exit code of a reply (section 3.7): 0 for a read and for `applied` / `merged` (with or
/// without `warnings`), 3 for `conflict`, otherwise by `code`.
pub fn exit_code(reply: &Value) -> i32 {
    let code = reply.get("code").and_then(Value::as_str);
    match reply.get("outcome").and_then(Value::as_str) {
        Some("applied" | "merged") => 0,
        Some("conflict") => 3,
        Some(_) => exit_for_code(code.unwrap_or("internal")),
        None => code.map_or(0, exit_for_code),
    }
}

/// The MCP `isError` flag of a reply: every non-zero exit code (section 3.7). Used by the MCP door.
#[allow(dead_code)]
pub fn is_error(reply: &Value) -> bool {
    exit_code(reply) != 0
}

/// A `Failure` for a `VaultError` met while reading `value` as `argument`.
pub fn vault_failure(error: &VaultError, argument: &str, value: &str) -> Failure {
    match error {
        VaultError::NotADirectory(path) => Failure::new(
            RejectCode::NotFound,
            "vault",
            format!("the workspace {} is not a directory", path.display()),
        )
        .with("path", path.display().to_string()),
        VaultError::StateInsideVault(path) => Failure::invalid(
            "state_inside_vault",
            format!(
                "the local state directory {} would be inside the workspace",
                path.display()
            ),
        )
        .with("path", path.display().to_string()),
        VaultError::NotFound(what) => Failure::new(
            RejectCode::NotFound,
            "page",
            format!("no page {what} (given as {argument}: {value})"),
        )
        .with("argument", argument)
        .with("value", value),
        VaultError::Io { path, source } => Failure::new(RejectCode::Io, "io", error.to_string())
            .with("path", path.display().to_string())
            .with("os_error", source.to_string()),
        VaultError::BatchPending { id, cause } => Failure::new(
            RejectCode::Io,
            "batch_pending",
            format!(
                "batch {id} was committed and cannot be finished: {cause}; no door serves this workspace until it is settled, so fix the cause (a full disk, a read-only state directory) and call again"
            ),
        )
        .with("batch", id.as_str()),
    }
}

/// A refusal of the core's planner.
pub(super) fn from_rejection(rejection: Rejection) -> Failure {
    let reason = rejection.reason().unwrap_or("refused").to_string();
    let mut failure = Failure::new(rejection.code, &reason, rejection.message);
    if let Value::Object(detail) = rejection.detail {
        for (key, value) in detail {
            if key != "reason" {
                failure.detail.insert(key, value);
            }
        }
    }
    failure
}

pub(super) fn read_result(result: Result<Value, Failure>) -> Value {
    result.unwrap_or_else(|failure| failure.read_reply())
}

/// A number as JSON: integers stay integers (`11`, not `11.0`).
pub(super) fn num(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.0e15 {
        Value::from(f as i64)
    } else {
        serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

pub(super) fn to_json(v: &impl serde::Serialize) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// What the door knows about the page a write acts on (section 3.1).
#[derive(Debug, Clone)]
pub(super) struct PageInfo {
    pub id: String,
    pub id_persisted: bool,
    pub title: String,
}

/// Fields a reply adds to the core outcome.
#[derive(Debug, Default)]
pub(super) struct Extras {
    /// `edit_page`, `append_to_page`, `create_page`: the per-operation `results`.
    pub results: bool,
    /// `trash_page`: where the page was.
    pub trashed_from: Option<String>,
    /// `update_row`: the row's values after the write.
    pub properties: Option<Value>,
    /// `update_page_tags`: the page's frontmatter tags after the write.
    pub tags: Option<Value>,
}

fn region_json(region: &basa_core::ops::Region) -> Value {
    let pair = |(a, b): (usize, usize)| json!([a, b]);
    let mut out = Map::new();
    match region.unit.strip_prefix("frontmatter:") {
        Some(key) => {
            out.insert("unit".into(), json!("frontmatter"));
            out.insert("key".into(), json!(key));
        }
        None => {
            out.insert("unit".into(), json!(region.unit));
        }
    }
    out.insert("base".into(), pair(region.base));
    out.insert("ours".into(), pair(region.ours));
    out.insert("theirs".into(), pair(region.theirs));
    Value::Object(out)
}

fn conflict_json(conflict: &ConflictInfo) -> Value {
    json!({
        "file": conflict.file,
        "base_missing": conflict.base_missing,
        "regions": conflict.regions.iter().map(region_json).collect::<Vec<_>>(),
    })
}

/// The reply of a write: the vault's `WriteOutcome` in JSON plus the page fields (section 3.3).
pub(super) fn render_outcome(out: &WriteOutcome, info: Option<&PageInfo>, extras: Extras) -> Value {
    let landed = matches!(out.outcome, Outcome::Applied | Outcome::Merged);
    let mut r = Map::new();
    r.insert(
        "outcome".into(),
        json!(match out.outcome {
            Outcome::Applied => "applied",
            Outcome::Merged => "merged",
            Outcome::Conflict => "conflict",
            Outcome::Rejected => "rejected",
        }),
    );
    r.insert("path".into(), json!(out.path));
    r.insert("revision".into(), json!(out.revision));
    r.insert("base".into(), json!(out.base));
    if let Some(against) = &out.against {
        r.insert("against".into(), json!(against));
        if let Some(class) = out.against_class {
            r.insert(
                "against_class".into(),
                json!(match class {
                    WriterClass::Coordinated => "coordinated",
                    WriterClass::Direct => "direct",
                }),
            );
        }
    }
    r.insert("noop".into(), json!(out.noop));
    r.insert("cleared".into(), json!(out.cleared));
    if landed && !out.warnings.is_empty() {
        r.insert("warnings".into(), json!(out.warnings));
    }
    if let Some(conflict) = &out.conflict {
        r.insert("conflict".into(), conflict_json(conflict));
    }
    if out.outcome == Outcome::Rejected {
        r.insert(
            "code".into(),
            json!(code_str(out.code.unwrap_or(RejectCode::Internal))),
        );
        r.insert(
            "message".into(),
            json!(out.message.clone().unwrap_or_default()),
        );
    }
    if let Some(detail) = &out.detail {
        r.insert("detail".into(), detail.clone());
    }
    if let Some(info) = info {
        // A write that changed bytes has written the `id:` (ID-5).
        let persisted = info.id_persisted || (landed && !out.noop && extras.trashed_from.is_none());
        r.insert("id".into(), json!(info.id));
        r.insert("id_persisted".into(), json!(persisted));
        r.insert("title".into(), json!(info.title));
    }
    if landed {
        if extras.results {
            r.insert("results".into(), Value::Array(out.results.clone()));
        }
        if let Some(from) = extras.trashed_from {
            r.insert("trashed_from".into(), json!(from));
        }
        if let Some(properties) = extras.properties {
            r.insert("properties".into(), properties);
        }
        if let Some(tags) = extras.tags {
            r.insert("tags".into(), tags);
        }
    }
    if let Some(hint) = hints::for_outcome(out) {
        r.insert("hint".into(), json!(hint));
    }
    Value::Object(r)
}

/// The reply of a write that failed before the core took it (section 3.3, 3.7).
pub(super) fn write_failure(
    f: &Failure,
    path: &str,
    base: Option<&str>,
    info: Option<&PageInfo>,
) -> Value {
    if f.is_argument_level() {
        return f.read_reply();
    }
    let mut out = WriteOutcome::rejected(path, f.code, f.message.clone());
    out.base = base.map(str::to_string);
    out.detail = Some(f.detail_value());
    render_outcome(&out, info, Extras::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_follow_the_reply() {
        assert_eq!(exit_code(&json!({"outcome":"applied"})), 0);
        assert_eq!(
            exit_code(&json!({"outcome":"merged","warnings":["cleanup"]})),
            0
        );
        assert_eq!(exit_code(&json!({"outcome":"conflict"})), 3);
        let rejected = |code: &str| exit_code(&json!({"outcome":"rejected","code":code}));
        assert_eq!(rejected("invalid"), 2);
        for code in ["lock_timeout", "io", "internal"] {
            assert_eq!(rejected(code), 1, "{code}");
        }
        for code in ["read_only", "over_limit", "address", "exists", "not_found"] {
            assert_eq!(rejected(code), 4, "{code}");
        }
        assert_eq!(
            exit_code(&json!({"code":"invalid","message":"m","detail":{}})),
            2
        );
        assert_eq!(exit_code(&json!({"code":"not_found"})), 4);
        assert_eq!(exit_code(&json!({"results": []})), 0);
        assert!(is_error(&json!({"outcome":"conflict"})));
        assert!(!is_error(&json!({"outcome":"applied","noop":true})));
    }

    #[test]
    fn writes_that_fail_on_arguments_have_no_outcome() {
        let f = Failure::invalid("bad_revision", "m");
        let reply = write_failure(&f, "P.md", None, None);
        assert!(reply.get("outcome").is_none());
        assert_eq!(reply["detail"]["reason"], "bad_revision");
        let f = Failure::invalid("managed_key", "m").with("name", "id");
        let reply = write_failure(&f, "P.md", Some("abc"), None);
        assert_eq!(reply["outcome"], "rejected");
        assert_eq!(reply["code"], "invalid");
        assert_eq!(reply["base"], "abc");
        assert_eq!(reply["revision"], Value::Null);
        assert_eq!(reply["noop"], false);
        assert_eq!(reply["cleared"], json!([]));
        assert_eq!(reply["detail"], json!({"reason":"managed_key","name":"id"}));
    }

    fn applied(path: &str) -> WriteOutcome {
        WriteOutcome {
            outcome: Outcome::Applied,
            path: path.into(),
            revision: Some("r2".into()),
            base: Some("r1".into()),
            against: None,
            against_class: None,
            noop: false,
            cleared: vec![],
            conflict: None,
            code: None,
            message: None,
            results: vec![json!({"block_id": "q7x2k9mw"})],
            detail: None,
            warnings: vec![],
        }
    }

    #[test]
    fn applied_reply_matches_the_spec_shape() {
        let info = PageInfo {
            id: "k3f9a2".into(),
            id_persisted: false,
            title: "Plan".into(),
        };
        let reply = render_outcome(
            &applied("Projects/Plan.md"),
            Some(&info),
            Extras {
                results: true,
                ..Extras::default()
            },
        );
        assert_eq!(
            reply,
            json!({
                "outcome":"applied","path":"Projects/Plan.md","revision":"r2","base":"r1",
                "noop":false,"cleared":[],"id":"k3f9a2","id_persisted":true,"title":"Plan",
                "results":[{"block_id":"q7x2k9mw"}]
            })
        );
        let keys: Vec<_> = reply.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys[..4], ["outcome", "path", "revision", "base"]);
    }

    #[test]
    fn noop_and_trash_keep_the_page_id_state() {
        let info = PageInfo {
            id: "i".into(),
            id_persisted: false,
            title: "T".into(),
        };
        let mut noop = applied("P.md");
        noop.noop = true;
        let reply = render_outcome(&noop, Some(&info), Extras::default());
        assert_eq!(reply["id_persisted"], false);
        let reply = render_outcome(
            &applied(".trash/P.md"),
            Some(&info),
            Extras {
                trashed_from: Some("P.md".into()),
                ..Extras::default()
            },
        );
        assert_eq!(reply["id_persisted"], false);
        assert_eq!(reply["trashed_from"], "P.md");
        assert!(reply.get("results").is_none());
    }

    #[test]
    fn conflict_and_warning_replies_carry_their_fields() {
        let mut out = applied("P.md");
        out.outcome = Outcome::Conflict;
        out.against = Some("r5".into());
        out.against_class = Some(WriterClass::Coordinated);
        out.warnings = vec!["cleanup".into()];
        out.results = vec![];
        out.conflict = Some(ConflictInfo {
            file: Some("Plan (conflict cli 2026-11-12 093015).md".into()),
            base_missing: false,
            regions: vec![
                basa_core::ops::Region {
                    unit: "blocks".into(),
                    base: (5, 6),
                    ours: (5, 6),
                    theirs: (5, 6),
                },
                basa_core::ops::Region {
                    unit: "frontmatter:Status".into(),
                    base: (1, 2),
                    ours: (1, 3),
                    theirs: (1, 4),
                },
            ],
        });
        let reply = render_outcome(&out, None, Extras::default());
        assert_eq!(reply["against_class"], "coordinated");
        assert!(
            reply.get("warnings").is_none(),
            "warnings belong to landed writes"
        );
        assert_eq!(
            reply["conflict"]["regions"][0],
            json!({"unit":"blocks","base":[5,6],"ours":[5,6],"theirs":[5,6]})
        );
        assert_eq!(
            reply["conflict"]["regions"][1],
            json!({"unit":"frontmatter","key":"Status","base":[1,2],"ours":[1,3],"theirs":[1,4]})
        );
        assert_eq!(exit_code(&reply), 3);
        let mut merged = applied("P.md");
        merged.outcome = Outcome::Merged;
        merged.warnings = vec!["journal".into()];
        let reply = render_outcome(&merged, None, Extras::default());
        assert_eq!(reply["warnings"], json!(["journal"]));
        assert_eq!(exit_code(&reply), 0);
    }

    #[test]
    fn rejected_reply_has_code_message_and_detail() {
        let mut out = WriteOutcome::rejected("Big.md", RejectCode::OverLimit, "too big");
        out.detail = Some(json!({"reason":"input_too_large"}));
        let reply = render_outcome(&out, None, Extras::default());
        assert_eq!(reply["outcome"], "rejected");
        assert_eq!(reply["code"], "over_limit");
        assert_eq!(reply["revision"], Value::Null);
        assert_eq!(exit_code(&reply), 4);
    }

    #[test]
    fn numbers_keep_integer_form() {
        assert_eq!(num(11.0).to_string(), "11");
        assert_eq!(num(0.5).to_string(), "0.5");
    }
}
