//! The hub's HTTP surface: `/v1/manifest`, `/v1/blobs/<rev>`,
//! `/v1/push`, `/v1/inbox`, `/v1/whoami`, the agent door `/v1/call/<tool>` and `/mcp`.
//!
//! Every route needs a bearer token, checked before the request body is touched. Blob bodies are
//! streamed in both directions and never held whole; JSON bodies are limited.

use std::sync::Arc;

use axum::Extension;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use super::hub::Hub;
use super::inbox::{MergeError, Served};
use super::manifest::is_markdown;
use super::mcp_http;
use super::platform::mtime_ns;
use super::push::{self, PushError};
use super::tokens::Principal;
use crate::door::args::is_revision;
use crate::door::replies::Failure;
use crate::door::table::tool_spec;
use basa_core::ops::hex;
use basa_sync::inbox::Refusal;
use basa_sync::protocol::PushRequest;
use basa_vault::journal::unix_ms;

/// A JSON request body (tool arguments, an MCP message) may be this long; `MAX_INPUT_BYTES` and
/// the other limits are decided by the door, which answers `over_limit`.
const MAX_JSON_BODY: usize = basa_core::envelope::MAX_SCAN_BYTES;

/// A Markdown file this large or smaller is read whole to serve it (`LIM-3`: larger is never read).
const MAX_MARKDOWN_BLOB: u64 = basa_core::envelope::MAX_SCAN_BYTES as u64;
/// A push request (a device's ops, with paths and revisions but no file content) may be this long.
const MAX_PUSH_BODY: usize = 16 * 1024 * 1024;

pub fn router(hub: Arc<Hub>, allow_origins: Vec<HeaderValue>) -> Router {
    let sync = Router::new()
        .route("/v1/manifest", get(manifest))
        .route("/v1/blobs/{rev}", get(blob_get).put(blob_put))
        .route(
            "/v1/push",
            post(push).layer(DefaultBodyLimit::max(MAX_PUSH_BODY)),
        )
        .route(
            "/v1/inbox",
            get(inbox_get)
                .post(inbox_post)
                .layer(DefaultBodyLimit::max(basa_sync::inbox::MAX_REQUEST_BYTES)),
        )
        .layer(middleware::from_fn(deny_agents));
    let door = Router::new()
        .route("/v1/call/{tool}", post(call))
        .route("/mcp", mcp_http::route(allow_origins))
        .layer(DefaultBodyLimit::max(MAX_JSON_BODY));
    Router::new()
        .merge(sync)
        .route("/v1/whoami", get(whoami))
        .merge(door)
        .layer(middleware::from_fn_with_state(hub.clone(), authenticate))
        .with_state(hub)
}

pub(super) fn json_response(status: StatusCode, value: &Value) -> Response {
    let mut response = (status, value.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

pub(super) fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    json_response(status, &json!({ "code": code, "message": message.into() }))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// `401` for a missing, unknown or revoked token, before anything else is read.
async fn authenticate(State(hub): State<Arc<Hub>>, mut request: Request, next: Next) -> Response {
    if let Some(principal) = bearer(request.headers()).and_then(|token| hub.tokens.lookup(token)) {
        request.extensions_mut().insert(principal);
        next.run(request).await
    } else {
        let mut response = error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "a valid bearer token is required",
        );
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        response
    }
}

async fn whoami(Extension(principal): Extension<Principal>) -> Response {
    let kind = if principal.agent { "agent" } else { "device" };
    let mut response = json_response(
        StatusCode::OK,
        &json!({ "writer": principal.name, "kind": kind }),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// An agent token is for the HTTP door; the sync routes belong to devices.
async fn deny_agents(
    Extension(principal): Extension<Principal>,
    request: Request,
    next: Next,
) -> Response {
    if principal.agent {
        return error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "an agent token may use /v1/call and /mcp, not the sync routes",
        );
    }
    next.run(request).await
}

/// Does `If-None-Match` name `etag` (a list, `*` and weak validators included)?
fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    let Some(value) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    value.trim() == "*"
        || value
            .split(',')
            .map(|candidate| candidate.trim().trim_start_matches("W/"))
            .any(|candidate| candidate == etag)
}

async fn manifest(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    let snapshot = hub.snapshot();
    let etag = HeaderValue::from_str(&snapshot.etag).expect("an etag is ASCII");
    if not_modified(&headers, &snapshot.etag) {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        response.headers_mut().insert(header::ETAG, etag);
        return response;
    }
    let mut response = Response::new(Body::from(snapshot.body.clone()));
    response.headers_mut().insert(header::ETAG, etag);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn octets(status: StatusCode, length: u64, body: Body) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    response
}

/// The bytes of `<rev>`: the current file with that revision (a Markdown page is read whole,
/// checked against `<rev>` and kept in the base store, which a later merge needs; any other file
/// is streamed), or else a Markdown revision in the base store. `404` when neither has it any more (it changed since the manifest).
async fn blob_get(State(hub): State<Arc<Hub>>, Path(rev): Path<String>) -> Response {
    if !is_revision(&rev) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "a revision is 64 lowercase hex characters",
        );
    }
    let snapshot = hub.snapshot();
    for file in snapshot
        .files
        .get(&rev)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if is_markdown(&file.path) && file.size <= MAX_MARKDOWN_BLOB {
            let (reader, path, rev) = (hub.clone(), file.path.clone(), rev.clone());
            match tokio::task::spawn_blocking(move || reader.serve_markdown(&path, &rev)).await {
                Ok(Ok(Some(bytes))) => {
                    return octets(StatusCode::OK, bytes.len() as u64, Body::from(bytes));
                }
                Ok(Ok(None)) => continue,
                Ok(Err(e)) => {
                    return error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "io",
                        format!("cannot read the page: {e}"),
                    );
                }
                Err(e) => {
                    return error(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string());
                }
            }
        }
        let Ok(open) = tokio::fs::File::open(hub.root.join(&file.path)).await else {
            continue;
        };
        let Ok(meta) = open.metadata().await else {
            continue;
        };
        // the manifest is a moment ago: a file that looks different is no longer that revision
        if meta.len() != file.size || mtime_ns(&meta) != file.mtime_ns {
            continue;
        }
        return octets(
            StatusCode::OK,
            meta.len(),
            Body::from_stream(ReaderStream::new(open)),
        );
    }
    let base = {
        let hub = hub.clone();
        let rev = rev.clone();
        tokio::task::spawn_blocking(move || hub.base_bytes(&rev)).await
    };
    match base {
        Ok(Some(bytes)) => octets(StatusCode::OK, bytes.len() as u64, Body::from(bytes)),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            "not_found",
            "no current file and no stored base has that revision; fetch a new manifest",
        ),
        Err(failure) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            failure.to_string(),
        ),
    }
}

