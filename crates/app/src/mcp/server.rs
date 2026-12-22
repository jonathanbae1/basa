//! `basa mcp --vault <dir> [--writer <name>] [--tools <names>]`: MCP over stdio, JSON-RPC 2.0, one message
//! per line, protocol revision 2025-11-25 (`spec/AGENT-API.md` sections 5.3 and 6).
//!
//! One thread owns the vault. Standard input and the vault watcher feed it through one channel,
//! so a watcher batch that has arrived is always applied (`Vault::refresh`) before the next
//! request is answered; that is what lets `read_page` report `class: "direct"` (section 3.2).

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use basa_vault::watch::{ChangeBatch, Watcher};
use serde_json::{Value, json};

use super::host::Host;
use super::jsonrpc::{self, Incoming};
use super::prompts;
use super::resources::{self, Subscriptions};
use super::schema;
use crate::door::args::{reserved_writer, valid_writer};
use crate::door::table::tool_spec;

/// A tool's reply and its MCP `isError` flag.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub body: Value,
    pub is_error: bool,
}

/// What the protocol layer needs from the tool implementation.
pub trait ToolHost {
    /// Direct discovery and dispatch only. A smaller catalogue does not change vault grants.
    fn includes_tool(&self, _name: &str) -> bool {
        true
    }
    /// Runs one tool whose name is in the tool table of `door`.
    fn call(&mut self, name: &str, arguments: &Value) -> Reply;
    /// The active file path for a resource id, optionally requiring a database.
    fn resource_page_path(&self, _id: &str, _schema: bool) -> Option<&str> {
        None
    }
    /// The files that changed under the vault, from the watcher.
    fn observe(&mut self, _changed: &[String], _removed: &[String]) {}
}

/// Answers one line. `None` for a notification, which gets no reply.
pub fn handle_line(host: &mut impl ToolHost, line: &str) -> Option<Value> {
    handle_session_line(host, line, None)
}

fn handle_session_line(
    host: &mut impl ToolHost,
    line: &str,
    subscriptions: Option<&mut Subscriptions>,
) -> Option<Value> {
    match jsonrpc::parse(line) {
        Incoming::Request { id, method, params } => {
            Some(handle_request(host, &id, &method, params, subscriptions))
        }
        Incoming::Invalid { id, code, message } => Some(jsonrpc::error(&id, code, &message)),
        Incoming::Notification { .. } | Incoming::Response => None,
    }
}

fn handle_request(
    host: &mut impl ToolHost,
    id: &Value,
    method: &str,
    params: Value,
    subscriptions: Option<&mut Subscriptions>,
) -> Value {
    match (method, subscriptions) {
        ("initialize", subscriptions) => jsonrpc::result(
            id,
            json!({
                "protocolVersion": jsonrpc::PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": subscriptions.is_some(), "listChanged": false },
                    "prompts": { "listChanged": false }
                },
                "serverInfo": { "name": "basa", "version": env!("CARGO_PKG_VERSION") },
                "instructions": crate::guide::mcp_instructions()
            }),
        ),
        ("ping", _) => jsonrpc::result(id, json!({})),
        ("tools/list", _) => {
            let tools = schema::tools_list(|name| host.includes_tool(name));
            jsonrpc::result(id, json!({ "tools": tools }))
        }
        ("tools/call", _) => call_tool(host, id, params),
        ("resources/list", _) => jsonrpc::result(id, resources::list()),
        ("resources/templates/list", _) => jsonrpc::result(id, resources::templates()),
        ("resources/read", _) => resources::handle(host, id, params, resources::Request::Read),
        ("resources/subscribe", Some(subscriptions)) => resources::handle(
            host,
            id,
            params,
            resources::Request::Subscribe(subscriptions),
        ),
        ("resources/unsubscribe", Some(subscriptions)) => resources::handle(
            host,
            id,
            params,
            resources::Request::Unsubscribe(subscriptions),
        ),
        ("prompts/list", _) => jsonrpc::result(id, prompts::list()),
        ("prompts/get", _) => prompts::get(id, params),
        (other, _) => jsonrpc::error(
            id,
            jsonrpc::METHOD_NOT_FOUND,
            &format!("method not found: {other}"),
        ),
    }
}

