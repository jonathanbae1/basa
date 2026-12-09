//! The MCP 2025-11-25 Streamable HTTP endpoint. JSON-RPC dispatch is shared with stdio;
//! only the HTTP framing and sessions live here.

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{FromRequest, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, post};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{self, Instant};

use super::files::random_hex;
use super::http::{error, json_response};
use super::hub::Hub;
use super::tokens::Principal;
use crate::mcp::PROTOCOL_VERSION;

const SESSION_ID: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";
const EVENT_STREAM: &str = "text/event-stream";
const IDLE: Duration = Duration::from_mins(30);

struct Session {
    owner: String,
    expires_at: Instant,
    // A hub resource watcher can send a JSON-RPC notification here. The newest GET owns the
    // receiver, so a notification is never broadcast to several streams of the same session.
    notifications: Option<mpsc::Sender<Value>>,
}

#[derive(Default)]
struct Registry {
    active: HashMap<String, Session>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Sessions(Mutex<Registry>);

impl Registry {
    fn live(&mut self, id: &str, owner: &str) -> Option<&mut Session> {
        let session = self.active.get_mut(id)?;
        (session.owner == owner && session.expires_at > Instant::now()).then_some(session)
    }
}

impl Sessions {
    fn open(&self, owner: String) -> io::Result<Option<HeaderValue>> {
        let mut registry = self.0.lock().unwrap();
        if registry.closed {
            return Ok(None);
        }
        loop {
            let id = random_hex(32)?;
            let header = HeaderValue::from_str(&id).expect("hex is a valid header value");
            if let std::collections::hash_map::Entry::Vacant(entry) = registry.active.entry(id) {
                entry.insert(Session {
                    owner,
                    expires_at: Instant::now() + IDLE,
                    notifications: None,
                });
                return Ok(Some(header));
            }
        }
    }

    fn with_session<T>(
        &self,
        id: &str,
        owner: &str,
        f: impl FnOnce(&mut Session) -> T,
    ) -> Option<T> {
        let mut registry = self.0.lock().unwrap();
        let session = registry.live(id, owner)?;
        session.expires_at = Instant::now() + IDLE;
        Some(f(session))
    }

    fn end(&self, id: &str, owner: &str) -> Option<()> {
        let mut registry = self.0.lock().unwrap();
        registry.live(id, owner)?;
        registry.active.remove(id);
        Some(())
    }

    fn expire(&self) {
        let mut registry = self.0.lock().unwrap();
        let now = Instant::now();
        registry
            .active
            .retain(|_, session| session.expires_at > now);
    }

    /// The graceful shutdown future must close GET streams before Axum begins waiting for them.
    pub(super) async fn maintain_until(&self, shutdown: impl Future<Output = ()>) {
        let mut sweep = time::interval(Duration::from_secs(60));
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                _ = sweep.tick() => self.expire(),
            }
        }
        let mut registry = self.0.lock().unwrap();
        registry.closed = true;
        registry.active.clear();
    }
}

pub(super) fn route(allow_origins: Vec<HeaderValue>) -> MethodRouter<Arc<Hub>> {
    post(send)
        .get(listen)
        .head(|| async { StatusCode::METHOD_NOT_ALLOWED })
        .delete(end)
        .layer(middleware::from_fn_with_state(
            Arc::<[HeaderValue]>::from(allow_origins),
            check_headers,
        ))
}

async fn check_headers(
    State(allow_origins): State<Arc<[HeaderValue]>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let origins = headers.get_all(header::ORIGIN);
    let mut origins = origins.iter();
    if let Some(origin) = origins.next()
        && (!allow_origins.contains(origin) || origins.next().is_some())
    {
        return error(
            StatusCode::FORBIDDEN,
            "invalid_origin",
            "Origin is not allowed",
        );
    }
    let versions = headers.get_all(VERSION);
    let mut versions = versions.iter();
    if let Some(version) = versions.next()
        && (version != PROTOCOL_VERSION || versions.next().is_some())
    {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid_protocol_version",
            "unsupported MCP-Protocol-Version",
        );
    }
    next.run(request).await
}

fn unknown_session() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "unknown_session",
        "MCP session is unknown or expired",
    )
}