/// Removes the upload's claim and its `.part` file however the request ends (a rename has already
/// moved the file, so a later removal finds nothing).
struct Upload {
    hub: Arc<Hub>,
    rev: String,
    part: std::path::PathBuf,
}

impl Upload {
    fn claim(hub: &Arc<Hub>, rev: &str, part: std::path::PathBuf) -> Option<Upload> {
        let mut uploads = hub
            .uploads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        uploads.insert(rev.to_string()).then(|| Upload {
            hub: hub.clone(),
            rev: rev.to_string(),
            part,
        })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
        self.hub
            .uploads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.rev);
    }
}

/// Streams `body` into `part`, hashing as it goes; returns the SHA-256 of what arrived.
async fn receive(body: Body, part: &std::path::Path) -> Result<String, String> {
    let mut file = tokio::fs::File::create(part)
        .await
        .map_err(|e| format!("cannot create the upload file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("the upload was interrupted: {e}"))?;
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("cannot write the upload file: {e}"))?;
    }
    file.flush()
        .await
        .map_err(|e| format!("cannot write the upload file: {e}"))?;
    file.sync_all()
        .await
        .map_err(|e| format!("cannot sync the upload file: {e}"))?;
    Ok(hex(&hasher.finalize()))
}

/// `PUT /v1/blobs/<rev>`: the bytes go to `<hub state>/sync/incoming/<rev>.part`, are hashed while
/// they are written, and are renamed to `<rev>` only when the hash is `<rev>`.
async fn blob_put(State(hub): State<Arc<Hub>>, Path(rev): Path<String>, body: Body) -> Response {
    if !is_revision(&rev) {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid",
            "a revision is 64 lowercase hex characters",
        );
    }
    let incoming = hub.dirs.incoming();
    let finished = incoming.join(&rev);
    if tokio::fs::try_exists(&finished).await.unwrap_or(false) {
        // verified when it arrived; the upload counts as new for the sweep of incoming/ (sweep.rs)
        if let Ok(file) = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&finished)
            .await
        {
            let _ = file
                .into_std()
                .await
                .set_modified(std::time::SystemTime::now());
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    let part = incoming.join(format!("{rev}.part"));
    let Some(_upload) = Upload::claim(&hub, &rev, part.clone()) else {
        return error(
            StatusCode::CONFLICT,
            "conflict",
            "this revision is being uploaded already",
        );
    };
    let digest = match receive(body, &part).await {
        Ok(digest) => digest,
        Err(message) => return error(StatusCode::BAD_REQUEST, "upload_failed", message),
    };
    if digest != rev {
        return error(
            StatusCode::BAD_REQUEST,
            "hash_mismatch",
            format!("the bytes hash to {digest}, not {rev}; nothing was kept"),
        );
    }
    let stored = async {
        tokio::fs::rename(&part, &finished).await?;
        let directory = incoming.clone();
        tokio::task::spawn_blocking(move || super::files::sync_dir(&directory))
            .await
            .map_err(std::io::Error::other)?
    }
    .await;
    match stored {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io",
            format!("cannot store the upload: {e}"),
        ),
    }
}

