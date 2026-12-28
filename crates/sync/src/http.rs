//! The HTTP [`Transport`]: `ureq` with rustls, a bearer token, streamed blob bodies.
//!
//! The token travels only over HTTPS; plain HTTP is accepted for `127.0.0.1` alone (the local hub and the tests).
//! Redirects are not followed, so the token cannot be handed to another host by an answer.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::time::Duration;

use ureq::Agent;
use ureq::http::Response;

use crate::inbox::{Entry, Fetched, Inbox};
use crate::protocol::{Manifest, PushReply, PushRequest};
use crate::transport::{BlobFetch, Result, Transport, TransportError};

/// A manifest of a very large vault is still far below this.
const MAX_JSON_BYTES: u64 = 512 * 1024 * 1024;
/// The hub's map holds at most `MAX_ENTRIES` entries of about 200 bytes.
const MAX_INBOX_BYTES: u64 = 8 * 1024 * 1024;

pub struct HttpTransport {
    base: String,
    authorization: String,
    agent: Agent,
}

/// `Ok(())` when `url` may carry a bearer token: `https://...` or `http://127.0.0.1[:port]/...`.
fn check_url(url: &str) -> std::result::Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.contains('@') {
            return Err(format!("{url}: the hub URL may not hold credentials"));
        }
        let host = authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host);
        if host == "127.0.0.1" {
            return Ok(());
        }
        return Err(format!(
            "{url}: a token is sent over HTTPS only, except to 127.0.0.1"
        ));
    }
    Err(format!(
        "{url}: the hub URL must start with https:// (or http://127.0.0.1)"
    ))
}

impl HttpTransport {
    /// The credential boundary, parsed by the same URI implementation as the HTTP client.
    pub fn origin(url: &str) -> std::result::Result<String, String> {
        let url = url.trim().trim_end_matches('/');
        check_url(url)?;
        let invalid = || "Invalid hub origin.".to_owned();
        let uri = url.parse::<ureq::http::Uri>().map_err(|_| invalid())?;
        let authority = uri.authority().ok_or_else(invalid)?;
        if authority.as_str().contains('@') || authority.host().is_empty() {
            return Err(invalid());
        }
        let scheme = uri.scheme_str().ok_or_else(invalid)?;
        let port = if authority.as_str() == authority.host() {
            if scheme == "https" { 443 } else { 80 }
        } else {
            authority.port_u16().ok_or_else(invalid)?
        };
        Ok(format!(
            "{scheme}://{}:{port}",
            authority.host().to_ascii_lowercase()
        ))
    }

    /// Read the existing identity endpoint, without listing or downloading vault files.
    /// Do not reflect response bodies or a pasted URL in a credentials dialog.
    pub fn check_device(url: &str, token: &str) -> Result<()> {
        let url = url.trim().trim_end_matches('/');
        if url.contains(['?', '#']) || Self::origin(url).is_err() {
            return Err(TransportError::Protocol("Invalid hub address".into()));
        }
        let token = token.trim();
        if token.is_empty() || token.contains(['\r', '\n']) {
            return Err(TransportError::Unauthorized(String::new()));
        }
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        let response = agent
            .get(format!("{url}/v1/whoami"))
            .header("authorization", format!("Bearer {token}"))
            .call()
            .map_err(|_| TransportError::Io("Connection failed".into()))?;
        match response.status().as_u16() {
            401 | 403 => return Err(TransportError::Unauthorized(String::new())),
            200 => {}
            status => {
                return Err(TransportError::Status {
                    status,
                    message: String::new(),
                });
            }
        }
        let reader = response.into_body().into_with_config().limit(4096).reader();
        let identity: serde_json::Value = serde_json::from_reader(BufReader::new(reader))
            .map_err(|_| TransportError::Protocol("Invalid hub identity".into()))?;
        if identity["kind"] != "device"
            || identity["writer"]
                .as_str()
                .is_none_or(|name| name.trim().is_empty())
        {
            return Err(TransportError::Unauthorized("Device token required".into()));
        }
        Ok(())
    }

    pub fn new(url: &str, token: &str) -> std::result::Result<HttpTransport, String> {
        let url = url.trim().trim_end_matches('/');
        check_url(url)?;
        let token = token.trim();
        if token.is_empty() || token.contains(['\r', '\n']) {
            return Err("the token is empty or has a line break".to_owned());
        }
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(120)))
            .build()
            .into();
        Ok(HttpTransport {
            base: url.to_owned(),
            authorization: format!("Bearer {token}"),
            agent,
        })
    }

    fn url(&self, route: &str) -> String {
        format!("{}{route}", self.base)
    }
}

fn io_error(error: impl std::fmt::Display) -> TransportError {
    TransportError::Io(error.to_string())
}

/// The reply's text, for an error message.
fn text_of(response: Response<ureq::Body>) -> String {
    response
        .into_body()
        .read_to_string()
        .unwrap_or_default()
        .chars()
        .take(400)
        .collect()
}

/// A status the route does not define, as the error it is.
fn unexpected(response: Response<ureq::Body>) -> TransportError {
    let status = response.status().as_u16();
    let message = text_of(response);
    match status {
        401 | 403 => TransportError::Unauthorized(message),
        _ => TransportError::Status { status, message },
    }
}

