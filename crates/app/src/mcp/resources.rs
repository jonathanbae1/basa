//! Resource reads use the tool door; subscriptions match watcher paths against page ids.

use std::collections::BTreeMap;

use basa_vault::watch::ChangeBatch;
use serde_json::{Value, json};

use super::jsonrpc;
use super::server::ToolHost;
use crate::door::args::is_page_id;

const GUIDE_URI: &str = "basa://guide";
const BLOCKS_URI: &str = "basa://blocks/schema";
const PAGE_PREFIX: &str = "basa://page/";
const DATABASE_PREFIX: &str = "basa://db/";
const SCHEMA_SUFFIX: &str = "/schema";
const MARKDOWN: &str = "text/markdown";
const JSON: &str = "application/json";

#[derive(Clone, Copy)]
enum Resource<'a> {
    Guide,
    Blocks,
    Page(&'a str),
    Schema(&'a str),
}

impl<'a> Resource<'a> {
    fn parse(uri: &'a str) -> Option<Self> {
        if uri == GUIDE_URI {
            return Some(Self::Guide);
        }
        if uri == BLOCKS_URI {
            return Some(Self::Blocks);
        }
        if let Some(id) = uri.strip_prefix(PAGE_PREFIX).filter(|id| is_page_id(id)) {
            return Some(Self::Page(id));
        }
        let id = uri
            .strip_prefix(DATABASE_PREFIX)?
            .strip_suffix(SCHEMA_SUFFIX)?;
        is_page_id(id).then_some(Self::Schema(id))
    }

    fn path(self, host: &impl ToolHost) -> Option<&str> {
        match self {
            Self::Guide | Self::Blocks => None,
            Self::Page(id) => host.resource_page_path(id, false),
            Self::Schema(id) => host.resource_page_path(id, true),
        }
    }

    fn mime_type(self) -> &'static str {
        match self {
            Self::Guide | Self::Page(_) => MARKDOWN,
            Self::Blocks | Self::Schema(_) => JSON,
        }
    }

    fn read(self, host: &mut impl ToolHost) -> Result<String, ReadError> {
        let (tool, args) = match self {
            Self::Guide => return Ok(crate::guide::GUIDE.into()),
            Self::Blocks => return Ok(basa_core::rich_blocks::schema().to_string()),
            Self::Page(id) => ("read_page", json!({"page": id, "format": "markdown"})),
            Self::Schema(id) => ("describe_database", json!({"database": id})),
        };
        // Unlike these tools, URIs accept only active page ids, never paths or database titles.
        if self.path(host).is_none() {
            return Err(ReadError::NotFound);
        }
        let mut reply = host.call(tool, &args);
        if reply.is_error {
            return Err(
                if reply.body["code"] == "not_found"
                    || reply.body["detail"]["reason"] == "not_a_database"
                {
                    ReadError::NotFound
                } else {
                    ReadError::Internal
                },
            );
        }
        if matches!(self, Self::Schema(_)) {
            Ok(reply.body.to_string())
        } else {
            match reply.body["content"].take() {
                Value::String(text) => Ok(text),
                _ => Err(ReadError::Internal),
            }
        }
    }
}

pub(super) fn list() -> Value {
    json!({"resources": [{
        "uri": GUIDE_URI,
        "name": "Basa agent guide",
        "description": "The full Basa primer for agents.",
        "mimeType": MARKDOWN
    }, {
        "uri": BLOCKS_URI,
        "name": "Rich block schema",
        "description": "Schema for display-only Markdown callouts and fences.",
        "mimeType": JSON
    }]})
}

pub(super) fn templates() -> Value {
    json!({"resourceTemplates": [
        {"uriTemplate": concat_uri(PAGE_PREFIX, ""), "name": "Page Markdown", "mimeType": MARKDOWN},
        {"uriTemplate": concat_uri(DATABASE_PREFIX, SCHEMA_SUFFIX), "name": "Database schema", "mimeType": JSON}
    ]})
}

fn concat_uri(prefix: &str, suffix: &str) -> String {
    format!("{prefix}{{id}}{suffix}")
}

enum ReadError {
    NotFound,
    Internal,
}

impl ReadError {
    fn response(self, id: &Value, uri: &str) -> Value {
        match self {
            Self::NotFound => json!({"jsonrpc": "2.0", "id": id, "error": {
                "code": -32002, "message": "Resource not found", "data": {"uri": uri}
            }}),
            Self::Internal => {
                jsonrpc::error(id, jsonrpc::INTERNAL_ERROR, "Could not read resource")
            }
        }
    }
}

/// One subscription set per stdio connection. Keep the last indexed path so that a rename or
/// removal still matches even when the refresh has already moved or removed the index entry.
#[derive(Default)]
pub(super) struct Subscriptions(BTreeMap<String, Option<String>>);

impl Subscriptions {
    pub(super) fn updates<'a>(
        &'a mut self,
        host: &'a impl ToolHost,
        batch: &'a ChangeBatch,
    ) -> impl Iterator<Item = Value> + 'a {
        self.0.iter_mut().filter_map(move |(uri, last_path)| {
            let next_path = Resource::parse(uri)?.path(host);
            let touched = |path: &str| {
                batch.changed.binary_search_by(|changed| changed.as_str().cmp(path)).is_ok()
                    || batch.removed.iter().any(|removed| {
                        removed == path
                            || path.strip_prefix(removed.as_str()).is_some_and(|s| s.starts_with('/'))
                    })
            };
            let changed = next_path.is_some_and(touched) || last_path.as_deref().is_some_and(touched);
            if changed && last_path.as_deref() != next_path {
                *last_path = next_path.map(str::to_owned);
            }
            changed.then(|| json!({"jsonrpc": "2.0", "method": "notifications/resources/updated", "params": {"uri": uri}}))
        })
    }
}

pub(super) enum Request<'a> {
    Read,
    Subscribe(&'a mut Subscriptions),
    Unsubscribe(&'a mut Subscriptions),
}

pub(super) fn handle(
    host: &mut impl ToolHost,
    id: &Value,
    params: Value,
    request: Request<'_>,
) -> Value {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return jsonrpc::error(id, jsonrpc::INVALID_PARAMS, "params.uri must be a string");
    };
    let Some(resource) = Resource::parse(uri) else {
        return ReadError::NotFound.response(id, uri);
    };
    let result = match request {
        Request::Read => match resource.read(host) {
            Ok(text) => {
                json!({"contents": [{"uri": uri, "mimeType": resource.mime_type(), "text": text}]})
            }
            Err(error) => return error.response(id, uri),
        },
        Request::Subscribe(subs) => {
            if !matches!(resource, Resource::Guide | Resource::Blocks) {
                let Some(path) = resource.path(host) else {
                    return ReadError::NotFound.response(id, uri);
                };
                subs.0.insert(uri.into(), Some(path.into()));
            }
            json!({})
        }
        Request::Unsubscribe(subs) => {
            subs.0.remove(uri);
            json!({})
        }
    };
    jsonrpc::result(id, result)
}
