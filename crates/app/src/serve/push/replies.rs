use basa_core::ops::{Outcome as WriteOutcomeKind, WriteOutcome};
use basa_sync::protocol::{Op, OpResult, Outcome};
use basa_vault::sync_ops::SyncMoveResult;

use crate::door::replies::code_str;

pub(super) fn blank(seq_no: u64, outcome: Outcome) -> OpResult {
    OpResult {
        seq_no,
        outcome,
        path: None,
        rev: None,
        conflict_file: None,
        restored: false,
        code: None,
        message: None,
    }
}

pub(super) fn rejected(seq_no: u64, code: &str, message: impl Into<String>) -> OpResult {
    OpResult {
        code: Some(code.to_owned()),
        message: Some(message.into()),
        ..blank(seq_no, Outcome::Rejected)
    }
}

pub(super) fn skipped(seq_no: u64) -> OpResult {
    OpResult {
        code: Some("skipped".to_owned()),
        message: Some(
            "an earlier op on the same item failed in this push; plan it again".to_owned(),
        ),
        ..blank(seq_no, Outcome::Skipped)
    }
}

/// One result per entry the op answers for: one for a `put` or `delete`, one per move for `moves`.
fn answer_count(op: &Op) -> usize {
    match op {
        Op::Moves { moves, .. } => moves.len().max(1),
        _ => 1,
    }
}

pub(super) fn each(op: &Op, make: impl Fn() -> OpResult) -> Vec<OpResult> {
    (0..answer_count(op)).map(|_| make()).collect()
}

fn outcome_of(outcome: WriteOutcomeKind) -> Outcome {
    match outcome {
        WriteOutcomeKind::Applied => Outcome::Applied,
        WriteOutcomeKind::Merged => Outcome::Merged,
        WriteOutcomeKind::Conflict => Outcome::Conflict,
        WriteOutcomeKind::Rejected => Outcome::Rejected,
    }
}

pub(super) fn from_write(seq_no: u64, out: &WriteOutcome, restored: bool) -> OpResult {
    let outcome = outcome_of(out.outcome);
    let conflict_file = out.conflict.as_ref().and_then(|c| c.file.clone());
    let (code, message) = match outcome {
        Outcome::Rejected => (
            out.code.map(|c| code_str(c).to_owned()).or_else(|| Some("internal".to_owned())),
            out.message.clone(),
        ),
        Outcome::Conflict => (
            Some("conflict".to_owned()),
            Some(match (&conflict_file, out.message.as_ref()) {
                (_, Some(message)) => message.clone(),
                (Some(copy), None) => format!("both sides changed; the hub kept its version and wrote yours as {copy}"),
                (None, None) => "the item changed on the hub since the base; the edit wins and nothing was removed".to_owned(),
            }),
        ),
        _ => (None, None),
    };
    OpResult {
        seq_no,
        outcome,
        path: Some(out.path.clone()),
        rev: out.revision.clone(),
        conflict_file,
        restored,
        code,
        message,
    }
}

pub(super) fn from_move(seq_no: u64, result: &SyncMoveResult) -> OpResult {
    let outcome = outcome_of(result.outcome);
    let (code, message) = match outcome {
        Outcome::Rejected => (
            result
                .code
                .map(|c| code_str(c).to_owned())
                .or_else(|| Some("internal".to_owned())),
            result.message.clone(),
        ),
        Outcome::Conflict => (
            Some("conflict".to_owned()),
            result.message.clone().or_else(|| result.reason.clone()),
        ),
        _ => (None, None),
    };
    OpResult {
        seq_no,
        outcome,
        path: Some(result.path.clone()),
        rev: result.revision.clone(),
        conflict_file: None,
        restored: false,
        code,
        message,
    }
}

pub(super) fn aborted(seq_no: u64) -> OpResult {
    rejected(
        seq_no,
        "conflict",
        "not moved: another move of the group could not be made, so none was",
    )
}
