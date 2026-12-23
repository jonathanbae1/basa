//! Why a retrieval failed, in the shape the tool replies already use: `code`, `message` and a `detail` with a `reason`.

use basa_core::ops::RejectCode;
use serde_json::{Map, Value};

pub type Result<T, E = RetrievalError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq)]
pub struct RetrievalError {
    pub code: RejectCode,
    /// `detail.reason`: stable, for programs.
    pub reason: &'static str,
    /// For people. Never names a page the caller did not name first.
    pub message: String,
    /// The other fields of `detail`.
    pub detail: Map<String, Value>,
}

impl RetrievalError {
    pub fn new(code: RejectCode, reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            reason,
            message: message.into(),
            detail: Map::new(),
        }
    }

    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.detail.insert(key.to_owned(), value.into());
        self
    }

    pub fn bad_argument(argument: &str, message: impl Into<String>) -> Self {
        Self::new(RejectCode::Invalid, "bad_argument", message).with("argument", argument)
    }

    /// The one answer for a page that is missing, in the trash or out of scope.
    pub fn no_page(asked: &str) -> Self {
        Self::new(RejectCode::NotFound, "page", format!("no page {asked}"))
    }

    /// The file is not the one the index was built from.
    pub fn page_changed(asked: &str) -> Self {
        Self::new(
            RejectCode::Invalid,
            "page_changed",
            format!("{asked} changed while it was read; read it again"),
        )
    }

    /// The result a cursor pages through is not the result there is now.
    pub fn cursor_stale() -> Self {
        Self::new(
            RejectCode::Invalid,
            "cursor_stale",
            "the results changed since this cursor was made; ask again without it",
        )
        .with("argument", "cursor")
    }
}

impl std::fmt::Display for RetrievalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RetrievalError {}
