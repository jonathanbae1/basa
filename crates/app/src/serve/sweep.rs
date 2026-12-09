//! The sweep of `<hub state>/sync/incoming/`: uploaded blobs that no op can need any more are deleted,
//! so that the hub's disk does not grow without bound.
//!
//! A blob `<rev>` is deleted when no receipt in the `intent` phase references it (that op still has to
//! be applied or settled from it) and one of these holds:
//! * the op that consumed it is acknowledged: its receipt was just deleted by `acked_through`, and the
//!   blob is named by it;
//! * it is older than [`BLOB_TTL`]: a device may upload and then stop before it pushes. An upload of a
//!   revision that is already there refreshes its modification time (`blob_put`), so a device that
//!   uploads again is not caught by an old file.
//!
//! A `<rev>.part` file older than [`PART_TTL`] whose upload is not running is the leftover of a hub
//! that stopped while it received it, and is deleted.
//!
//! The sweep runs at hub start and after each push request, never under the vault mutex. A blob that a
//! request is about to plan an op from, and that is deleted in the same moment, makes that op
//! `blob_missing`; the device uploads it again.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use basa_sync::protocol::Op;

use super::hub::Hub;
use super::receipts::Receipts;
use crate::door::args::is_revision;

pub const BLOB_TTL: Duration = Duration::from_hours(24);
pub const PART_TTL: Duration = Duration::from_hours(1);

/// Every revision an op names: the content it writes and the base it was made from.
fn op_revs(op: &Op) -> Vec<String> {
    match op {
        Op::Put { put, .. } => put.base.iter().cloned().chain([put.rev.clone()]).collect(),
        Op::Delete { delete, .. } => vec![delete.base.clone()],
        Op::Moves { moves, .. } => moves
            .iter()
            .flat_map(|m| [m.base.clone(), m.rev.clone()])
            .collect(),
    }
}

/// The revisions named by a receipt's target, `None` when the target is not an op the hub wrote.
fn target_revs(target: &serde_json::Value) -> Option<Vec<String>> {
    let op: Op = serde_json::from_value(target.get("op")?.clone()).ok()?;
    Some(op_revs(&op))
}

/// The revisions named by the receipts of `device` up to `through`, to be read before
/// `acked_through` deletes them.
pub fn revs_through(receipts: &Receipts, device: &str, through: u64) -> HashSet<String> {
    match receipts.through(device, through) {
        Ok(found) => found
            .iter()
            .filter_map(|r| target_revs(&r.target))
            .flatten()
            .collect(),
        Err(error) => {
            eprintln!(
                "basa serve: cannot read the receipts to be acknowledged, their blobs wait for the age limit: {error}"
            );
            HashSet::new()
        }
    }
}

fn older_than(path: &Path, limit: Duration) -> io::Result<bool> {
    let modified = fs::metadata(path)?.modified()?;
    Ok(SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age >= limit))
}