fn call_tool(host: &mut impl ToolHost, id: &Value, params: Value) -> Value {
    let invalid = |message: &str| jsonrpc::error(id, jsonrpc::INVALID_PARAMS, message);
    let Some(mut params) = jsonrpc::params_object(params) else {
        return invalid("params must be an object");
    };
    let Some(Value::String(name)) = params.remove("name") else {
        return invalid("params.name must be a string");
    };
    let arguments = match params.remove("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(arguments @ Value::Object(_)) => arguments,
        Some(_) => return invalid("params.arguments must be an object"),
    };
    if !host.includes_tool(&name) || tool_spec(&name).is_none() {
        return invalid(&format!("unknown tool: {name}"));
    }
    let reply = host.call(&name, &arguments);
    let text = reply.body.to_string();
    jsonrpc::result(
        id,
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": reply.body,
            "isError": reply.is_error
        }),
    )
}

enum Event {
    Line(String),
    Eof,
    Batch(ChangeBatch),
}

struct Options {
    vault: PathBuf,
    writer: String,
    tools: Option<Vec<&'static str>>,
}

fn selected_tools(value: &str) -> Result<Vec<&'static str>, String> {
    let mut names = Vec::new();
    for name in value.split(',').map(str::trim) {
        if name.is_empty() {
            return Err("--tools needs a comma-separated list of tool names".into());
        }
        let spec = tool_spec(name).ok_or_else(|| format!("unknown tool in --tools: {name}"))?;
        if names.contains(&spec.signature.name) {
            return Err(format!("duplicate tool in --tools: {name}"));
        }
        names.push(spec.signature.name);
    }
    Ok(names)
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut args = args.iter().map(String::as_str).peekable();
    if args.peek() == Some(&"mcp") {
        args.next();
    }
    let (mut vault, mut writer, mut tools) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag {
            "--workspace" | "--vault" => &mut vault,
            "--writer" => &mut writer,
            "--tools" => &mut tools,
            other => return Err(format!("unknown argument {other}")),
        };
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if slot.replace(value.to_string()).is_some() {
            return Err(format!("{flag} given twice"));
        }
    }
    let vault = vault.ok_or("--workspace <dir> is required")?;
    let writer = writer.unwrap_or_else(|| "mcp".into());
    if !valid_writer(&writer) {
        return Err(format!(
            "--writer {writer:?} must match [A-Za-z0-9_-]{{1,32}}"
        ));
    }
    if reserved_writer(&writer) {
        return Err(format!(
            "--writer {writer:?} is reserved for Basa itself (app, sync, hub)"
        ));
    }
    Ok(Options {
        vault: vault.into(),
        writer,
        tools: tools.as_deref().map(selected_tools).transpose()?,
    })
}

/// Runs the server until standard input closes. Returns the process exit code: 2 for a command
/// line that does not parse, 1 when the workspace cannot be opened.
pub fn run(args: Vec<String>) -> i32 {
    let options = match parse_args(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("basa mcp: {message}");
            return 2;
        }
    };
    // The person grants schema changes per writer in writers.json; the server's command line does not
    let schema = match crate::grants::schema_granted(&options.writer) {
        Ok(schema) => schema,
        Err(message) => {
            eprintln!("basa mcp: {message}");
            return 1;
        }
    };
    let mut host = match Host::open(&options.vault, &options.writer, schema, options.tools) {
        Ok(host) => host,
        Err(reply) => {
            let message = reply["message"]
                .as_str()
                .unwrap_or("cannot open the workspace");
            eprintln!("basa mcp: {message}");
            return 1;
        }
    };
    let (send, events) = mpsc::channel();
    let batches = send.clone();
    let _watcher = match Watcher::start(&options.vault, move |batch| {
        let _ = batches.send(Event::Batch(batch));
    }) {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            eprintln!("basa mcp: no file watcher, class \"direct\" cannot be observed: {error}");
            None
        }
    };
    thread::spawn(move || read_stdin(send));
    serve(&mut host, &events, &mut std::io::stdout().lock())
}

fn read_stdin(send: mpsc::Sender<Event>) {
    let mut input = std::io::stdin().lock();
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match input.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buffer).trim().to_string();
                if !line.is_empty() && send.send(Event::Line(line)).is_err() {
                    return;
                }
            }
        }
    }
    let _ = send.send(Event::Eof);
}

