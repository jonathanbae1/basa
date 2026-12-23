//! Where a piece of evidence comes from.

use basa_core::ops::{Address, Revision};
use serde::{Deserialize, Serialize};

use crate::read;

/// A citation: a page, the revision it was read at and, when the evidence is only part of the page, where in it.
/// Made by `Reader::source`, which knows what the caller may see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub id: String,
    pub title: String,
    /// Only for a caller that reads the whole workspace: a path spells the titles of the pages above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The `evidence_revision` of the page; `None` for a folder without a page file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<Spot>,
}

impl SourceRef {
    #[must_use]
    pub fn at(mut self, spot: Spot) -> Self {
        self.spot = Some(spot);
        self
    }
}

/// The name evidence gives to the revision it was read at. It tells versions of a page apart, and `budget::read` takes
/// it back. It is not a revision and none can be derived from it, so evidence never serves as the base of a write.
pub(super) fn evidence_revision(revision: &Revision) -> String {
    let digest = read::sha256_hex(format!("evidence {revision}").as_bytes());
    format!("part-{}", &digest[..32])
}

/// A place in a page. It holds for the revision of its `SourceRef`; a block with an `^id` also survives later edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Spot {
    /// A top-level block or a section, in the address form that `read_page` gives and `edit_page` takes.
    Block { block: Address },
    /// A database property of a row, by name.
    Property { name: String },
    /// A line of a meeting's transcript.
    Transcript {
        /// The transcript's own block.
        block: Address,
        /// The line's position in it, from 0.
        line: usize,
        /// The clock written on the line, `m:ss` or `h:mm:ss`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time: Option<String>,
    },
}