fn session_id(headers: &HeaderMap) -> Result<Option<&str>, StatusCode> {
    let values = headers.get_all(SESSION_ID);
    let mut values = values.iter();
    let Some(id) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(StatusCode::NOT_FOUND);
    }
    id.to_str().map(Some).map_err(|_| StatusCode::NOT_FOUND)
}

fn required_session(headers: &HeaderMap) -> Result<&str, StatusCode> {
    session_id(headers)?.ok_or(StatusCode::BAD_REQUEST)
}

fn session_error(status: StatusCode) -> Response {
    if status == StatusCode::NOT_FOUND {
        unknown_session()
    } else {
        error(
            status,
            "missing_session",
            "MCP-Session-Id is required for this operation",
        )
    }
}

fn wants_sse(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|accept| accept.to_str().ok())
        .flat_map(|accept| accept.split(','))
        .any(|range| {
            let mut parts = range.split(';');
            parts
                .next()
                .is_some_and(|media| media.trim().eq_ignore_ascii_case(EVENT_STREAM))
                && parts
                    .filter_map(|part| part.split_once('='))
                    .find(|(name, _)| name.trim().eq_ignore_ascii_case("q"))
                    .is_none_or(|(_, value)| {
                        value
                            .trim()
                            .parse::<f32>()
                            .is_ok_and(|q| q > 0.0 && q <= 1.0)
                    })
        })
}

async fn send(
    State(hub): State<Arc<Hub>>,
    Extension(principal): Extension<Principal>,
    request: Request,
) -> Response {
    match session_id(request.headers()) {
        Ok(Some(id))
            if hub
                .mcp_sessions
                .with_session(id, &principal.device, |_| ())
                .is_none() =>
        {
            return unknown_session();
        }
        Err(status) => return session_error(status),
        _ => {}
    }
    let streaming = wants_sse(request.headers());
    let body = match Bytes::from_request(request, &hub).await {
        Ok(body) => body,
        Err(rejection) => return rejection.into_response(),
    };
    let answer = tokio::task::spawn_blocking(move || {
        let Ok(message) = std::str::from_utf8(&body) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "the body is not UTF-8" } }),
            );
        };
        let (initialized, result) = hub.mcp(&principal, message);
        let Some(result) = result else { return StatusCode::ACCEPTED.into_response() };
        let mut response = if streaming {
            Sse::new(stream::iter([Ok::<_, Infallible>(Event::default().data(result.to_string()))])).into_response()
        } else {
            json_response(StatusCode::OK, &result)
        };
        if initialized {
            match hub.mcp_sessions.open(principal.device) {
                Ok(Some(id)) => { response.headers_mut().insert(SESSION_ID, id); }
                Ok(None) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                Err(failure) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal", failure.to_string()),
            }
        }
        response
    }).await;
    match answer {
        Ok(response) => response,
        Err(failure) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            failure.to_string(),
        ),
    }
}

async fn listen(
    State(hub): State<Arc<Hub>>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
) -> Response {
    let streaming = wants_sse(&headers);
    let id = match required_session(&headers) {
        Ok(id) => id,
        Err(StatusCode::BAD_REQUEST) if !streaming => {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        Err(status) => return session_error(status),
    };
    let receiver = hub
        .mcp_sessions
        .with_session(id, &principal.device, |session| {
            streaming.then(|| {
                let (sender, receiver) = mpsc::channel(32);
                drop(session.notifications.replace(sender));
                receiver
            })
        });
    match receiver {
        None => unknown_session(),
        Some(None) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
        Some(Some(receiver)) => {
            let connected =
                stream::iter([Ok::<_, Infallible>(Event::default().comment("connected"))]);
            let events = stream::unfold(receiver, |mut receiver| async move {
                let message = receiver.recv().await?;
                (!receiver.is_closed())
                    .then(|| (Ok(Event::default().data(message.to_string())), receiver))
            });
            Sse::new(connected.chain(events))
                .keep_alive(KeepAlive::default())
                .into_response()
        }
    }
}

async fn end(
    State(hub): State<Arc<Hub>>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
) -> Response {
    let id = match required_session(&headers) {
        Ok(id) => id,
        Err(status) => return session_error(status),
    };
    match hub.mcp_sessions.end(id, &principal.device) {
        Some(()) => StatusCode::NO_CONTENT.into_response(),
        None => unknown_session(),
    }
}

#[cfg(test)]
mod tests;