fn serve(host: &mut impl ToolHost, events: &Receiver<Event>, out: &mut impl Write) -> i32 {
    let mut queue: VecDeque<Event> = VecDeque::new();
    let mut subscriptions = Subscriptions::default();
    loop {
        // everything the watcher has delivered is applied before the next line is answered
        while let Ok(event) = events.try_recv() {
            queue.push_back(event);
        }
        let mut lines = VecDeque::new();
        for event in queue.drain(..) {
            match event {
                Event::Batch(batch) => {
                    if apply_batch(host, &mut subscriptions, batch, out).is_err() {
                        return 0;
                    }
                }
                other => lines.push_back(other),
            }
        }
        queue = lines;
        let event = match queue.pop_front() {
            Some(event) => event,
            None => match events.recv() {
                Ok(event) => event,
                Err(_) => return 0,
            },
        };
        match event {
            Event::Batch(batch) => {
                if apply_batch(host, &mut subscriptions, batch, out).is_err() {
                    return 0;
                }
            }
            Event::Eof => return 0,
            Event::Line(line) => {
                let Some(response) = handle_session_line(host, &line, Some(&mut subscriptions))
                else {
                    continue;
                };
                if write_message(out, &response).is_err() {
                    return 0; // the client is gone
                }
            }
        }
    }
}

fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    writeln!(out, "{message}")?;
    out.flush()
}

