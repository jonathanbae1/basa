//! The hub's receipts (acknowledgement and replay).
//!
//! For every op of a device the hub keeps `<hub state>/sync/receipts/<device>/<seq_no>.json`:
//! an `intent` record written and `fsync`ed before the op is applied, and a `done` record, with the
//! result, written and `fsync`ed after it. A replay of `(device, seq_no)` is answered from the file:
//! the recorded result for `done`, "resume" for an `intent` without `done`, and a refusal when the
//! op's digest differs from the recorded one (a client bug, nothing is applied). A receipt is
//! deleted only when the device's `acked_through` covers it; the highest `acked_through` is kept
//! beside the receipts so that a late replay of a deleted receipt is refused, not applied twice.

use super::files::{sha256_hex, sync_dir, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Intent,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Receipt {
    pub seq_no: u64,
    /// SHA-256 of the op's canonical JSON ([`digest_of`]).
    pub digest: String,
    pub phase: Phase,
    /// Everything the op will name on disk, decided before the write (resolved path, the conflict
    /// copy's name, the rename map of a `moves` group).
    pub target: Value,
    /// Present from `done` on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

/// What `begin` found for `(device, seq_no)`.
#[derive(Debug, Clone, PartialEq)]
pub enum Begin {
    /// Nothing was recorded: the intent is now written, apply the op.
    Fresh,
    /// Applied before: answer with `receipt.result`, apply nothing.
    Done(Receipt),
    /// The hub stopped after the intent and before `done`: settle it from the journal.
    Resume(Receipt),
    /// The same `(device, seq_no)` with a different op: reject `invalid`, apply nothing.
    DigestMismatch { recorded: String },
    /// The device already acknowledged this op and its receipt is gone: it must not be applied.
    Acknowledged,
}

/// The canonical JSON of `value`: keys sorted at every level, no whitespace.
pub fn canonical_json(value: &Value) -> String {
    fn write(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (index, key) in keys.into_iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&Value::String(key.clone()).to_string());
                    out.push(':');
                    write(&map[key], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    write(value, &mut out);
    out
}

pub fn digest_of(op: &Value) -> String {
    sha256_hex(canonical_json(op).as_bytes())
}

pub struct Receipts {
    root: PathBuf,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

impl Receipts {
    pub fn new(root: PathBuf) -> Receipts {
        Receipts { root }
    }

    /// A device id is hex made by the token file; anything else could name another directory.
    fn device_dir(&self, device: &str) -> io::Result<PathBuf> {
        if device.is_empty() || device.len() > 64 || !device.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid(format!("{device:?} is not a device id")));
        }
        Ok(self.root.join(device))
    }

    fn receipt_path(dir: &Path, seq_no: u64) -> PathBuf {
        dir.join(format!("{seq_no:020}.json"))
    }

    fn acked_path(dir: &Path) -> PathBuf {
        dir.join("acked_through")
    }

    fn read(path: &Path) -> io::Result<Option<Receipt>> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {e}", path.display()),
                )
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write(path: &Path, receipt: &Receipt) -> io::Result<()> {
        let mut text = serde_json::to_string(receipt).map_err(io::Error::other)?;
        text.push('\n');
        write_atomic(path, text.as_bytes())
    }

    /// The `acked_through` recorded for the device: every `seq_no` up to it is acknowledged.
    pub fn acknowledged(&self, device: &str) -> io::Result<u64> {
        let dir = self.device_dir(device)?;
        match fs::read_to_string(Self::acked_path(&dir)) {
            Ok(text) => text.trim().parse().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "acked_through is not a number")
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e),
        }
    }

    /// Looks `(device, seq_no)` up and, when it is new, writes its `intent` (`fsync`ed) before
    /// returning [`Begin::Fresh`]; the caller applies the op only after that.
    pub fn begin(
        &self,
        device: &str,
        seq_no: u64,
        digest: &str,
        target: Value,
    ) -> io::Result<Begin> {
        let dir = self.device_dir(device)?;
        let path = Self::receipt_path(&dir, seq_no);
        if let Some(receipt) = Self::read(&path)? {
            return Ok(if receipt.digest != digest {
                Begin::DigestMismatch {
                    recorded: receipt.digest,
                }
            } else if receipt.phase == Phase::Done {
                Begin::Done(receipt)
            } else {
                Begin::Resume(receipt)
            });
        }
        if seq_no <= self.acknowledged(device)? {
            return Ok(Begin::Acknowledged);
        }
        fs::create_dir_all(&dir)?;
        Self::write(
            &path,
            &Receipt {
                seq_no,
                digest: digest.to_string(),
                phase: Phase::Intent,
                target,
                result: None,
            },
        )?;
        Ok(Begin::Fresh)
    }

    /// Records the result of an applied op: `intent` becomes `done` (`fsync`ed). Completing a
    /// receipt that is already `done` returns it unchanged.
    pub fn complete(&self, device: &str, seq_no: u64, result: Value) -> io::Result<Receipt> {
        let dir = self.device_dir(device)?;
        let path = Self::receipt_path(&dir, seq_no);
        let Some(mut receipt) = Self::read(&path)? else {
            return Err(invalid(format!("no intent recorded for {device}:{seq_no}")));
        };
        if receipt.phase == Phase::Done {
            return Ok(receipt);
        }
        receipt.phase = Phase::Done;
        receipt.result = Some(result);
        Self::write(&path, &receipt)?;
        Ok(receipt)
    }

    pub fn get(&self, device: &str, seq_no: u64) -> io::Result<Option<Receipt>> {
        Self::read(&Self::receipt_path(&self.device_dir(device)?, seq_no))
    }

    /// The device has the results through `seq_no`: record that, then delete those receipts.
    /// Returns how many receipt files were deleted. A smaller `acked_through` changes nothing.
    pub fn acked_through(&self, device: &str, seq_no: u64) -> io::Result<usize> {
        let dir = self.device_dir(device)?;
        if seq_no <= self.acknowledged(device)? {
            return Ok(0);
        }
        fs::create_dir_all(&dir)?;
        write_atomic(&Self::acked_path(&dir), seq_no.to_string().as_bytes())?;
        let mut removed = 0;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(number) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            if number <= seq_no {
                fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
        sync_dir(&dir)?;
        Ok(removed)
    }

    /// The receipts of the device with a `seq_no` up to `seq_no`, in any phase (the sweep of
    /// `incoming/` reads what they name before `acked_through` deletes them).
    pub fn through(&self, device: &str, seq_no: u64) -> io::Result<Vec<Receipt>> {
        let dir = self.device_dir(device)?;
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut found = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let number = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse::<u64>().ok());
            if number.is_some_and(|n| n <= seq_no)
                && let Some(receipt) = Self::read(&path)?
            {
                found.push(receipt);
            }
        }
        found.sort_by_key(|r| r.seq_no);
        Ok(found)
    }

    /// Every receipt with an `intent` and no `done`, across devices: what hub start settles.
    pub fn pending(&self) -> io::Result<Vec<(String, Receipt)>> {
        let mut found = Vec::new();
        let devices = match fs::read_dir(&self.root) {
            Ok(devices) => devices,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
            Err(e) => return Err(e),
        };
        for device in devices {
            let device = device?;
            let Some(name) = device.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !device.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(device.path())? {
                let path = entry?.path();
                if path.extension().is_none_or(|e| e != "json") {
                    continue;
                }
                // a receipt that cannot be read is left as it is: the hub keeps serving the other
                // devices, and a replay of that op fails loudly (`get`) instead of being applied blind
                match Self::read(&path) {
                    Ok(Some(receipt)) if receipt.phase == Phase::Intent => {
                        found.push((name.clone(), receipt));
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!(
                        "basa serve: {}: not readable, left alone: {error}",
                        path.display()
                    ),
                }
            }
        }
        found.sort_by(|a, b| (&a.0, a.1.seq_no).cmp(&(&b.0, b.1.seq_no)));
        Ok(found)
    }

    /// Deletes every receipt of the device, with its `acked_through` (`device remove`).
    pub fn remove_device(&self, device: &str) -> io::Result<()> {
        let dir = self.device_dir(device)?;
        match fs::remove_dir_all(&dir) {
            Ok(()) => sync_dir(&self.root),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::random_hex;
    use super::*;
    use serde_json::json;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Temp {
            let path =
                std::env::temp_dir().join(format!("basa-receipts-{}", random_hex(6).unwrap()));
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const DEVICE: &str = "0a1b2c3d";

    fn op(n: u64) -> Value {
        json!({ "kind": "put", "seq_no": n, "path": "A.md", "rev": "r" })
    }

    #[test]
    fn the_digest_does_not_depend_on_key_order() {
        let a = json!({ "b": 1, "a": { "y": [1, 2], "x": null } });
        let b = json!({ "a": { "x": null, "y": [1, 2] }, "b": 1 });
        assert_eq!(canonical_json(&a), r#"{"a":{"x":null,"y":[1,2]},"b":1}"#);
        assert_eq!(digest_of(&a), digest_of(&b));
        assert_ne!(digest_of(&a), digest_of(&json!({ "a": 1, "b": 1 })));
    }

    #[test]
    fn a_replay_after_done_returns_the_first_result_and_applies_nothing() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        let digest = digest_of(&op(1));
        assert_eq!(
            receipts
                .begin(DEVICE, 1, &digest, json!({ "path": "A.md" }))
                .unwrap(),
            Begin::Fresh
        );
        let done = receipts
            .complete(DEVICE, 1, json!({ "outcome": "applied", "rev": "r1" }))
            .unwrap();
        assert_eq!(done.phase, Phase::Done);
        // a fresh store over the same directory is the hub after a restart
        let again = Receipts::new(dir.0.clone());
        match again
            .begin(DEVICE, 1, &digest, json!({ "path": "other" }))
            .unwrap()
        {
            Begin::Done(receipt) => {
                assert_eq!(
                    receipt.result,
                    Some(json!({ "outcome": "applied", "rev": "r1" }))
                );
                assert_eq!(
                    receipt.target,
                    json!({ "path": "A.md" }),
                    "the first target stands"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_intent_without_done_is_resumed_and_listed_as_pending() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        let digest = digest_of(&op(7));
        receipts
            .begin(
                DEVICE,
                7,
                &digest,
                json!({ "copy": "A (conflict mac 20261114 100000).md" }),
            )
            .unwrap();
        let again = Receipts::new(dir.0.clone());
        match again.begin(DEVICE, 7, &digest, json!(null)).unwrap() {
            Begin::Resume(receipt) => assert_eq!(
                receipt.target,
                json!({ "copy": "A (conflict mac 20261114 100000).md" }),
                "the copy name fixed at the first receipt survives the restart"
            ),
            other => panic!("{other:?}"),
        }
        let pending = again.pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!((pending[0].0.as_str(), pending[0].1.seq_no), (DEVICE, 7));
        again
            .complete(DEVICE, 7, json!({ "outcome": "merged" }))
            .unwrap();
        assert!(again.pending().unwrap().is_empty());
    }

    #[test]
    fn an_unreadable_receipt_is_left_alone_and_the_others_are_still_listed() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        receipts
            .begin(DEVICE, 2, &digest_of(&op(2)), json!(null))
            .unwrap();
        fs::write(dir.0.join(DEVICE).join("00000000000000000001.json"), "{}").unwrap();
        let pending = receipts.pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].1.seq_no, 2);
        assert!(
            receipts.get(DEVICE, 1).is_err(),
            "a replay of the damaged op is an error, not a blind second apply"
        );
    }

    #[test]
    fn a_different_digest_for_the_same_seq_no_is_refused_in_both_phases() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        let first = digest_of(&op(1));
        let other = digest_of(&json!({ "kind": "delete", "seq_no": 1 }));
        receipts.begin(DEVICE, 1, &first, json!(null)).unwrap();
        assert_eq!(
            receipts.begin(DEVICE, 1, &other, json!(null)).unwrap(),
            Begin::DigestMismatch {
                recorded: first.clone()
            }
        );
        receipts.complete(DEVICE, 1, json!({})).unwrap();
        assert_eq!(
            receipts.begin(DEVICE, 1, &other, json!(null)).unwrap(),
            Begin::DigestMismatch { recorded: first }
        );
    }

    #[test]
    fn acked_through_deletes_up_to_it_and_a_late_replay_is_not_applied() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        for n in 1..=4 {
            receipts
                .begin(DEVICE, n, &digest_of(&op(n)), json!(null))
                .unwrap();
            receipts.complete(DEVICE, n, json!({ "n": n })).unwrap();
        }
        assert_eq!(receipts.acked_through(DEVICE, 2).unwrap(), 2);
        assert!(receipts.get(DEVICE, 2).unwrap().is_none());
        assert!(receipts.get(DEVICE, 3).unwrap().is_some());
        assert_eq!(receipts.acknowledged(DEVICE).unwrap(), 2);
        assert_eq!(
            receipts
                .begin(DEVICE, 2, &digest_of(&op(2)), json!(null))
                .unwrap(),
            Begin::Acknowledged,
            "a deleted receipt is never answered by applying the op again"
        );
        assert_eq!(
            receipts.acked_through(DEVICE, 1).unwrap(),
            0,
            "it never goes back"
        );
        assert_eq!(receipts.acknowledged(DEVICE).unwrap(), 2);
        assert!(matches!(
            receipts
                .begin(DEVICE, 3, &digest_of(&op(3)), json!(null))
                .unwrap(),
            Begin::Done(_)
        ));
    }

    #[test]
    fn a_device_is_isolated_from_the_others_and_removed_with_its_receipts() {
        let dir = Temp::new();
        let receipts = Receipts::new(dir.0.clone());
        let digest = digest_of(&op(1));
        receipts.begin("aa", 1, &digest, json!(null)).unwrap();
        receipts.begin("bb", 1, &digest, json!(null)).unwrap();
        receipts.remove_device("aa").unwrap();
        assert!(receipts.get("aa", 1).unwrap().is_none());
        assert!(receipts.get("bb", 1).unwrap().is_some());
        assert_eq!(
            receipts.begin("aa", 1, &digest, json!(null)).unwrap(),
            Begin::Fresh
        );
        assert!(receipts.begin("../x", 1, &digest, json!(null)).is_err());
        assert!(receipts.begin("", 1, &digest, json!(null)).is_err());
    }
}
