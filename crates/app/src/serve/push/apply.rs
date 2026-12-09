use std::io;
use std::path::Path;

use basa_core::envelope::MAX_PAGE_BYTES;
use basa_core::ops::{
    Change, OnConflict, Outcome as WriteOutcomeKind, Revision, Snapshot, WriteRequest,
};
use basa_core::vault_paths::{basename, is_in_trash};
use basa_sync::protocol::{Op, OpResult, Outcome};
use basa_vault::journal::{CommitLine, Journal, Kind};
use basa_vault::session::Vault;
use basa_vault::sync_ops::SyncMove;
use serde_json::Value;

use super::super::hub::Hub;
use super::lookup::{Blob, blob_file, page_blob, revision_at};
use super::plan::{MoveKind, MovePlan, Plan, Target};
use super::replies::{aborted, blank, from_move, from_write, rejected};

/// The tagged journal lines of an op, read when an op is settled after a stop.
#[derive(Default)]
pub(super) struct Journaled {
    committed: Vec<CommitLine>,
    intents: Vec<CommitLine>,
}

impl Journaled {
    pub(super) fn read(vault: &Vault, tag: &str) -> io::Result<Journaled> {
        let journal = Journal::open(vault.state_dir())?;
        Ok(Journaled {
            committed: journal.commits_with_op(tag)?,
            intents: journal.intents_with_op(tag)?,
        })
    }

    /// The change one of the op's tagged lines describes, when it happened: a `commit` line says so;
    /// an `intent` line says it began, and the rename that makes it happen comes before the `commit`
    /// line, so the file on disk decides (section 6). A conflict copy outranks the page's own lines.
    fn landed(&self, root: &Path) -> Option<Landed> {
        let made = |line: &CommitLine| {
            line.new.clone().map(|rev| Landed {
                kind: line.kind,
                path: line.path.clone(),
                rev,
            })
        };
        if let Some(copy) = self
            .committed
            .iter()
            .find(|l| l.kind == Kind::ConflictCopy)
            .and_then(made)
        {
            return Some(copy);
        }
        if let Some(line) = self
            .committed
            .iter()
            .rev()
            .find(|l| l.kind != Kind::Deleted)
            .and_then(made)
        {
            return Some(line);
        }
        self.intents
            .iter()
            .rev()
            .filter(|l| l.kind != Kind::Deleted)
            .filter_map(made)
            .find(|landed| {
                revision_at(root, &landed.path).is_some_and(|on_disk| on_disk == landed.rev)
            })
    }

    /// The revision a change at exactly `path` left there, when it happened.
    fn landed_at(&self, root: &Path, path: &str) -> Option<Revision> {
        self.landed_all(root)
            .into_iter()
            .find(|l| l.path == path)
            .map(|l| l.rev)
    }