/// Deletes what can go from `incoming`; returns how many files were deleted. `claimed` are the
/// revisions being uploaded now, `acked` the revisions named by receipts that were just acknowledged.
pub fn sweep_dir(
    incoming: &Path,
    receipts: &Receipts,
    claimed: &HashSet<String>,
    acked: &HashSet<String>,
) -> io::Result<usize> {
    let mut needed: HashSet<String> = HashSet::new();
    for (device, receipt) in receipts.pending()? {
        let Some(revs) = target_revs(&receipt.target) else {
            // an intent whose op cannot be read may need any blob: keep them all
            return Err(io::Error::other(format!(
                "the intent {device}:{} does not name its op; nothing was deleted",
                receipt.seq_no
            )));
        };
        needed.extend(revs);
    }
    let mut removed = 0;
    for entry in fs::read_dir(incoming)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        let delete = if let Some(rev) = name.strip_suffix(".part") {
            is_revision(rev) && !claimed.contains(rev) && older_than(&path, PART_TTL)?
        } else if is_revision(name) {
            !needed.contains(name) && (acked.contains(name) || older_than(&path, BLOB_TTL)?)
        } else {
            false
        };
        if delete {
            match fs::remove_file(&path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(removed)
}

/// The sweep of the hub's `incoming/`. A failure is reported and costs nothing but disk until the
/// next run.
pub fn sweep(hub: &Hub, acked: &HashSet<String>) {
    let claimed = hub
        .uploads
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    match sweep_dir(&hub.dirs.incoming(), &hub.receipts, &claimed, acked) {
        Ok(0) => {}
        Ok(count) => eprintln!("basa serve: swept {count} file(s) from incoming/"),
        Err(error) => eprintln!("basa serve: incoming/ was not swept: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::files::{random_hex, sha256_hex};
    use crate::serve::receipts::digest_of;
    use serde_json::json;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Temp {
            let path = std::env::temp_dir().join(format!("basa-sweep-{}", random_hex(6).unwrap()));
            fs::create_dir_all(path.join("incoming")).unwrap();
            fs::create_dir_all(path.join("receipts")).unwrap();
            Temp(path)
        }

        fn incoming(&self) -> PathBuf {
            self.0.join("incoming")
        }

        fn receipts(&self) -> Receipts {
            Receipts::new(self.0.join("receipts"))
        }

        /// A blob file of `age` ago; returns its revision.
        fn blob(&self, bytes: &[u8], suffix: &str, age: Duration) -> String {
            let rev = sha256_hex(bytes);
            let path = self.incoming().join(format!("{rev}{suffix}"));
            fs::write(&path, bytes).unwrap();
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
            rev
        }

        fn has(&self, rev: &str, suffix: &str) -> bool {
            self.incoming().join(format!("{rev}{suffix}")).exists()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const DEVICE: &str = "0a1b2c3d";
    const DAY: Duration = Duration::from_hours(24);

    fn put_target(rev: &str) -> serde_json::Value {
        json!({
            "op": { "op": "put", "seq_no": 1, "item": { "path": "a.png" }, "path": "a.png", "base": null, "rev": rev },
            "writer": "mac",
            "received_ms": 0,
            "plan": { "kind": "answer", "results": [] },
        })
    }

    fn sweep_all(t: &Temp, acked: &HashSet<String>) -> usize {
        sweep_dir(&t.incoming(), &t.receipts(), &HashSet::new(), acked).unwrap()
    }

    #[test]
    fn a_blob_named_by_an_acknowledged_op_goes_whatever_its_age() {
        let t = Temp::new();
        let consumed = t.blob(b"consumed", "", Duration::from_secs(5));
        let other = t.blob(b"other", "", Duration::from_secs(5));
        let acked: HashSet<String> = [consumed.clone()].into();
        assert_eq!(sweep_all(&t, &acked), 1);
        assert!(!t.has(&consumed, "") && t.has(&other, ""));
    }

    #[test]
    fn an_unconsumed_blob_is_kept_for_a_day_and_then_goes() {
        let t = Temp::new();
        let young = t.blob(
            b"young",
            "",
            DAY.checked_sub(Duration::from_secs(600)).unwrap(),
        );
        let old = t.blob(b"old", "", DAY + Duration::from_secs(600));
        assert_eq!(sweep_all(&t, &HashSet::new()), 1);
        assert!(t.has(&young, "") && !t.has(&old, ""));
    }

    #[test]
    fn a_blob_a_pending_intent_names_is_kept_however_old_and_even_when_acknowledged() {
        let t = Temp::new();
        let wanted = t.blob(b"wanted", "", 10 * DAY);
        let unrelated = t.blob(b"unrelated", "", 10 * DAY);
        let receipts = t.receipts();
        receipts
            .begin(
                DEVICE,
                1,
                &digest_of(&json!({ "n": 1 })),
                put_target(&wanted),
            )
            .unwrap();
        let acked: HashSet<String> = [wanted.clone()].into();
        assert_eq!(sweep_all(&t, &acked), 1);
        assert!(t.has(&wanted, "") && !t.has(&unrelated, ""));
        // once the op is done nothing needs the blob any more
        receipts.complete(DEVICE, 1, json!([])).unwrap();
        assert_eq!(sweep_all(&t, &HashSet::new()), 1);
        assert!(!t.has(&wanted, ""));
    }

    #[test]
    fn a_part_file_goes_after_an_hour_unless_its_upload_is_running() {
        let t = Temp::new();
        let stale = t.blob(b"stale", ".part", Duration::from_hours(2));
        let fresh = t.blob(b"fresh", ".part", Duration::from_secs(600));
        let running = t.blob(b"running", ".part", Duration::from_hours(2));
        let claimed: HashSet<String> = [running.clone()].into();
        assert_eq!(
            sweep_dir(&t.incoming(), &t.receipts(), &claimed, &HashSet::new()).unwrap(),
            1
        );
        assert!(!t.has(&stale, ".part") && t.has(&fresh, ".part") && t.has(&running, ".part"));
    }

    #[test]
    fn an_intent_that_names_no_op_stops_the_sweep_before_anything_is_deleted() {
        let t = Temp::new();
        let old = t.blob(b"old", "", 10 * DAY);
        t.receipts()
            .begin(DEVICE, 1, &digest_of(&json!({ "n": 1 })), json!(null))
            .unwrap();
        assert!(
            sweep_dir(
                &t.incoming(),
                &t.receipts(),
                &HashSet::new(),
                &HashSet::new()
            )
            .is_err()
        );
        assert!(t.has(&old, ""));
    }

    #[test]
    fn the_revisions_of_every_kind_of_op_are_named() {
        let rev = |c: char| c.to_string().repeat(64);
        let put: Op = serde_json::from_value(json!({ "op": "put", "seq_no": 1, "item": { "id": "p" }, "path": "A.md", "base": rev('a'), "rev": rev('b') })).unwrap();
        assert_eq!(op_revs(&put), vec![rev('a'), rev('b')]);
        let del: Op = serde_json::from_value(
            json!({ "op": "delete", "seq_no": 2, "item": { "id": "p" }, "base": rev('c') }),
        )
        .unwrap();
        assert_eq!(op_revs(&del), vec![rev('c')]);
        let mv: Op = serde_json::from_value(json!({ "op": "moves", "seq_no": 3, "moves": [
            { "item": { "id": "p" }, "from": "A.md", "to": "B.md", "base": rev('d'), "rev": rev('e') } ] })).unwrap();
        assert_eq!(op_revs(&mv), vec![rev('d'), rev('e')]);
    }
}
