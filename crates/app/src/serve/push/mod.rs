//! The hub's push applier: `POST /v1/push`.
//!
//! Each op of a push is applied under the vault mutex, in `seq_no` order, in four steps:
//!
//! 1. its receipt is looked up (`receipts.rs`): a `done` receipt answers with the recorded result, a
//!    different digest is refused, an `intent` without `done` is settled from the journal;
//! 2. the op is *planned*: the item is resolved to a path on the hub, a conflict copy name is fixed
//!    from the time the hub first received the op, a path taken by another item gets the next free
//!    name. Everything the op will name on disk is the receipt's `target`, together with the op
//!    itself, so that a restart can finish it without the device;
//! 3. the `intent` receipt is written (`fsync`ed), then the op is applied with `tag`
//!    (`<device>:<seq_no>`), which the journal records on every line the op writes;
//! 4. the `done` receipt, with the result, is written (`fsync`ed).
//!
//! [`settle_pending`](operation::settle_pending) runs at hub start, before anything is served, and settles every `intent`
//! without a `done` (section 6): a `put` from the journal's tagged lines (a `commit` line, or an
//! `intent` line whose file is on disk), a `moves` group and a `delete` by applying them again, which
//! is idempotent because each rename and each delete is checked against what is on disk.

mod apply;
mod lookup;
pub(super) mod operation;
mod plan;
mod replies;
pub(super) mod request;
mod validation;

use std::io;

/// Why a push request is refused as a whole (nothing of it is applied unless noted).
#[derive(Debug)]
pub(super) enum PushError {
    /// `409`: the hub has not seen op `missing`, the predecessor of op `seq_no`.
    Predecessor { seq_no: u64, missing: u64 },
    /// `400`: the request is not well formed.
    Invalid(String),
    /// `500`: the hub could not record or apply something. Ops before the failing one are recorded
    /// and answer from their receipts when the device sends the request again.
    Io(String),
}

impl From<io::Error> for PushError {
    fn from(error: io::Error) -> Self {
        PushError::Io(error.to_string())
    }
}

impl From<serde_json::Error> for PushError {
    fn from(error: serde_json::Error) -> Self {
        PushError::Io(format!("receipt: {error}"))
    }
}

#[cfg(test)]
mod test_support {
    use std::fs;
    use std::path::PathBuf;

    use crate::serve::files::random_hex;

    pub(super) struct Temp(pub(super) PathBuf);

    impl Temp {
        pub(super) fn new() -> Temp {
            let path = std::env::temp_dir().join(format!("basa-push-{}", random_hex(6).unwrap()));
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }

        pub(super) fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
