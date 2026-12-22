//! The version-history tools (`spec/AGENT-API.md` sections 4.13 to 4.15): `page_history`,
//! `page_diff` and `restore_page`. They call the vault's `versions`, `version_bytes` and
//! `restore_version` and the core's `diff_pages`; this file only builds the replies.

use basa_core::diff::{DiffKind, PageDiff, diff_pages};
use basa_core::model::{PageId, PageMeta};
use basa_core::ops::{OnConflict, RejectCode, WriteOutcome};
use basa_vault::session::{PageRef, VaultError};
use basa_vault::versions::{Rewrite, Version, VersionSource};
use serde_json::{Map, Value, json};

use super::Door;
use super::args::{arg_int, arg_str, on_conflict_of};
use super::pages::Target;
use super::replies::{Extras, Failure, render_outcome, vault_failure, write_failure};
use super::table::{OFFSET_DEFAULT, PAGE_LIMIT_DEFAULT};

impl Door {
    /// The bytes of a stored version of a page: the base store first (a revision this vault handed
    /// out), then the version list (a snapshot of the history).
    pub(super) fn stored_version(
        &self,
        page: &PageId,
        revision: &str,
        argument: &str,
    ) -> Result<Vec<u8>, Failure> {
        if let Some(bytes) = self.vault.read_revision(revision) {
            return Ok(bytes);
        }
        self.vault
            .version_bytes(page, revision)
            .map_err(|error| match error {
                VaultError::NotFound(_) => Failure::new(
                    RejectCode::NotFound,
                    "revision",
                    format!("revision {revision} is not a stored version of this page"),
                )
                .with("argument", argument)
                .with("value", revision),
                other => vault_failure(&other, argument, revision),
            })
    }

    pub(super) fn page_history(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let text = arg_str(m, "page").unwrap_or_default();
        let meta = self.lookup(text, "page")?;
        let versions = if self.is_folder_only(&meta.id) {
            Vec::new()
        } else {
            self.vault
                .versions(&meta.id)
                .map_err(|e| vault_failure(&e, "page", text))?
        };
        let mut reply = self.page_fields(meta);
        reply.insert(
            "versions".into(),
            Value::Array(versions.iter().map(version_json).collect()),
        );
        Ok(Value::Object(reply))
    }

    pub(super) fn page_diff(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let text = arg_str(m, "page").unwrap_or_default();
        let meta = self.lookup(text, "page")?;
        let id = meta.id.clone();
        let from = arg_str(m, "from").unwrap_or_default();
        let old = self.stored_version(&id, from, "from")?;
        let (to, new) = if let Some(to) = arg_str(m, "to") {
            (to.to_string(), self.stored_version(&id, to, "to")?)
        } else {
            let read = self
                .vault
                .read_page(&PageRef::Id(id.clone()))
                .map_err(|e| vault_failure(&e, "page", text))?;
            (read.revision, read.bytes)
        };
        let diff = diff_pages(&old, &new);
        let mut reply = self.page_fields(meta);
        reply.insert("from".into(), json!(from));
        reply.insert("to".into(), json!(to));
        reply.extend(diff_json(&diff));
        Ok(Value::Object(reply))
    }

    pub(super) fn restore_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let revision = arg_str(m, "revision").unwrap_or_default().to_string();
        let target = match self.write_target(text, "page") {
            Ok(target) => target,
            Err(f) => return write_failure(&f, text, None, None),
        };
        if target.folder_only {
            let f = Failure::invalid(
                "folder_only_page",
                "a folder-only page has no file and so no version to restore",
            );
            return write_failure(&f, &target.path, None, Some(&target.info));
        }
        let planned = self.vault.plan_restore(&target.info.id, &revision);
        self.write_rewrite(&target, planned, on_conflict_of(m))
    }

    /// Writes a planned restore or revert, unless it would change a database's schema and the person has not granted
    /// this writer that.
    fn write_rewrite(
        &mut self,
        target: &Target,
        planned: Result<Rewrite, Box<WriteOutcome>>,
        on_conflict: OnConflict,
    ) -> Value {
        let out = match planned {
            Ok(rewrite) => {
                if rewrite.changes_schema()
                    && let Err(f) = self.require_schema()
                {
                    return write_failure(&f, &target.path, None, Some(&target.info));
                }
                self.vault.write_rewrite(rewrite, &self.writer, on_conflict)
            }
            Err(refused) => *refused,
        };
        render_outcome(&out, Some(&target.info), Extras::default())
    }
}

