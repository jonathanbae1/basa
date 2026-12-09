//! The four doors of the agent API, each over its own copy of the same vault:
//! the command line, `basa mcp` on stdio, and a local `basa serve` hub's `POST /v1/call/<tool>`
//! and `POST /mcp` (the doors an agent reaches a hub through).

use crate::serve_common::{Server, add_token, init};
use crate::support::{Cli, McpClient, TestVault};
use serde_json::{Value, json};

/// The writer every door acts as; on the hub it is the token's name.
pub const WRITER: &str = "agent";

pub struct Obs {
    /// `{"exit": n}`, `{"is_error": b}` or `{"status": n}`, as the door signals it.
    pub signal: Value,
    pub reply: Value,
    /// What is wrong with how the door framed its answer (not the reply's own error).
    pub problem: Option<String>,
}

pub trait Caller {
    fn label(&self) -> &'static str;
    fn call(&mut self, tool: &str, args: &Value) -> Obs;
    /// The `tools` array of `tools/list`, for the doors that have one.
    fn tools_list(&mut self) -> Option<Value>;
}

// ---- command line ----

pub struct CliDoor {
    /// Keeps the vault's directory alive.
    _vault: TestVault,
    cli: Cli,
}

impl CliDoor {
    pub fn new(v: TestVault) -> CliDoor {
        let cli = v.cli_as(WRITER);
        CliDoor { _vault: v, cli }
    }
}

/// `(group, command, positional argument, writes)` of each tool on the command line.
fn command_of(tool: &str) -> (&'static [&'static str], Option<&'static str>, bool) {
    match tool {
        "list_pages" => (&["page", "list"], None, false),
        "read_page" => (&["page", "read"], Some("page"), false),
        "search_pages" => (&["search"], Some("query"), false),
        "create_page" => (&["page", "create"], None, true),
        "edit_page" => (&["page", "edit"], Some("page"), true),
        "append_to_page" => (&["page", "append"], Some("page"), true),
        "trash_page" => (&["page", "trash"], Some("page"), true),
        "todays_note" => (&["page", "today"], None, true),
        "list_tags" => (&["tags"], None, false),
        "get_graph" => (&["graph"], None, false),
        "list_rows" => (&["db", "rows"], Some("database"), false),
        "update_row" => (&["db", "update-row"], Some("row"), true),
        "update_page_tags" => (&["page", "tags"], Some("page"), true),
        "page_history" => (&["page", "history"], Some("page"), false),
        "page_diff" => (&["page", "diff"], Some("page"), false),
        "restore_page" => (&["page", "restore"], Some("page"), true),
        "sync_hold" => (&["sync", "hold"], None, true),
        "sync_release" => (&["sync", "release"], None, true),
        "add_attachment" => (&["file", "add"], Some("name"), true),
        other => panic!("no command line for the tool {other}"),
    }
}

/// Arguments longer than this go through a file, as in `support::Cli`.
const INLINE_LIMIT: usize = 60 * 1024;

impl Caller for CliDoor {
    fn label(&self) -> &'static str {
        "cli"
    }
    fn call(&mut self, tool: &str, args: &Value) -> Obs {
        let (words, positional, writes) = command_of(tool);
        let mut argv: Vec<String> = words.iter().map(std::string::ToString::to_string).collect();
        let map = args.as_object().expect("arguments are an object");
        if let Some(p) = positional
            && let Some(v) = map.get(p)
        {
            argv.push(v.as_str().expect("a positional is text").to_string());
        }
        let file = |name: &str, text: &str, ext: &str| {
            self.cli
                .scratch_file(
                    &format!("{name}-{}.{ext}", crate::support::unique_suffix()),
                    text,
                )
                .display()
                .to_string()
        };
        for (key, value) in map {
            if Some(key.as_str()) == positional {
                continue;
            }
            let flag = match key.as_str() {
                "tags" if tool != "get_graph" => "--tag".to_string(),
                other => format!("--{}", other.replace('_', "-")),
            };
            match value {
                Value::String(s) if key == "content" && s.len() > INLINE_LIMIT => {
                    argv.push("--content-file".into());
                    argv.push(file("content", s, "txt"));
                }
                Value::String(s) => {
                    argv.push(flag);
                    argv.push(s.clone());
                }
                Value::Array(items)
                    if key == "tags" && tool != "get_graph" || key == "resolves" =>
                {
                    for item in items {
                        argv.push(flag.clone());
                        argv.push(item.as_str().expect("text list").to_string());
                    }
                }
                Value::Null => {
                    argv.push(flag);
                    argv.push("null".into());
                }
                Value::Bool(_) | Value::Number(_) => {
                    argv.push(flag);
                    argv.push(value.to_string());
                }
                composite => {
                    let text = composite.to_string();
                    argv.push(flag);
                    argv.push(if text.len() > INLINE_LIMIT {
                        format!("@{}", file(key, &text, "json"))
                    } else {
                        text
                    });
                }
            }
        }
        let reply = self.cli.run_args(&argv, writes);
        Obs {
            signal: json!({ "exit": reply.exit }),
            reply: reply.json,
            problem: reply.problem,
        }
    }
    fn tools_list(&mut self) -> Option<Value> {
        None
    }
}

