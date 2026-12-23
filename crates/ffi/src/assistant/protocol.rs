//! Only a complete response is an instruction. Never mine prose, quoted examples or a
//! provider's native tool transcript for a JSON fragment to execute.
use serde_json::Value;

pub(super) const CORRECT: &str = r#"Your last response could not be read. Retry read-only. Return just one JSON object, no tool tags or prose. For records, use the embedded database id, not the containing page: {"rows":{"id":"database id","query":"relevant field values"}}. Wait for results, then answer with {"reply":"answer citing [[row title]]"}. Never include edits or drafts."#;

pub(super) enum Response<'a> {
    Answer(Value),
    Prose(&'a str),
    Invalid,
}

pub(super) fn protocol_text(text: &str) -> bool {
    [
        "<|start",
        "<|message",
        "<|channel",
        "<|recipient",
        "<|call",
        "<|end",
        "to=tool_",
        "to=functions.",
        "<message>",
        "</message>",
        "<function",
        "</function",
        "<tool_call",
        "</tool_call",
        "<tool_response",
        "tool_rows(",
    ]
    .iter()
    .any(|marker| text.contains(marker))
}

fn id(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn list(value: &Value) -> bool {
    id(value) || value.as_array().is_some_and(|items| items.iter().all(id))
}

/// `[{"tool": name, "arguments": {..}}]`. The retrieval call itself judges the name and the arguments.
fn calls(value: &Value) -> bool {
    value.as_array().is_some_and(|calls| {
        calls.iter().all(|call| {
            id(&call["tool"])
                && call["arguments"].is_object()
                && call.as_object().is_some_and(|o| o.len() == 2)
        })
    })
}

fn valid(key: &str, value: &Value) -> bool {
    match key {
        "reply" => value.as_str().is_some_and(|s| !protocol_text(s)),
        "rows" if value.is_object() => {
            id(&value["id"])
                && id(&value["query"])
                && value.as_object().is_some_and(|o| o.len() == 2)
        }
        "search" | "read" | "properties" | "rows" => list(value),
        "tasks" | "events" | "widget_schema" => value.is_boolean(),
        "retrieve" => calls(value),
        "edits" | "calendar_drafts" => value.is_array(),
        _ => false,
    }
}

pub(super) fn parse(raw: &str) -> Response<'_> {
    let raw = raw.trim();
    let text = raw
        .strip_prefix("<think>")
        .and_then(|s| s.split_once("</think>"))
        .map_or(raw, |(_, answer)| answer.trim());
    if text.is_empty() || protocol_text(text) || text.contains("<think>") {
        return Response::Invalid;
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        if text.starts_with('{')
            || text.starts_with("```json")
            || [
                "\"edits\"",
                "\"calendar_drafts\"",
                "\"rows\"",
                "\"retrieve\"",
                "\"read\"",
                "\"search\"",
                "\"properties\"",
                "\"reply\"",
                "\"tasks\"",
                "\"events\"",
                "\"widget_schema\"",
            ]
            .iter()
            .any(|key| text.contains('{') && text.contains(key))
        {
            return Response::Invalid;
        }
        return Response::Prose(text);
    };
    let Some(object) = value.as_object() else {
        return Response::Invalid;
    };
    if object.is_empty() || !object.iter().all(|(key, value)| valid(key, value)) {
        return Response::Invalid;
    }
    Response::Answer(value)
}

/// Even when the model echoes just a quoted example, whitespace changes must not
/// turn it into a request. This check never supplies input to the tool dispatcher.
pub(super) fn quoted(input: &str, answer: &Value) -> bool {
    input.match_indices('{').any(|(at, _)| {
        let Some(Ok(example)) = serde_json::Deserializer::from_str(&input[at..])
            .into_iter::<Value>()
            .next()
        else {
            return false;
        };
        answer.as_object().is_some_and(|object| {
            object
                .iter()
                .any(|(key, value)| key != "reply" && example.get(key) == Some(value))
        })
    })
}
