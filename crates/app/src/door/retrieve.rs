//! The retrieval tools of the command line and MCP: `basa_vault::retrieval::call` over what this door may read.

use super::Door;
use super::args::{local_date, now_ms};
use super::replies::Failure;
use basa_vault::retrieval::access::Scope;
use basa_vault::retrieval::call::{Clock, call};
use basa_vault::retrieval::{Reader, RetrievalError};
use serde_json::{Map, Value};

impl From<RetrievalError> for Failure {
    fn from(error: RetrievalError) -> Self {
        Failure {
            code: error.code,
            reason: error.reason.to_owned(),
            message: error.message,
            detail: error.detail,
        }
    }
}

impl Door {
    /// The scope is the door's own; no argument reaches it.
    pub(super) fn retrieve(&self, tool: &str, m: &Map<String, Value>) -> Result<Value, Failure> {
        let clock = Clock {
            today: local_date()?,
            now: now_ms(),
        };
        let scope = Scope::agent();
        let view = scope.view(&self.vault);
        Ok(call(&Reader::new(&view), tool, m.clone(), &clock)?)
    }
}