// ---- `basa mcp` on stdio ----

pub struct McpDoor {
    /// Keeps the vault's directory alive.
    _vault: TestVault,
    mcp: McpClient,
}

impl McpDoor {
    pub fn new(v: TestVault) -> McpDoor {
        let mcp = v.mcp(WRITER);
        McpDoor { _vault: v, mcp }
    }
}

impl Caller for McpDoor {
    fn label(&self) -> &'static str {
        "mcp"
    }
    fn call(&mut self, tool: &str, args: &Value) -> Obs {
        let reply = self.mcp.call(tool, args.clone());
        Obs {
            signal: json!({ "is_error": reply.is_error }),
            reply: reply.json,
            problem: reply.problem,
        }
    }
    fn tools_list(&mut self) -> Option<Value> {
        let response = self.mcp.request("tools/list", json!({}));
        response.pointer("/result/tools").cloned()
    }
}

// ---- the hub ----

/// A local hub over its own vault copy and a token named `agent` (and one per name in `others`).
pub struct Hub {
    pub v: TestVault,
    pub server: Server,
    pub token: String,
    pub others: Vec<(String, String)>,
}

impl Hub {
    pub fn start(v: TestVault) -> Hub {
        Hub::start_with(v, &[])
    }

    pub fn start_with(v: TestVault, others: &[&str]) -> Hub {
        init(&v);
        let token = add_token(&v, WRITER, true);
        let others = others
            .iter()
            .map(|n| (n.to_string(), add_token(&v, n, true)))
            .collect();
        let server = Server::start(&v);
        Hub {
            v,
            server,
            token,
            others,
        }
    }

    /// `POST /v1/call/<tool>` as the agent token `writer`; the reply and the HTTP status.
    pub fn call_as(&self, writer: &str, tool: &str, args: &Value) -> (u16, Value) {
        let token = if writer == WRITER {
            &self.token
        } else {
            &self
                .others
                .iter()
                .find(|(n, _)| n == writer)
                .expect("a token of that name")
                .1
        };
        let response = self.server.call(token, tool, args);
        (response.status, response.json())
    }
}

pub struct HttpDoor {
    pub hub: Hub,
}

impl Caller for HttpDoor {
    fn label(&self) -> &'static str {
        "http"
    }
    fn call(&mut self, tool: &str, args: &Value) -> Obs {
        let response = self.hub.server.call(&self.hub.token, tool, args);
        let reply = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
        Obs {
            signal: json!({ "status": response.status }),
            problem: reply
                .is_null()
                .then(|| format!("body is not JSON: {}", response.text())),
            reply,
        }
    }
    fn tools_list(&mut self) -> Option<Value> {
        None
    }
}

pub struct HubMcpDoor {
    pub hub: Hub,
    next_id: u64,
}

impl HubMcpDoor {
    pub fn new(hub: Hub) -> HubMcpDoor {
        HubMcpDoor { hub, next_id: 1 }
    }

    pub fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let response = self.hub.server.post(
            "/mcp",
            Some(&self.hub.token),
            message.to_string().as_bytes(),
        );
        assert_eq!(
            response.status,
            200,
            "POST /mcp {method}: {}",
            response.text()
        );
        response.json()
    }
}

impl Caller for HubMcpDoor {
    fn label(&self) -> &'static str {
        "hub_mcp"
    }
    fn call(&mut self, tool: &str, args: &Value) -> Obs {
        let response = self.rpc("tools/call", json!({ "name": tool, "arguments": args }));
        let result = response.get("result").cloned().unwrap_or(Value::Null);
        let reply = result
            .get("structuredContent")
            .cloned()
            .unwrap_or(Value::Null);
        let mut problem = None;
        if reply.is_null() {
            problem = Some(format!("no structuredContent in {response}"));
        } else if serde_json::from_str::<Value>(
            result
                .pointer("/content/0/text")
                .and_then(Value::as_str)
                .unwrap_or(""),
        )
        .ok()
        .as_ref()
            != Some(&reply)
        {
            problem = Some("content[0].text differs from structuredContent".into());
        }
        Obs {
            signal: json!({ "is_error": result.get("isError").cloned().unwrap_or(Value::Null) }),
            reply,
            problem,
        }
    }
    fn tools_list(&mut self) -> Option<Value> {
        self.rpc("tools/list", json!({}))
            .pointer("/result/tools")
            .cloned()
    }
}

/// The doors, in the order a call is recorded.
pub const DOORS: [&str; 4] = ["cli", "mcp", "http", "hub_mcp"];

/// The door `kind` (one of `DOORS`) over its own copy of the vault in `source`.
pub fn make_door(kind: &str, label: &str, source: &std::path::Path) -> Box<dyn Caller + Send> {
    let copy = || TestVault::from_dir(&format!("{label}-{kind}"), source);
    match kind {
        "cli" => Box::new(CliDoor::new(copy())),
        "mcp" => Box::new(McpDoor::new(copy())),
        "http" => Box::new(HttpDoor {
            hub: Hub::start(copy()),
        }),
        "hub_mcp" => Box::new(HubMcpDoor::new(Hub::start(copy()))),
        other => panic!("no door {other}"),
    }
}
