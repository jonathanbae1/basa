use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use basa_sync::protocol::{Op, OpResult};
use basa_vault::journal::unix_ms;
use basa_vault::session::Vault;
use serde_json::Value;

use super::super::git::Urgency;
use super::super::hub::{Hub, Session};
use super::super::receipts::{Begin, Phase, Receipt, digest_of};
use super::super::tokens::Principal;
use super::PushError;
use super::apply::{Journaled, apply};
use super::plan::{Plan, Target, answer, plan_op};
use super::replies::{each, rejected, skipped};
use super::validation::item_keys;

static INTENTS: AtomicUsize = AtomicUsize::new(0);
static COMMITS: AtomicUsize = AtomicUsize::new(0);

/// `BASA_SERVE_CRASH_AFTER=intent:<n>` or `commit:<n>` aborts the process at the n-th op (counted
/// from 1, in this process) after its `intent` receipt was written, or after it was applied and
/// before its `done` receipt. It exists so that the tests can stop the hub at exactly the points
/// section 6 recovers from; it does nothing when the variable is not set.
fn crash_point(point: &str) {
    let Ok(spec) = std::env::var("BASA_SERVE_CRASH_AFTER") else {
        return;
    };
    let Some((name, n)) = spec.split_once(':') else {
        return;
    };
    let Ok(n) = n.parse::<usize>() else {
        return;
    };
    if name != point {
        return;
    }
    let counter = if point == "intent" {
        &INTENTS
    } else {
        &COMMITS
    };
    if counter.fetch_add(1, Ordering::SeqCst) + 1 == n {
        eprintln!("basa serve: BASA_SERVE_CRASH_AFTER={spec}: aborting");
        std::process::abort();
    }
}

fn results_json(results: &[OpResult]) -> Result<Value, PushError> {
    Ok(serde_json::to_value(results)?)
}

/// Settles an op whose `intent` receipt has no `done`: a `put` from the journal's tagged lines (and
/// applied again when they show nothing landed), anything else by applying it again.
fn settle(
    hub: &Hub,
    vault: &mut Vault,
    device: &str,
    receipt: &Receipt,
) -> Result<Vec<OpResult>, PushError> {
    let target: Target = serde_json::from_value(receipt.target.clone())?;
    let tag = format!("{device}:{}", receipt.seq_no);
    let journaled = match target.plan {
        Plan::Page { .. } | Plan::File { .. } | Plan::Moves { .. } => Journaled::read(vault, &tag)?,
        Plan::Answer { .. } | Plan::Delete { .. } => Journaled::default(),
    };
    let results = apply(hub, vault, &target, &tag, &journaled)?;
    hub.receipts
        .complete(device, receipt.seq_no, results_json(&results)?)?;
    Ok(results)
}

/// Settles every op that has an `intent` and no `done`, before the hub serves anything.
pub(in crate::serve) fn settle_pending(hub: &Hub) -> Result<usize, String> {
    let pending = hub
        .receipts
        .pending()
        .map_err(|e| format!("cannot read the receipts: {e}"))?;
    let count = pending.len();
    for (device, receipt) in pending {
        let mut session = hub.lock();
        let writer = serde_json::from_value::<Target>(receipt.target.clone())
            .map(|t| t.writer)
            .map_err(|e| {
                format!(
                    "the receipt {device}:{} is not readable: {e}",
                    receipt.seq_no
                )
            })?;
        settle(hub, session.door().vault_mut(), &device, &receipt)
            .map_err(|e| format!("cannot settle {device}:{}: {e:?}", receipt.seq_no))?;
        session.changed(&writer, Urgency::Debounced);
        eprintln!(
            "basa serve: settled {device}:{} after a stop",
            receipt.seq_no
        );
    }
    Ok(count)
}

/// Runs one op under the vault mutex. Returns its results and whether it may have changed the vault.
pub(super) fn run_op(
    hub: &Hub,
    session: &mut Session<'_>,
    principal: &Principal,
    op: &Op,
    failed: &HashSet<String>,
) -> Result<(Vec<OpResult>, bool), PushError> {
    let device = principal.device.as_str();
    let seq_no = op.seq_no();
    let digest = digest_of(&serde_json::to_value(op)?);
    if let Some(receipt) = hub.receipts.get(device, seq_no)? {
        if receipt.digest != digest {
            let results = each(op, || {
                rejected(seq_no, "invalid", "this seq_no was used for a different op")
            });
            return Ok((results, false));
        }
        return match receipt.phase {
            Phase::Done => {
                let results = serde_json::from_value(receipt.result.unwrap_or(Value::Null))?;
                Ok((results, false))
            }
            Phase::Intent => Ok((
                settle(hub, session.door().vault_mut(), device, &receipt)?,
                true,
            )),
        };
    }
    if seq_no <= hub.receipts.acknowledged(device)? {
        let results = each(op, || {
            rejected(
                seq_no,
                "invalid",
                "this op was acknowledged already and its receipt is gone",
            )
        });
        return Ok((results, false));
    }
    let received_ms = unix_ms();
    let plan = if item_keys(op).iter().any(|key| failed.contains(key)) {
        answer(each(op, || skipped(seq_no)))
    } else {
        plan_op(
            hub,
            session.door().vault_mut(),
            op,
            &principal.name,
            received_ms,
        )?
    };
    let target = Target {
        op: op.clone(),
        writer: principal.name.clone(),
        received_ms,
        plan,
    };
    match hub
        .receipts
        .begin(device, seq_no, &digest, serde_json::to_value(&target)?)?
    {
        Begin::Fresh => {}
        other => {
            return Err(PushError::Io(format!(
                "the receipt of {device}:{seq_no} changed while it was applied: {other:?}"
            )));
        }
    }
    crash_point("intent");
    let tag = format!("{device}:{seq_no}");
    let results = apply(
        hub,
        session.door().vault_mut(),
        &target,
        &tag,
        &Journaled::default(),
    )?;
    crash_point("commit");
    hub.receipts
        .complete(device, seq_no, results_json(&results)?)?;
    Ok((results, true))
}
