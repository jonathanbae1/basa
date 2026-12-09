use super::*;
use crate::serve::files::sha256_hex;
use crate::serve::{http, init, options, tokens};
use axum::Router;
use axum::body::Body;
use axum::http::Method;
use http_body_util::BodyExt;
use std::{fs, path::PathBuf};
use tokio::time::timeout;
use tower::ServiceExt;

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#;
const PING: &str = r#"{"jsonrpc":"2.0","id":18,"method":"ping"}"#;
const PING_REPLY: &str = r#"{"jsonrpc":"2.0","id":18,"result":{}}"#;
const NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const ACCEPT_SSE: &str = "application/json, text/event-stream";
const DATABASE: &str = "Opportunities.md";
const DATABASE_PAGE: &str =
    include_str!("../../../../../spec/fixtures/vaults/tracker/input/Opportunities.md");
const WAIT: Duration = Duration::from_secs(2);

struct TestHub {
    root: PathBuf,
    hub: Arc<Hub>,
    bearer: HeaderValue,
}

impl TestHub {
    fn new() -> Self {
        Self::start(None)
    }

    /// A hub whose vault already holds the tracker fixture's database page, `Opportunities.md`.
    fn with_database() -> Self {
        Self::start(Some(DATABASE_PAGE))
    }

    fn start(database: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("basa-mcp-http-{}", random_hex(12).unwrap()));
        fs::create_dir(&root).unwrap();
        init(&root).unwrap();
        if let Some(page) = database {
            fs::write(root.join(DATABASE), page).unwrap();
        }
        let hub = Hub::open(&root, Duration::from_millis(100)).unwrap();
        let bearer = add_bearer(&hub, "mcp-test", false);
        Self { root, hub, bearer }
    }

    fn router(&self, origins: Vec<HeaderValue>) -> Router {
        http::router(self.hub.clone(), origins)
    }

    fn request(&self, method: Method, body: impl Into<Body>) -> Request {
        Request::builder()
            .method(method)
            .uri("/mcp")
            .header(header::AUTHORIZATION, self.bearer.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.into())
            .unwrap()
    }
}

impl Drop for TestHub {
    fn drop(&mut self) {
        self.hub.shutdown();
        fs::remove_dir_all(&self.root).unwrap();
        fs::remove_dir_all(&self.hub.dirs.state).unwrap();
    }
}

fn add_bearer(hub: &Hub, name: &str, schema: bool) -> HeaderValue {
    let (_, token) = tokens::add(&hub.dirs.tokens_file(), name, true, schema).unwrap();
    HeaderValue::from_str(&format!("Bearer {token}")).unwrap()
}

async fn request(app: &Router, req: Request) -> Response {
    timeout(WAIT, app.clone().oneshot(req))
        .await
        .unwrap()
        .unwrap()
}