fn apply_batch(
    host: &mut impl ToolHost,
    subscriptions: &mut Subscriptions,
    batch: ChangeBatch,
    out: &mut impl Write,
) -> io::Result<()> {
    for report in &batch.reports {
        eprintln!("basa mcp: watcher: {report:?}");
    }
    host.observe(&batch.changed, &batch.removed);
    subscriptions
        .updates(host, &batch)
        .try_for_each(|update| write_message(out, &update))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        calls: Vec<(String, Value)>,
        observed: Vec<(Vec<String>, Vec<String>)>,
    }

    impl ToolHost for Fake {
        fn call(&mut self, name: &str, arguments: &Value) -> Reply {
            self.calls.push((name.to_string(), arguments.clone()));
            Reply {
                body: json!({ "tags": [] }),
                is_error: false,
            }
        }
        fn observe(&mut self, changed: &[String], removed: &[String]) {
            self.observed.push((changed.to_vec(), removed.to_vec()));
        }
    }

    fn fake() -> Fake {
        Fake {
            calls: vec![],
            observed: vec![],
        }
    }

    fn ask(host: &mut Fake, line: &str) -> Value {
        handle_line(host, line).expect("a reply")
    }

    #[test]
    fn stateless_initialize_advertises_reads_but_not_subscriptions() {
        let mut host = fake();
        for asked in ["2025-11-25", "2024-11-05", "2099-01-01"] {
            let line = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion": asked, "capabilities": {}, "clientInfo": {"name":"t","version":"1"}}});
            let reply = ask(&mut host, &line.to_string());
            assert_eq!(reply["id"], 1);
            assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
            assert_eq!(
                reply["result"]["capabilities"],
                json!({
                    "tools": {"listChanged": false},
                    "resources": {"subscribe": false, "listChanged": false},
                    "prompts": {"listChanged": false}
                })
            );
            assert_eq!(reply["result"]["serverInfo"]["name"], "basa");
            let instructions = reply["result"]["instructions"]
                .as_str()
                .expect("instructions");
            assert!(instructions.contains("basa guide"), "{instructions}");
            assert!(instructions.contains("base_revision"), "{instructions}");
            // An MCP client that never reads the guide still learns the hold rule
            for rule in [
                "sync_hold",
                "sync_release",
                "never release another writer's hold",
                "on_conflict: \"reject\"",
            ] {
                assert!(
                    instructions.contains(rule),
                    "{rule} missing: {instructions}"
                );
            }
        }
    }

    #[test]
    fn notifications_get_no_reply_and_ping_gets_an_empty_result() {
        let mut host = fake();
        assert!(
            handle_line(
                &mut host,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            )
            .is_none()
        );
        let reply = ask(&mut host, r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#);
        assert_eq!(reply, json!({"jsonrpc":"2.0","id":"p","result":{}}));
    }

    #[test]
    fn unknown_method_is_32601_and_garbage_is_32700() {
        let mut host = fake();
        let reply = ask(
            &mut host,
            r#"{"jsonrpc":"2.0","id":2,"method":"resources/unsupported"}"#,
        );
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(reply["id"], 2);
        let reply = ask(&mut host, "{nope");
        assert_eq!(reply["error"]["code"], -32700);
        assert_eq!(reply["id"], Value::Null);
    }

    #[test]
    fn tools_list_returns_every_tool_of_the_table() {
        let mut host = fake();
        let reply = ask(
            &mut host,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
        );
        assert_eq!(
            reply["result"]["tools"].as_array().unwrap().len(),
            crate::door::table::TOOLS.len()
        );
    }

    #[test]
    fn tools_call_wraps_the_reply_as_text_and_structured_content() {
        let mut host = fake();
        let line = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"list_tags","arguments":{}}}"#;
        let reply = ask(&mut host, line);
        let result = &reply["result"];
        assert_eq!(result["structuredContent"], json!({"tags": []}));
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(result["content"][0]["text"], r#"{"tags":[]}"#);
        assert_eq!(result["isError"], false);
        assert_eq!(host.calls.len(), 1);
    }

    #[test]
    fn arguments_may_be_absent_but_not_mistyped() {
        let mut host = fake();
        let reply = ask(
            &mut host,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_tags"}}"#,
        );
        assert!(reply["result"].is_object());
        let reply = ask(
            &mut host,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_tags","arguments":[1]}}"#,
        );
        assert_eq!(reply["error"]["code"], -32602);
    }

    #[test]
    fn unknown_tool_and_malformed_call_are_32602() {
        let mut host = fake();
        for params in [
            r#"{"name":"delete_vault","arguments":{}}"#,
            r#"{"arguments":{}}"#,
            r#"{"name":5}"#,
            "7",
        ] {
            let line =
                format!(r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{params}}}"#);
            let reply = ask(&mut host, &line);
            assert_eq!(reply["error"]["code"], -32602, "{params}");
        }
        assert!(host.calls.is_empty());
    }

    #[test]
    fn watcher_batches_are_applied_before_the_next_line() {
        let (send, events) = mpsc::channel();
        send.send(Event::Line(
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.into(),
        ))
        .unwrap();
        send.send(Event::Batch(ChangeBatch {
            changed: vec!["a.md".into()],
            removed: vec!["b.md".into()],
            reports: vec![],
        }))
        .unwrap();
        send.send(Event::Eof).unwrap();
        let mut host = fake();
        let mut out = Vec::new();
        assert_eq!(serve(&mut host, &events, &mut out), 0);
        assert_eq!(
            host.observed,
            vec![(vec!["a.md".to_string()], vec!["b.md".to_string()])]
        );
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn command_line_parsing() {
        let args = |a: &[&str]| {
            a.iter()
                .map(std::string::ToString::to_string)
                .collect::<Vec<_>>()
        };
        let ok = parse_args(&args(&["mcp", "--vault", "/v", "--writer", "agent-1"])).unwrap();
        assert_eq!(
            (ok.vault, ok.writer),
            (PathBuf::from("/v"), "agent-1".to_string())
        );
        assert_eq!(parse_args(&args(&["--vault", "/v"])).unwrap().writer, "mcp");
        assert!(parse_args(&args(&[])).is_err());
        assert!(parse_args(&args(&["--vault"])).is_err());
        assert!(parse_args(&args(&["--vault", "/v", "--writer", "bad name"])).is_err());
        assert!(parse_args(&args(&["--vault", "/v", "--bogus", "1"])).is_err());
        for names in [
            "",
            "read_page,",
            "read_page,missing",
            "read_page, read_page",
        ] {
            assert!(parse_args(&args(&["--vault", "/v", "--tools", names])).is_err());
        }
        // The grant is the person's writers.json, never a word of the server's command line
        assert!(
            parse_args(&args(&[
                "--vault",
                "/v",
                "--writer",
                "claude",
                "--grant-schema"
            ]))
            .is_err()
        );
    }
}
