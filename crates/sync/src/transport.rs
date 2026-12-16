//! What the cycle needs from the hub, as a trait. [`crate::http::HttpTransport`] is the
//! one implementation that talks to a real hub; tests implement it over an in-process hub.

use std::fmt;
use std::path::Path;

use std::collections::BTreeMap;

use crate::inbox::{Entry, Fetched};
use crate::protocol::{Manifest, PushReply, PushRequest};

/// Why a request to the hub failed.
#[derive(Debug)]
pub enum TransportError {
    /// `409` from `POST /v1/push`: the hub has not seen an op the pushed ops follow. A distinct error
    /// because the answer is to push again from the oldest op the hub has not acknowledged, not to give up.
    PushOrder(String),
    /// `401` or `403`: the token is missing, unknown, revoked, or not allowed on this route.
    Unauthorized(String),
    /// Any other status the route does not define.
    Status { status: u16, message: String },
    /// The connection or a local file failed.
    Io(String),
    /// The hub's answer could not be understood.
    Protocol(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportError::PushOrder(message) => {
                write!(f, "the hub refused the push order (409): {message}")
            }
            TransportError::Unauthorized(message) => {
                write!(f, "the hub refused the token: {message}")
            }
            TransportError::Status { status, message } => {
                write!(f, "the hub answered {status}: {message}")
            }
            TransportError::Io(message) => write!(f, "cannot reach the hub: {message}"),
            TransportError::Protocol(message) => {
                write!(f, "unexpected answer from the hub: {message}")
            }
        }
    }
}

impl std::error::Error for TransportError {}

pub type Result<T, E = TransportError> = std::result::Result<T, E>;

/// The answer to `GET /v1/blobs/<rev>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlobFetch {
    /// The bytes were written to the destination file.
    Found,
    /// The hub has no file or stored Markdown base with that revision (it changed since the manifest).
    NotFound,
}

/// The hub as the cycle sees it. Blob bodies are files, never buffers, so a large file crosses with bounded memory.
pub trait Transport {
    /// `GET /v1/manifest`. `if_none_match` is a [`crate::protocol::manifest_etag`]; `None` in the answer is `304`.
    fn manifest(&self, if_none_match: Option<&str>) -> Result<Option<Manifest>>;

    /// `GET /v1/blobs/<rev>`, streamed to `dest` (created or truncated). `dest` is left unspecified when the answer
    /// is `NotFound` or an error.
    fn get_blob(&self, rev: &str, dest: &Path) -> Result<BlobFetch>;

    /// `PUT /v1/blobs/<rev>`, streamed from `src`.
    fn put_blob(&self, rev: &str, src: &Path) -> Result<()>;

    /// `POST /v1/push`.
    fn push(&self, request: &PushRequest) -> Result<PushReply>;

    /// `GET /v1/inbox`: the hub's Inbox read state, with `If-None-Match` when `if_none_match` is the `ETag` of a map the
    /// caller holds; `None` is `304`. A transport that has no such route answers as a hub older than it:
    /// `Status { status: 404 }`, which [`crate::inbox::exchange`] reads as "unsupported".
    fn inbox(&self, _if_none_match: Option<&str>) -> Result<Option<Fetched>> {
        Err(TransportError::Status {
            status: 404,
            message: "this hub has no Inbox route".to_owned(),
        })
    }

    /// `POST /v1/inbox`: sends `entries` (at most [`crate::inbox::MAX_REQUEST_ENTRIES`]) and returns the hub's map
    /// after its merge.
    fn inbox_merge(&self, _entries: &BTreeMap<String, Entry>) -> Result<Fetched> {
        Err(TransportError::Status {
            status: 404,
            message: "this hub has no Inbox route".to_owned(),
        })
    }
}
