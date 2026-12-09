use std::collections::HashSet;

use basa_sync::protocol::{Outcome, PushReply, PushRequest};

use super::super::git::Urgency;
use super::super::hub::Hub;
use super::super::sweep;
use super::super::tokens::Principal;
use super::PushError;
use super::operation::run_op;
use super::validation::item_keys;

/// Applies a push request for `principal`'s device. Nothing is applied when the request is not well
/// formed or an op's predecessor was never seen.
pub(in crate::serve) fn push(
    hub: &Hub,
    principal: &Principal,
    request: PushRequest,
) -> Result<PushReply, PushError> {
    let device = principal.device.as_str();
    let mut previous = 0;
    for op in &request.ops {
        let seq_no = op.seq_no();
        if seq_no == 0 || seq_no <= previous {
            return Err(PushError::Invalid(format!(
                "seq_no values start at 1 and rise through the request; {seq_no} follows {previous}"
            )));
        }
        previous = seq_no;
    }
    let acknowledged = hub
        .receipts
        .acknowledged(device)?
        .max(request.acked_through);
    let mut seen_through = None;
    for op in &request.ops {
        let seq_no = op.seq_no();
        let predecessor = seq_no - 1;
        let known = predecessor <= acknowledged
            || seen_through == Some(predecessor)
            || hub.receipts.get(device, predecessor)?.is_some();
        if !known {
            return Err(PushError::Predecessor {
                seq_no,
                missing: predecessor,
            });
        }
        seen_through = Some(seq_no);
    }
    // what the receipts about to be deleted name, read before they are gone
    let acked_revs = if request.acked_through > hub.receipts.acknowledged(device)? {
        sweep::revs_through(&hub.receipts, device, request.acked_through)
    } else {
        HashSet::new()
    };
    hub.receipts.acked_through(device, request.acked_through)?;

    let mut failed: HashSet<String> = HashSet::new();
    let mut results = Vec::new();
    let mut changed = false;
    for op in &request.ops {
        let mut session = hub.lock();
        let (op_results, applied) = run_op(hub, &mut session, principal, op, &failed)?;
        if applied {
            changed |= session.changed(&principal.name, Urgency::Debounced);
        }
        drop(session);
        if op_results
            .iter()
            .any(|r| !matches!(r.outcome, Outcome::Applied | Outcome::Merged))
        {
            failed.extend(item_keys(op));
        }
        results.extend(op_results);
    }
    if changed {
        hub.git.notify(&principal.name, Urgency::Now);
    }
    // outside the vault mutex: the blobs the acknowledged ops consumed, and whatever has aged out
    sweep::sweep(hub, &acked_revs);
    Ok(PushReply { results })
}