/// The changes agents made, as the app's Inbox lists them, and undoing one. What the person has read or cleared there
/// is theirs: no tool reads or sets it.
impl Door {
    pub(super) fn list_agent_changes(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let writer = arg_str(m, "writer");
        let mut changes = self
            .vault
            .agent_changes(0)
            .map_err(|e| vault_failure(&e, "changes", ""))?;
        changes.retain(|change| writer.is_none_or(|w| change.writer == w));
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        let pages = &self.vault.index().state.pages;
        let listed: Vec<Value> = changes
            .iter()
            .skip(offset)
            .take(limit)
            .map(|change| {
                json!({
                    "page_id": change.page_id,
                    "path": change.path,
                    "title": pages.get(&change.page_id).map(PageMeta::display_title),
                    "t_ms": change.t_ms,
                    "time": utc_time(change.t_ms),
                    "writer": change.writer,
                    "kind": change.kind,
                    "from": change.old,
                    "to": change.new,
                })
            })
            .collect();
        Ok(json!({ "total": changes.len(), "changes": listed }))
    }

    pub(super) fn revert_change(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let target = match self.write_target(text, "page") {
            Ok(target) => target,
            Err(f) => return write_failure(&f, text, None, None),
        };
        let planned = self.vault.plan_revert(
            &target.info.id,
            arg_str(m, "from"),
            arg_str(m, "to").unwrap_or_default(),
        );
        self.write_rewrite(&target, planned, OnConflict::Copy)
    }
}

fn version_json(version: &Version) -> Value {
    json!({
        "revision": version.revision,
        "t_ms": version.t_ms,
        "time": utc_time(version.t_ms),
        "writer": version.writer,
        "source": match version.source {
            VersionSource::Current => "current",
            VersionSource::Change => "change",
            VersionSource::Snapshot => "snapshot",
        },
        "kind": version.kind,
    })
}

/// `frontmatter`, `hunks` and `identical` of a diff reply.
fn diff_json(diff: &PageDiff) -> Map<String, Value> {
    let frontmatter: Vec<Value> = diff
        .frontmatter
        .iter()
        .map(|c| json!({ "key": c.key, "old": c.old, "new": c.new }))
        .collect();
    let hunks: Vec<Value> = diff
        .hunks
        .iter()
        .map(|hunk| {
            let lines: Vec<Value> = hunk
                .lines
                .iter()
                .map(|line| {
                    json!({
                        "kind": match line.kind {
                            DiffKind::Context => "context",
                            DiffKind::Added => "added",
                            DiffKind::Removed => "removed",
                        },
                        "text": line.text,
                        "changed": line.changed.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({ "old_start": hunk.old_start, "new_start": hunk.new_start, "lines": lines })
        })
        .collect();
    let mut out = Map::new();
    out.insert("identical".into(), json!(diff.identical));
    out.insert("frontmatter".into(), Value::Array(frontmatter));
    out.insert("hunks".into(), Value::Array(hunks));
    out
}

/// `2026-11-14T06:24:20Z` for a Unix time in milliseconds, so a reader need not convert `t_ms`.
pub(super) fn utc_time(ms: u64) -> String {
    let secs = ms / 1000;
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The proleptic Gregorian date of a day count since 1970-01-01 (Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::utc_time;

    #[test]
    fn utc_time_is_the_calendar_time_of_the_unix_milliseconds() {
        assert_eq!(utc_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_time(1_700_000_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(utc_time(1_709_164_799_999), "2024-02-28T23:59:59Z");
        assert_eq!(utc_time(1_709_164_800_000), "2024-02-29T00:00:00Z");
    }
}