/// `POST /v1/push`: a device's ops, applied in order (`push/request.rs`); `409` when the hub has not seen the
/// predecessor of an op, so the device sends everything it has not had acknowledged.
async fn push(
    State(hub): State<Arc<Hub>>,
    Extension(principal): Extension<Principal>,
    body: Bytes,
) -> Response {
    let request: PushRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(e) => {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid",
                format!("the body is not a push request: {e}"),
            );
        }
    };
    match tokio::task::spawn_blocking(move || push::request::push(&hub, &principal, request)).await
    {
        Ok(Ok(reply)) => json_response(StatusCode::OK, &json!(reply)),
        Ok(Err(PushError::Predecessor { seq_no, missing })) => json_response(
            StatusCode::CONFLICT,
            &json!({
                "code": "predecessor_missing",
                "message": format!("op {seq_no} cannot be applied: the hub has not seen op {missing}"),
                "seq_no": seq_no,
                "missing": missing,
            }),
        ),
        Ok(Err(PushError::Invalid(message))) => error(StatusCode::BAD_REQUEST, "invalid", message),
        Ok(Err(PushError::Io(message))) => error(StatusCode::INTERNAL_SERVER_ERROR, "io", message),
        Err(failure) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            failure.to_string(),
        ),
    }
}

/// The headers of every answer of `/v1/inbox`: the map's `ETag` and no caching (the state is read to be current).
fn inbox_headers(response: &mut Response, served: &Served) {
    let headers = response.headers_mut();
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&served.etag).expect("an etag is ASCII"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

/// A map as the answer of `/v1/inbox`.
fn inbox_response(served: &Served) -> Response {
    let mut response = Response::new(Body::from(served.body.clone()));
    inbox_headers(&mut response, served);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// `GET /v1/inbox`: the Inbox read state, `304` when `If-None-Match` names its `ETag`. Writes nothing.
async fn inbox_get(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match tokio::task::spawn_blocking(move || hub.inbox.read(unix_ms())).await {
        Ok(served) => {
            if not_modified(&headers, &served.etag) {
                let mut response = StatusCode::NOT_MODIFIED.into_response();
                inbox_headers(&mut response, &served);
                return response;
            }
            inbox_response(&served)
        }
        Err(failure) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            failure.to_string(),
        ),
    }
}

/// `POST /v1/inbox {"entries": {key: {s, l, ms}}}`: merges the entries per key (an entry wins only with a greater `l`)
/// and answers the map after the merge. A request with an entry that is not valid (an `l` far above the hub's counter
/// included) or with too many entries changes nothing.
async fn inbox_post(State(hub): State<Arc<Hub>>, body: Bytes) -> Response {
    #[derive(serde::Deserialize)]
    struct Request {
        entries: std::collections::BTreeMap<String, basa_sync::inbox::Entry>,
    }
    let request: Request = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(e) => {
            return error(
                StatusCode::BAD_REQUEST,
                "invalid",
                format!("the body is not {{\"entries\": {{...}}}}: {e}"),
            );
        }
    };
    match tokio::task::spawn_blocking(move || hub.inbox.merge(&request.entries, unix_ms())).await {
        Ok(Ok(served)) => inbox_response(&served),
        Ok(Err(MergeError::Refused(Refusal::Invalid(message)))) => {
            error(StatusCode::BAD_REQUEST, "invalid", message)
        }
        Ok(Err(MergeError::Refused(Refusal::TooMany))) => error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "over_limit",
            "too many Inbox entries in the request",
        ),
        Ok(Err(MergeError::Io(e))) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io",
            format!("cannot write the Inbox state: {e}"),
        ),
        Err(failure) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            failure.to_string(),
        ),
    }
}

/// `POST /v1/call/<tool>`: the tool's arguments in, the same JSON as the command line and MCP out.
async fn call(
    State(hub): State<Arc<Hub>>,
    Extension(principal): Extension<Principal>,
    Path(tool): Path<String>,
    body: Bytes,
) -> Response {
    if tool_spec(&tool).is_none() {
        return json_response(
            StatusCode::NOT_FOUND,
            &Failure::bad_argument("tool", format!("unknown tool {tool}")).read_reply(),
        );
    }
    let arguments: Value = if body.iter().all(u8::is_ascii_whitespace) {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(arguments) => arguments,
            Err(e) => {
                return json_response(
                    StatusCode::BAD_REQUEST,
                    &Failure::invalid("bad_json", format!("the body is not valid JSON: {e}"))
                        .read_reply(),
                );
            }
        }
    };
    let reply =
        tokio::task::spawn_blocking(move || hub.call_tool(&principal, &tool, &arguments)).await;
    match reply {
        Ok(reply) => json_response(StatusCode::OK, &reply.body),
        Err(failure) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &Failure::internal(format!("the tool did not finish: {failure}")).read_reply(),
        ),
    }
}