impl Transport for HttpTransport {
    fn manifest(&self, if_none_match: Option<&str>) -> Result<Option<Manifest>> {
        let mut request = self
            .agent
            .get(self.url("/v1/manifest"))
            .header("authorization", &self.authorization);
        if let Some(etag) = if_none_match {
            request = request.header("if-none-match", etag);
        }
        let response = request.call().map_err(io_error)?;
        match response.status().as_u16() {
            304 => Ok(None),
            200 => {
                let reader = response
                    .into_body()
                    .into_with_config()
                    .limit(MAX_JSON_BYTES)
                    .reader();
                let manifest = serde_json::from_reader(BufReader::new(reader))
                    .map_err(|e| TransportError::Protocol(format!("manifest: {e}")))?;
                Ok(Some(manifest))
            }
            _ => Err(unexpected(response)),
        }
    }

    fn get_blob(&self, rev: &str, dest: &Path) -> Result<BlobFetch> {
        let response = self
            .agent
            .get(self.url(&format!("/v1/blobs/{rev}")))
            .header("authorization", &self.authorization)
            .call()
            .map_err(io_error)?;
        match response.status().as_u16() {
            200 => {
                let copied = File::create(dest).and_then(|mut file| {
                    let mut reader = response.into_body().into_reader();
                    io::copy(&mut reader, &mut file)?;
                    file.sync_all()
                });
                if let Err(error) = copied {
                    let _ = std::fs::remove_file(dest);
                    return Err(io_error(error));
                }
                Ok(BlobFetch::Found)
            }
            404 => Ok(BlobFetch::NotFound),
            _ => Err(unexpected(response)),
        }
    }

    fn put_blob(&self, rev: &str, src: &Path) -> Result<()> {
        let file = File::open(src).map_err(io_error)?;
        let response = self
            .agent
            .put(self.url(&format!("/v1/blobs/{rev}")))
            .header("authorization", &self.authorization)
            .header("content-type", "application/octet-stream")
            .send(file)
            .map_err(io_error)?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            _ => Err(unexpected(response)),
        }
    }

    fn push(&self, request: &PushRequest) -> Result<PushReply> {
        let body =
            serde_json::to_vec(request).map_err(|e| TransportError::Protocol(e.to_string()))?;
        let response = self
            .agent
            .post(self.url("/v1/push"))
            .header("authorization", &self.authorization)
            .header("content-type", "application/json")
            .send(body)
            .map_err(io_error)?;
        match response.status().as_u16() {
            200 => {
                let reader = response
                    .into_body()
                    .into_with_config()
                    .limit(MAX_JSON_BYTES)
                    .reader();
                serde_json::from_reader(BufReader::new(reader))
                    .map_err(|e| TransportError::Protocol(format!("push reply: {e}")))
            }
            409 => Err(TransportError::PushOrder(text_of(response))),
            _ => Err(unexpected(response)),
        }
    }

    fn inbox(&self, if_none_match: Option<&str>) -> Result<Option<Fetched>> {
        let mut request = self
            .agent
            .get(self.url("/v1/inbox"))
            .header("authorization", &self.authorization);
        if let Some(etag) = if_none_match {
            request = request.header("if-none-match", etag);
        }
        let response = request.call().map_err(io_error)?;
        if response.status().as_u16() == 304 {
            return Ok(None);
        }
        inbox_reply(response).map(Some)
    }

    fn inbox_merge(&self, entries: &BTreeMap<String, Entry>) -> Result<Fetched> {
        let body = serde_json::to_vec(&serde_json::json!({ "entries": entries }))
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let response = self
            .agent
            .post(self.url("/v1/inbox"))
            .header("authorization", &self.authorization)
            .header("content-type", "application/json")
            .send(body)
            .map_err(io_error)?;
        inbox_reply(response)
    }
}

/// The map and its `ETag` in a `200` answer of `/v1/inbox`.
fn inbox_reply(response: Response<ureq::Body>) -> Result<Fetched> {
    if response.status().as_u16() != 200 {
        return Err(unexpected(response));
    }
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(MAX_INBOX_BYTES)
        .reader()
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    let inbox =
        Inbox::parse(&bytes).map_err(|e| TransportError::Protocol(format!("inbox: {e}")))?;
    Ok(Fetched { inbox, etag })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_goes_over_https_or_loopback_only() {
        for ok in [
            "https://hub.example/",
            "https://hub.example:8443",
            "http://127.0.0.1:7420",
            "http://127.0.0.1",
        ] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://hub.example",
            "http://localhost:7420",
            "http://127.0.0.1.evil.example",
            "http://127.0.0.1@evil.example",
            "ftp://127.0.0.1",
            "hub.example",
            "",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn origin_compares_scheme_host_and_effective_port_only() {
        let origin = HttpTransport::origin;
        assert_eq!(
            origin("https://Hub.example/a").unwrap(),
            origin("https://hub.example:443/b").unwrap()
        );
        assert_ne!(origin("https://127.0.0.1:80"), origin("http://127.0.0.1"));
        assert_ne!(
            origin("https://hub.example"),
            origin("https://other.example")
        );
        assert_ne!(
            origin("https://hub.example:8443"),
            origin("https://hub.example")
        );
        for bad in [
            "https://hub.example@other.example",
            "https://host:bad",
            "https://",
            "http://host",
        ] {
            assert!(origin(bad).is_err());
        }
    }

    #[test]
    fn a_loopback_url_cannot_hide_another_host_behind_userinfo() {
        for bad in [
            "http://127.0.0.1:80@evil.example",
            "http://127.0.0.1:7420@evil.example/",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
            assert!(HttpTransport::new(bad, "basa_token").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_token_with_a_line_break_is_refused() {
        assert!(HttpTransport::new("https://hub.example", "abc\nx-evil: 1").is_err());
        assert!(HttpTransport::new("https://hub.example", "  ").is_err());
        assert!(HttpTransport::new("https://hub.example/", "abc\n").is_ok());
    }
}
