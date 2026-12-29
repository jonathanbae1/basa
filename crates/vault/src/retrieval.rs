//! Reading a vault for an agent: the smallest evidence that answers a question, never whole folders.
//!
//! The command line, the MCP server and the in-app assistant call the same functions here. They differ only in the
//! `access::Scope` they build, which belongs to one request and never comes from a tool's arguments.
//!
//! Each capability is a module of plain functions over a `Reader`. What they share:
//!
//! - A `Reader` is the only way to a page. A page that is missing, trashed or out of scope gives the same error.
//! - Records are checked before they are counted, sorted, grouped or paged, so a total covers permitted records only.
//! - Every item names its evidence as a `SourceRef`, with the revision it was read at.
//! - A list is a `Listing`: what is missing from it is always said (`Gap`), and its cursor cannot be separated from
//!   the exact result it pages through.
//! - Nothing here writes to the vault, and nothing read here lets a caller write: a `SourceRef` never carries a page's
//!   revision, which only a full page read hands out.
//! - No view or scope outlives the call. Relevance search keeps what it derives of pages (`index`), which is never a
//!   grant: each call checks a page before it uses it.

pub mod access;
pub mod budget;
pub mod call;
pub mod database;
mod error;
pub(crate) mod index;
mod listing;
pub mod map;
mod normalize;
pub mod passages;
mod rank;
mod reader;
mod source;

pub use error::{Result, RetrievalError};
pub use index::{IndexState, IndexStatus};
pub use listing::{Fingerprint, Gap, Listing, PageRequest, Skip, Skipped, Window};
pub use reader::{PageText, Reader};
pub use source::{SourceRef, Spot};