    fn landed_all(&self, root: &Path) -> Vec<Landed> {
        let mut all = Vec::new();
        for line in &self.committed {
            if let Some(rev) = &line.new {
                all.push(Landed {
                    kind: line.kind,
                    path: line.path.clone(),
                    rev: rev.clone(),
                });
            }
        }
        for line in &self.intents {
            if let Some(rev) = &line.new
                && revision_at(root, &line.path).is_some_and(|on_disk| &on_disk == rev)
            {
                all.push(Landed {
                    kind: line.kind,
                    path: line.path.clone(),
                    rev: rev.clone(),
                });
            }
        }
        all
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Landed {
    kind: Kind,
    path: String,
    rev: Revision,
}

/// The result of a `put` that the journal shows was written before the stop.
fn landed_result(
    root: &Path,
    seq_no: u64,
    plan_path: &str,
    restored: bool,
    landed: &Landed,
) -> OpResult {
    match landed.kind {
        Kind::ConflictCopy => OpResult {
            path: Some(plan_path.to_owned()),
            rev: revision_at(root, plan_path),
            conflict_file: Some(basename(&landed.path).to_owned()),
            restored,
            code: Some("conflict".to_owned()),
            message: Some(format!(
                "both sides changed; the hub kept its version and wrote yours as {}",
                basename(&landed.path)
            )),
            ..blank(seq_no, Outcome::Conflict)
        },
        kind => OpResult {
            path: Some(landed.path.clone()),
            rev: Some(landed.rev.clone()),
            restored,
            ..blank(
                seq_no,
                if kind == Kind::Merged {
                    Outcome::Merged
                } else {
                    Outcome::Applied
                },
            )
        },
    }
}

pub(super) fn apply(
    hub: &Hub,
    vault: &mut Vault,
    target: &Target,
    tag: &str,
    journaled: &Journaled,
) -> io::Result<Vec<OpResult>> {
    let seq_no = target.op.seq_no();
    let writer = target.writer.as_str();
    Ok(match (&target.plan, &target.op) {
        (Plan::Answer { results }, _) => results.clone(),
        (
            Plan::Page {
                path,
                base,
                restored,
                conflict_name,
            },
            Op::Put { put, .. },
        ) => {
            if let Some(landed) = journaled.landed(&hub.root) {
                return Ok(vec![landed_result(
                    &hub.root, seq_no, path, *restored, &landed,
                )]);
            }
            let bytes = match page_blob(hub, vault, &put.rev)? {
                Blob::Bytes(bytes) => bytes,
                Blob::TooLarge => {
                    return Ok(vec![rejected(
                        seq_no,
                        "over_limit",
                        format!("the page is over {MAX_PAGE_BYTES} bytes"),
                    )]);
                }
                Blob::Missing => {
                    return Ok(vec![rejected(
                        seq_no,
                        "blob_missing",
                        format!("{} is no longer on the hub", put.rev),
                    )]);
                }
            };
            let request = WriteRequest {
                path: path.clone(),
                base: base.clone(),
                change: Change::Replace { bytes },
                writer: writer.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Copy,
                tag: Some(tag.to_owned()),
                conflict_name: conflict_name.clone(),
            };
            // A page under `.trash/` is written where it is: only sync does that.
            let out = if is_in_trash(path) {
                vault.write_in_trash(request)
            } else {
                vault.write(request)
            };
            vec![from_write(seq_no, &out, *restored)]
        }
        (
            Plan::File {
                path,
                base,
                restored,
                conflict_name,
            },
            Op::Put { put, .. },
        ) => {
            if let Some(landed) = journaled.landed(&hub.root) {
                return Ok(vec![landed_result(
                    &hub.root, seq_no, path, *restored, &landed,
                )]);
            }
            let Some(source) = blob_file(hub, &put.rev) else {
                return Ok(vec![rejected(
                    seq_no,
                    "blob_missing",
                    format!("{} is no longer on the hub", put.rev),
                )]);
            };
            let out = vault.sync_put_file_with(
                path,
                base.clone(),
                &source,
                writer,
                Some(tag),
                OnConflict::Copy,
                Some(conflict_name),
            );
            let restored = *restored
                || out
                    .detail
                    .as_ref()
                    .and_then(|d| d.get("restored"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            vec![from_write(seq_no, &out, restored)]
        }
        (Plan::Moves { moves }, Op::Moves { .. }) => {
            apply_moves(hub, vault, seq_no, writer, tag, moves, journaled)?
        }
        (Plan::Delete { path }, Op::Delete { delete, .. }) => match path {
            None => vec![blank(seq_no, Outcome::Applied)],
            Some(path) => {
                let out = vault.sync_delete(path, delete.base.clone(), writer, Some(tag));
                vec![from_write(seq_no, &out, false)]
            }
        },
        _ => {
            return Err(io::Error::other(
                "a receipt's plan does not belong to its op",
            ));
        }
    })
}

fn apply_moves(
    hub: &Hub,
    vault: &mut Vault,
    seq_no: u64,
    writer: &str,
    tag: &str,
    plans: &[MovePlan],
    journaled: &Journaled,
) -> io::Result<Vec<OpResult>> {
    let group: Vec<SyncMove> = plans
        .iter()
        .filter(|p| p.kind == MoveKind::Move)
        .map(|p| SyncMove {
            id: p.id.clone(),
            from: p.from.clone(),
            to: p.to.clone(),
            base: p.base.clone(),
        })
        .collect();
    let group_results = if group.is_empty() {
        Vec::new()
    } else {
        vault.sync_move_group(&group, writer, Some(tag))
    };
    let group_ok = group_results
        .iter()
        .all(|r| r.outcome == WriteOutcomeKind::Applied);
    let mut moved = group_results.iter();
    let mut results = Vec::with_capacity(plans.len());
    for plan in plans {
        results.push(match plan.kind {
            MoveKind::Move => from_move(
                seq_no,
                moved.next().expect("one result for each move of the group"),
            ),
            MoveKind::Gone => OpResult {
                path: None,
                ..blank(seq_no, Outcome::Applied)
            },
            MoveKind::Recreate if !group_ok => aborted(seq_no),
            MoveKind::Recreate => {
                if let Some(rev) = journaled.landed_at(&hub.root, &plan.to) {
                    OpResult {
                        path: Some(plan.to.clone()),
                        rev: Some(rev),
                        restored: true,
                        ..blank(seq_no, Outcome::Applied)
                    }
                } else {
                    let bytes = match page_blob(hub, vault, &plan.rev)? {
                        Blob::Bytes(bytes) => bytes,
                        Blob::TooLarge => {
                            results.push(rejected(
                                seq_no,
                                "over_limit",
                                format!("the page is over {MAX_PAGE_BYTES} bytes"),
                            ));
                            continue;
                        }
                        Blob::Missing => {
                            results.push(rejected(
                                seq_no,
                                "blob_missing",
                                format!("{} is no longer on the hub", plan.rev),
                            ));
                            continue;
                        }
                    };
                    let out = vault.write(WriteRequest {
                        path: plan.to.clone(),
                        base: None,
                        change: Change::Replace { bytes },
                        writer: writer.to_owned(),
                        resolves: Vec::new(),
                        snapshot: Snapshot::IfDue,
                        on_conflict: OnConflict::Copy,
                        tag: Some(tag.to_owned()),
                        conflict_name: None,
                    });
                    from_write(seq_no, &out, true)
                }
            }
        });
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Temp;
    use super::*;
    use basa_core::ops::revision_of;
    use std::fs;

    fn line(kind: Kind, path: &str, old: Option<&str>, new: Option<&str>) -> CommitLine {
        CommitLine {
            phase: basa_vault::journal::Phase::Commit,
            t: 1,
            path: path.to_owned(),
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
            kind,
            writer: "mac".to_owned(),
            op: "dev:1".to_owned(),
        }
    }

    #[test]
    fn the_journal_settles_a_put_from_a_commit_line_or_from_an_intent_whose_file_is_on_disk() {
        let dir = Temp::new();
        let bytes = b"merged bytes";
        let rev = revision_of(bytes);
        let mut journaled = Journaled::default();
        // nothing tagged: nothing landed, the op is applied again
        assert_eq!(journaled.landed(&dir.0), None);
        // an intent whose file is not there: the write did not get to its rename
        journaled
            .intents
            .push(line(Kind::Merged, "A.md", Some("old"), Some(&rev)));
        assert_eq!(journaled.landed(&dir.0), None);
        // the rename happened and the commit line did not: the file decides
        dir.write("A.md", bytes);
        let landed = journaled
            .landed(&dir.0)
            .expect("the file holds the intent's new revision");
        assert_eq!(
            (landed.kind, landed.path.as_str(), landed.rev.as_str()),
            (Kind::Merged, "A.md", rev.as_str())
        );
        let result = landed_result(&dir.0, 1, "A.md", false, &landed);
        assert_eq!(
            (
                result.outcome,
                result.path.as_deref(),
                result.rev.as_deref()
            ),
            (Outcome::Merged, Some("A.md"), Some(rev.as_str()))
        );
        // an intent whose file holds other bytes did not land
        fs::write(dir.0.join("A.md"), b"someone else").unwrap();
        assert_eq!(journaled.landed(&dir.0), None);
        // a commit line is enough, whatever the file holds now; a conflict copy outranks the page line
        journaled.committed.push(line(
            Kind::ConflictCopy,
            "Plan (conflict mac 2026-11-14 100000).md",
            None,
            Some("copyrev"),
        ));
        journaled
            .committed
            .push(line(Kind::Applied, "Plan.md", Some("a"), Some("b")));
        let landed = journaled.landed(&dir.0).unwrap();
        assert_eq!(landed.kind, Kind::ConflictCopy);
        dir.write("Plan.md", b"hub bytes");
        let result = landed_result(&dir.0, 1, "Plan.md", false, &landed);
        assert_eq!(result.outcome, Outcome::Conflict);
        assert_eq!(
            result.conflict_file.as_deref(),
            Some("Plan (conflict mac 2026-11-14 100000).md")
        );
        assert_eq!(result.rev, Some(revision_of(b"hub bytes")));
        assert_eq!(result.path.as_deref(), Some("Plan.md"));
    }
}
