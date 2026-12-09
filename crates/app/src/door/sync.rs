//! The device-local sync hold.

use super::Door;
use super::args::{arg_int, arg_str};
use super::replies::{Failure, to_json};
use basa_core::ops::RejectCode;
use basa_sync::hold::{self, HoldError};
use serde_json::{Map, Value, json};
use std::path::Path;

impl Door {
    fn hold_state_dir(&self) -> Result<&Path, Failure> {
        if self.hub {
            return Err(Failure::invalid(
                "not_supported",
                "the hub has no sync hold: a hold pauses one device's sync; take it on the device where the \
job runs",
            ));
        }
        Ok(self.vault.state_dir())
    }

    pub(super) fn sync_hold(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let state_dir = self.hold_state_dir()?;
        let reason = arg_str(m, "reason").unwrap_or_default().trim();
        if reason.is_empty() {
            return Err(Failure::bad_argument(
                "reason",
                "reason must say what the job is",
            ));
        }
        let minutes = arg_int(m, "minutes").map_or(hold::DEFAULT_MINUTES, |n| n as u64);
        let now = hold::now_ms();
        let taken = hold::take(
            state_dir,
            &self.writer,
            reason,
            minutes,
            now,
            hold::LOCK_WAIT,
        )
        .map_err(hold_failure)?;
        Ok(json!({ "hold": to_json(&taken.status(now)) }))
    }

    pub(super) fn sync_release(&self) -> Result<Value, Failure> {
        let state_dir = self.hold_state_dir()?;
        let released = hold::release(state_dir, &self.writer, hold::now_ms(), hold::LOCK_WAIT)
            .map_err(hold_failure)?;
        Ok(json!({ "released": released.map(|h| to_json(&h)) }))
    }
}

/// A `Failure` for a sync hold that could not be taken or released.
pub fn hold_failure(error: HoldError) -> Failure {
    match error {
        HoldError::Held(status) => {
            let h = &status.hold;
            let message = if status.expired {
                format!(
                    "the sync hold of {} ({:?}) expired, so sync stays paused until the person releases it \
(`basa sync --release true`); it can no longer be extended or released by its holder",
                    h.holder, h.reason
                )
            } else {
                format!(
                    "sync is held by {} ({:?}); never release another writer's hold: wait for it, or ask the \
person",
                    h.holder, h.reason
                )
            };
            Failure::new(RejectCode::LockTimeout, "held", message).with("hold", to_json(&status))
        }
        HoldError::Busy => Failure::new(
            RejectCode::LockTimeout,
            "cycle_running",
            format!(
                "a sync cycle kept running for {} s; nothing was changed, try again",
                hold::LOCK_WAIT.as_secs()
            ),
        ),
        HoldError::Io(error) => Failure::new(RejectCode::Io, "io", error.to_string()),
    }
}