async fn body(res: Response) -> Bytes {
    timeout(WAIT, res.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes()
}

async fn data(res: &mut Response) -> Option<Bytes> {
    timeout(WAIT, res.body_mut().frame())
        .await
        .unwrap()
        .map(|frame| frame.unwrap().into_data().unwrap())
}

async fn init_session(app: &Router, hub: &TestHub) -> HeaderValue {
    let res = request(app, hub.request(Method::POST, INIT)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let id = res.headers()[SESSION_ID].clone();
    assert_eq!(id.as_bytes().len(), 64);
    assert!(id.as_bytes().iter().all(u8::is_ascii_hexdigit));
    let reply: Value = serde_json::from_slice(&body(res).await).unwrap();
    assert_eq!(reply["result"]["protocolVersion"], PROTOCOL_VERSION);
    id
}

fn session_request(
    hub: &TestHub,
    id: &HeaderValue,
    method: Method,
    body: impl Into<Body>,
) -> Request {
    let mut req = hub.request(method, body);
    req.headers_mut().insert(SESSION_ID, id.clone());
    req
}

async fn open_stream(app: &Router, hub: &TestHub, id: &HeaderValue) -> Response {
    let mut req = session_request(hub, id, Method::GET, "");
    req.headers_mut()
        .insert(header::ACCEPT, HeaderValue::from_static(EVENT_STREAM));
    let mut res = request(app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], EVENT_STREAM);
    assert!(data(&mut res).await.unwrap().starts_with(b":"));
    res
}

#[tokio::test]
async fn legacy_post_bytes_match_the_stack2_hub() {
    let hub = TestHub::new();
    let app = hub.router(vec![]);
    let exchange =
        r#"{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"list_tags"}}"#;
    // Captured over HTTP from the basa binary built at oss/b-stack2 (946535f) on an empty vault.
    let expected = br#"{"jsonrpc":"2.0","id":17,"result":{"content":[{"type":"text","text":"{\"tags\":[]}"}],"structuredContent":{"tags":[]},"isError":false}}"#;
    for accept in [
        None,
        Some("application/json"),
        Some("application/json, text/event-stream;q=0"),
    ] {
        let mut req = hub.request(Method::POST, exchange);
        if let Some(accept) = accept {
            req.headers_mut()
                .insert(header::ACCEPT, HeaderValue::from_static(accept));
        }
        let res = request(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
        assert!(!res.headers().contains_key(SESSION_ID));
        assert_eq!(&body(res).await[..], expected);
    }
}

#[tokio::test]
async fn sse_post_and_notification_stream_follow_the_session_lifecycle() {
    let hub = TestHub::new();
    let app = hub.router(vec![]);
    let id = init_session(&app, &hub).await;
    assert_ne!(id, init_session(&app, &hub).await);

    let mut req = session_request(&hub, &id, Method::POST, PING);
    req.headers_mut()
        .insert(header::ACCEPT, HeaderValue::from_static(ACCEPT_SSE));
    req.headers_mut()
        .insert(VERSION, HeaderValue::from_static(PROTOCOL_VERSION));
    let res = request(&app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], EVENT_STREAM);
    assert_eq!(body(res).await, format!("data: {PING_REPLY}\n\n"));

    let mut req = session_request(&hub, &id, Method::POST, NOTIFICATION);
    req.headers_mut()
        .insert(header::ACCEPT, HeaderValue::from_static(ACCEPT_SSE));
    let res = request(&app, req).await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    assert!(body(res).await.is_empty());

    let req = session_request(&hub, &id, Method::GET, "");
    assert_eq!(
        request(&app, req).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let mut first = open_stream(&app, &hub, &id).await;
    assert!(
        timeout(Duration::from_millis(20), first.body_mut().frame())
            .await
            .is_err()
    );
    let mut second = open_stream(&app, &hub, &id).await;
    assert!(data(&mut first).await.is_none());

    let update = json!({"jsonrpc":"2.0","method":"notifications/resources/updated","params":{"uri":"basa://page/a1b2c3"}});
    // The hub has no resource-update producer yet; feed the same per-session queue it will use.
    hub.hub.mcp_sessions.0.lock().unwrap().active[id.to_str().unwrap()]
        .notifications
        .as_ref()
        .unwrap()
        .try_send(update.clone())
        .unwrap();
    let event = data(&mut second).await.unwrap();
    assert_eq!(event, format!("data: {update}\n\n"));

    let mut req = session_request(&hub, &id, Method::DELETE, "");
    req.headers_mut().insert(
        header::AUTHORIZATION,
        add_bearer(&hub.hub, "another-agent", false),
    );
    assert_eq!(request(&app, req).await.status(), StatusCode::NOT_FOUND);
    let res = request(&app, session_request(&hub, &id, Method::DELETE, "")).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(body(res).await.is_empty());
    assert!(data(&mut second).await.is_none());
    let res = request(&app, session_request(&hub, &id, Method::POST, PING)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn foreign_origin_is_refused_after_bearer_authentication() {
    const ORIGIN: &str = "https://agent.example";
    let hub = TestHub::new();
    let app = hub.router(vec![]);
    for method in [Method::POST, Method::GET, Method::DELETE] {
        let mut req = hub.request(method, PING);
        req.headers_mut()
            .insert(header::ORIGIN, HeaderValue::from_static(ORIGIN));
        assert_eq!(request(&app, req).await.status(), StatusCode::FORBIDDEN);
    }
    let mut req = hub.request(Method::POST, PING);
    req.headers_mut()
        .insert(header::ORIGIN, HeaderValue::from_static(ORIGIN));
    req.headers_mut().remove(header::AUTHORIZATION);
    assert_eq!(request(&app, req).await.status(), StatusCode::UNAUTHORIZED);

    let flags = [
        "--allow-origin",
        "https://other.example",
        "--allow-origin",
        ORIGIN,
    ]
    .map(str::to_owned);
    let allowed = hub.router(options(&flags).unwrap().allow_origins);
    let mut req = hub.request(Method::POST, PING);
    req.headers_mut()
        .insert(header::ORIGIN, HeaderValue::from_static(ORIGIN));
    req.headers_mut()
        .insert(VERSION, HeaderValue::from_static("not-a-version"));
    assert_eq!(
        request(&allowed, req).await.status(),
        StatusCode::BAD_REQUEST
    );

    let mut req = hub.request(Method::POST, PING);
    req.headers_mut()
        .insert(header::ORIGIN, HeaderValue::from_static(ORIGIN));
    let res = request(&allowed, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body(res).await, PING_REPLY);
}

#[tokio::test]
async fn expiry_and_shutdown_close_the_notification_stream() {
    let hub = TestHub::new();
    let app = hub.router(vec![]);
    let id = init_session(&app, &hub).await;
    let mut stream = open_stream(&app, &hub, &id).await;
    let sessions = &hub.hub.mcp_sessions;
    sessions
        .0
        .lock()
        .unwrap()
        .active
        .get_mut(id.to_str().unwrap())
        .unwrap()
        .expires_at = Instant::now();
    let res = request(&app, session_request(&hub, &id, Method::POST, PING)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    sessions.expire();
    assert!(data(&mut stream).await.is_none());

    let id = init_session(&app, &hub).await;
    let mut stream = open_stream(&app, &hub, &id).await;
    sessions.maintain_until(async {}).await;
    assert!(data(&mut stream).await.is_none());
}

/// The schema grant is the token's, so it applies to every call of a session opened with that token.
#[tokio::test]
async fn a_session_carries_the_tokens_schema_grant() {
    let hub = TestHub::with_database();
    let app = hub.router(vec![]);
    let granted = add_bearer(&hub.hub, "schema-agent", true);
    let revision = sha256_hex(&fs::read(hub.root.join(DATABASE)).unwrap());
    let add_property = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "add_property", "arguments": {
            "database": DATABASE, "base_revision": revision, "name": "Stage", "type": "text" } }
    })
    .to_string();
    let call = |bearer: &HeaderValue, id: &HeaderValue| {
        let mut req = session_request(&hub, id, Method::POST, add_property.clone());
        req.headers_mut()
            .insert(header::AUTHORIZATION, bearer.clone());
        req
    };
    let session = |bearer: &HeaderValue| {
        let mut req = hub.request(Method::POST, INIT);
        req.headers_mut()
            .insert(header::AUTHORIZATION, bearer.clone());
        let app = app.clone();
        async move { request(&app, req).await.headers()[SESSION_ID].clone() }
    };

    let plain_session = session(&hub.bearer).await;
    let reply: Value =
        serde_json::from_slice(&body(request(&app, call(&hub.bearer, &plain_session)).await).await)
            .unwrap();
    assert_eq!(
        reply["result"]["structuredContent"]["detail"]["reason"], "schema_not_granted",
        "{reply}"
    );
    assert_eq!(
        sha256_hex(&fs::read(hub.root.join(DATABASE)).unwrap()),
        revision
    );

    let granted_session = session(&granted).await;
    let reply: Value =
        serde_json::from_slice(&body(request(&app, call(&granted, &granted_session)).await).await)
            .unwrap();
    assert_eq!(
        reply["result"]["structuredContent"]["outcome"], "applied",
        "{reply}"
    );
    assert!(
        fs::read_to_string(hub.root.join(DATABASE))
            .unwrap()
            .contains("- id: stage\n")
    );
}
