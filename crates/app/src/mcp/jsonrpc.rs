//! JSON-RPC 2.0 framing for the MCP stdio transport: one message per line (`spec/AGENT-API.md`
//! section 6). Parsing never fails with a panic; a line that is not a usable message becomes an
//! `Incoming::Invalid` that carries the error to send back.

use serde_json::{Map, Value, json};

/// The only protocol revision this server implements.
pub const PROTOCOL_VERSION: &str = "2025-11-25";

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
    },
    /// A response from the client, which a server of tools never waits for.
    Response,
    /// Not a usable message; `id` is the request id when one could be read, else `null`.
    Invalid {
        id: Value,
        code: i64,
        message: String,
    },
}

pub fn parse(line: &str) -> Incoming {
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Incoming::Invalid {
                id: Value::Null,
                code: PARSE_ERROR,
                message: format!("parse error: {e}"),
            };
        }
    };
    let Value::Object(mut object) = value else {
        return invalid(Value::Null, "a message must be a JSON object");
    };
    let id = match object.remove("id") {
        None => None,
        Some(id @ (Value::String(_) | Value::Number(_))) => Some(id),
        Some(_) => return invalid(Value::Null, "id must be a string or a number"),
    };
    let method = match object.remove("method") {
        Some(Value::String(m)) => m,
        Some(_) => return invalid(id.unwrap_or(Value::Null), "method must be a string"),
        None if object.contains_key("result") || object.contains_key("error") => {
            return Incoming::Response;
        }
        None => return invalid(id.unwrap_or(Value::Null), "method is missing"),
    };
    match id {
        Some(id) => Incoming::Request {
            id,
            method,
            params: object.remove("params").unwrap_or(Value::Null),
        },
        None => Incoming::Notification { method },
    }
}

fn invalid(id: Value, message: &str) -> Incoming {
    Incoming::Invalid {
        id,
        code: INVALID_REQUEST,
        message: message.into(),
    }
}

pub fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// `params` as an object (`null` or absent is the empty object).
pub fn params_object(params: Value) -> Option<Map<String, Value>> {
    match params {
        Value::Null => Some(Map::new()),
        Value::Object(map) => Some(map),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_notification_and_response() {
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#),
            Incoming::Request {
                id: json!(7),
                method: "ping".into(),
                params: Value::Null
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            Incoming::Notification {
                method: "notifications/initialized".into()
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":"a","result":{}}"#),
            Incoming::Response
        );
    }

    #[test]
    fn unusable_lines_carry_the_error_to_send() {
        let Incoming::Invalid { id, code, .. } = parse("{not json") else {
            panic!("expected invalid")
        };
        assert_eq!((id, code), (Value::Null, PARSE_ERROR));
        let Incoming::Invalid { code, .. } = parse("[1,2]") else {
            panic!("expected invalid")
        };
        assert_eq!(code, INVALID_REQUEST);
        let Incoming::Invalid { id, code, .. } = parse(r#"{"jsonrpc":"2.0","id":3}"#) else {
            panic!("expected invalid")
        };
        assert_eq!((id, code), (json!(3), INVALID_REQUEST));
        let Incoming::Invalid { code, .. } = parse(r#"{"id":null,"method":"ping"}"#) else {
            panic!("expected invalid")
        };
        assert_eq!(code, INVALID_REQUEST);
    }
}
