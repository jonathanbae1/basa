//! The request and reply shapes of the chat-completions route and of Claude's messages route, whole or as an event
//! stream.

use serde_json::{Value, json};

use super::{Ask, Batch, Failure, Message, Output, Role, State, Step, ToolCall, preview};

/// The longest answer asked of Claude's API, which wants a number.
const ANSWER_TOKENS: u32 = 8192;

const CUT: &str = "The answer was cut off because it was too long. Ask for less at once.";
const UNFINISHED: &str = "The connection to the model ended before its answer was complete.";
const NOT_A_REPLY: &str =
    "The server's reply is not one a model gives. Check the address; it usually ends in /v1.";

pub(super) fn rejected(message: impl Into<String>) -> Failure {
    Failure::Failed(State::Rejected, message.into())
}

fn role(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::Person => "user",
        Role::Assistant => "assistant",
    }
}

fn plain(message: &Message) -> Value {
    json!({"role": role(message.role), "content": message.text})
}

/// The messages before and of this turn that are not tool calls or their results.
fn messages<'a>(ask: &Ask<'a>) -> impl Iterator<Item = &'a Message> {
    let later = ask.steps.iter().filter_map(|step| match step {
        Step::Message(message) => Some(message),
        Step::Tools { .. } => None,
    });
    ask.messages.iter().chain(later)
}

pub(super) fn request(claude: bool, model: &str, ask: &Ask<'_>) -> Value {
    let mut body = if claude {
        claude_request(model, ask)
    } else {
        chat_request(model, ask)
    };
    if !ask.tools.is_empty() {
        let tools = ask.tools.iter().map(|tool| {
            if claude {
                json!({"name": tool.name, "description": tool.description, "input_schema": tool.schema})
            } else {
                json!({"type": "function", "function":
                    {"name": tool.name, "description": tool.description, "parameters": tool.schema}})
            }
        });
        body["tools"] = tools.collect();
        // the chat route ends a turn only through a tool; Claude's refuses a forced choice while it is thinking
        if !claude {
            body["tool_choice"] = json!("required");
        }
    }
    body
}

fn claude_request(model: &str, ask: &Ask<'_>) -> Value {
    let system: Vec<&str> = messages(ask)
        .filter(|message| message.role == Role::System)
        .map(|message| message.text.as_str())
        .collect();
    let mut turns: Vec<Value> = ask
        .messages
        .iter()
        .filter(|message| message.role != Role::System)
        .map(plain)
        .collect();
    for step in ask.steps {
        match step {
            Step::Message(message) if message.role != Role::System => turns.push(plain(message)),
            Step::Message(_) => {}
            Step::Tools { batch, results } => {
                turns.push(json!({"role": "assistant", "content": batch.blocks}));
                let results: Vec<Value> = batch
                    .calls
                    .iter()
                    .zip(results)
                    .map(|(call, result)| {
                        json!({"type": "tool_result", "tool_use_id": call.id, "content": result})
                    })
                    .collect();
                turns.push(json!({"role": "user", "content": results}));
            }
        }
    }
    json!({"model": model, "max_tokens": ANSWER_TOKENS, "stream": true, "system": system.join("\n\n"),
        "messages": turns})
}

fn chat_request(model: &str, ask: &Ask<'_>) -> Value {
    let mut turns: Vec<Value> = ask.messages.iter().map(plain).collect();
    for step in ask.steps {
        match step {
            Step::Message(message) => turns.push(plain(message)),
            Step::Tools { batch, results } => {
                let calls: Vec<Value> = batch
                    .calls
                    .iter()
                    .map(|call| {
                        let arguments = Value::Object(call.arguments.clone()).to_string();
                        json!({"id": call.id, "type": "function",
                            "function": {"name": call.name, "arguments": arguments}})
                    })
                    .collect();
                let content = Some(&batch.text).filter(|text| !text.is_empty());
                turns.push(json!({"role": "assistant", "content": content, "tool_calls": calls}));
                for (call, result) in batch.calls.iter().zip(results) {
                    turns.push(json!({"role": "tool", "tool_call_id": call.id, "content": result}));
                }
            }
        }
    }
    json!({"model": model, "stream": true, "messages": turns})
}

/// What arrives while a reply is read.
pub(super) enum Heard<'a> {
    Text(&'a str),
    /// A piece of the arguments of the call at `index` among the calls of this reply.
    Call {
        index: usize,
        name: &'a str,
        arguments: &'a str,
    },
}

#[derive(Default)]
struct Call {
    /// The server's number for the call, or on Claude's route the number of its block.
    key: u64,
    id: String,
    name: String,
    arguments: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Complete,
    Cut,
    Refused,
}

/// One reply being read.
#[derive(Default)]
pub(super) struct Reading {
    claude: bool,
    /// Whether the reply is one JSON object and not an event stream; known from its first character.
    whole: Option<bool>,
    /// The whole reply, or the line of the event stream that is not yet complete.
    pending: Vec<u8>,
    /// The data of the event that is not yet complete.
    data: String,
    events: usize,
    text: String,
    calls: Vec<Call>,
    /// The content blocks of Claude's reply.
    blocks: Vec<Value>,
    stop: Option<End>,
    /// Claude's stream says when a message is complete; without it the stop reason is not believed.
    closed: bool,
    /// The calls do not fit together.
    broken: bool,
    /// The tokens read and written, as far as the provider says.
    input: Option<u64>,
    output: Option<u64>,
}

impl Reading {
    pub fn new(claude: bool) -> Reading {
        Reading {
            claude,
            ..Reading::default()
        }
    }

    pub fn push(&mut self, bytes: &[u8], heard: &mut dyn FnMut(Heard<'_>)) -> Result<(), Failure> {
        self.pending.extend_from_slice(bytes);
        if self.whole.is_none() {
            let first = self.pending.iter().find(|byte| !byte.is_ascii_whitespace());
            self.whole = first.map(|&byte| byte == b'{');
        }
        if self.whole != Some(false) {
            return Ok(());
        }
        let mut start = 0;
        while let Some(end) = self.pending[start..].iter().position(|&byte| byte == b'\n') {
            let line = std::str::from_utf8(&self.pending[start..start + end])
                .map_err(|_| rejected(NOT_A_REPLY))?
                .trim_end_matches('\r');
            start += end + 1;
            if line.is_empty() {
                let data = std::mem::take(&mut self.data);
                self.event(&data, heard)?;
            } else if let Some(data) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(data.strip_prefix(' ').unwrap_or(data));
            }
        }
        self.pending.drain(..start);
        Ok(())
    }

    fn event(&mut self, data: &str, heard: &mut dyn FnMut(Heard<'_>)) -> Result<(), Failure> {
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let event: Value = serde_json::from_str(data).map_err(|_| rejected(NOT_A_REPLY))?;
        // the provider's words stay here: they can quote what was sent
        if !event["error"].is_null() {
            return Err(rejected(
                "The provider stopped with an error. Try again later or choose another model.",
            ));
        }
        self.events += 1;
        if self.claude {
            self.claude_event(&event, heard);
        } else {
            self.chat_event(&event, heard);
        }
        Ok(())
    }

    fn count(&mut self, input: &Value, output: &Value) {
        self.input = input.as_u64().or(self.input);
        self.output = output.as_u64().or(self.output);
    }

    fn chat_count(&mut self, usage: &Value) {
        self.count(&usage["prompt_tokens"], &usage["completion_tokens"]);
    }

    fn chat_event(&mut self, event: &Value, heard: &mut dyn FnMut(Heard<'_>)) {
        self.chat_count(&event["usage"]);
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str().filter(|text| !text.is_empty()) {
            self.text.push_str(text);
            heard(Heard::Text(text));
        }
        if delta["refusal"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
        {
            self.stop = Some(End::Refused);
        }
        for piece in delta["tool_calls"].as_array().into_iter().flatten() {
            let Some(key) = piece["index"].as_u64() else {
                self.broken = true;
                continue;
            };
            let index = self.calls.iter().position(|call| call.key == key);
            let index = index.unwrap_or_else(|| {
                self.calls.push(Call {
                    key,
                    ..Call::default()
                });
                self.calls.len() - 1
            });
            let call = &mut self.calls[index];
            for (held, new) in [
                (&mut call.id, &piece["id"]),
                (&mut call.name, &piece["function"]["name"]),
            ] {
                if let Some(new) = new.as_str().filter(|new| !new.is_empty()) {
                    if held.is_empty() {
                        new.clone_into(held);
                    } else if held != new {
                        self.broken = true;
                    }
                }
            }
            if let Some(arguments) = piece["function"]["arguments"].as_str() {
                call.arguments.push_str(arguments);
                heard(Heard::Call {
                    index,
                    name: &call.name,
                    arguments,
                });
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.chat_stop(reason);
        }
    }

    fn chat_stop(&mut self, reason: &str) {
        if self.stop != Some(End::Refused) {
            self.stop = Some(match reason {
                "length" => End::Cut,
                "content_filter" => End::Refused,
                _ => End::Complete,
            });
        }
    }

    fn claude_stop(&mut self, reason: &str) {
        self.stop = match reason {
            "end_turn" | "tool_use" | "stop_sequence" => Some(End::Complete),
            "max_tokens" | "model_context_window_exceeded" => Some(End::Cut),
            "refusal" => Some(End::Refused),
            _ => None,
        };
    }

    fn claude_event(&mut self, event: &Value, heard: &mut dyn FnMut(Heard<'_>)) {
        let at = event["index"].as_u64().unwrap_or_default();
        let index = usize::try_from(at).unwrap_or(usize::MAX);
        match event["type"].as_str() {
            Some("content_block_start") => {
                let block = event["content_block"].clone();
                if index != self.blocks.len() || !block.is_object() {
                    self.broken = true;
                    return;
                }
                if block["type"] == "tool_use" {
                    self.calls.push(Call {
                        key: at,
                        id: block["id"].as_str().unwrap_or_default().to_owned(),
                        name: block["name"].as_str().unwrap_or_default().to_owned(),
                        arguments: String::new(),
                    });
                }
                if let Some(text) = block["text"].as_str().filter(|text| !text.is_empty()) {
                    self.text.push_str(text);
                    heard(Heard::Text(text));
                }
                self.blocks.push(block);
            }
            Some("content_block_delta") => {
                let delta = &event["delta"];
                let Some(block) = self.blocks.get_mut(index) else {
                    self.broken = true;
                    return;
                };
                let (field, piece) = match delta["type"].as_str() {
                    Some("text_delta") => ("text", &delta["text"]),
                    Some("thinking_delta") => ("thinking", &delta["thinking"]),
                    Some("signature_delta") => ("signature", &delta["signature"]),
                    Some("input_json_delta") => {
                        let arguments = delta["partial_json"].as_str().unwrap_or_default();
                        let Some(index) = self.calls.iter().position(|call| call.key == at) else {
                            self.broken = true;
                            return;
                        };
                        let call = &mut self.calls[index];
                        call.arguments.push_str(arguments);
                        heard(Heard::Call {
                            index,
                            name: &call.name,
                            arguments,
                        });
                        return;
                    }
                    _ => return,
                };
                let piece = piece.as_str().unwrap_or_default();
                match &mut block[field] {
                    Value::String(held) => held.push_str(piece),
                    empty => *empty = piece.into(),
                }
                if field == "text" {
                    self.text.push_str(piece);
                    heard(Heard::Text(piece));
                }
            }
            // the output count at the start is not the reply's
            Some("message_start") => {
                self.count(&event["message"]["usage"]["input_tokens"], &Value::Null);
            }
            Some("message_delta") => {
                let usage = &event["usage"];
                self.count(&usage["input_tokens"], &usage["output_tokens"]);
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.claude_stop(reason);
                }
            }
            Some("message_stop") => self.closed = true,
            _ => {}
        }
    }

    /// Reads a reply that came as one object.
    fn read_whole(&mut self) -> Result<(), Failure> {
        let mut reply: Value =
            serde_json::from_slice(&self.pending).map_err(|_| rejected(NOT_A_REPLY))?;
        self.events = 1;
        self.closed = true;
        if self.claude {
            let usage = &reply["usage"];
            self.count(&usage["input_tokens"], &usage["output_tokens"]);
            let reason = reply["stop_reason"].as_str().map(str::to_owned);
            self.stop = Some(End::Complete);
            if let Some(reason) = reason {
                self.claude_stop(&reason);
            }
            let Value::Array(blocks) = reply["content"].take() else {
                return Ok(());
            };
            for (key, block) in (0..).zip(&blocks) {
                if let Some(text) = block["text"].as_str() {
                    self.text.push_str(text);
                }
                if block["type"] == "tool_use" {
                    self.calls.push(Call {
                        key,
                        id: block["id"].as_str().unwrap_or_default().to_owned(),
                        name: block["name"].as_str().unwrap_or_default().to_owned(),
                        arguments: block["input"].to_string(),
                    });
                }
            }
            self.blocks = blocks;
        } else {
            self.chat_count(&reply["usage"]);
            let choice = &reply["choices"][0];
            let message = &choice["message"];
            message["content"]
                .as_str()
                .unwrap_or_default()
                .clone_into(&mut self.text);
            if message["refusal"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
            {
                self.stop = Some(End::Refused);
            }
            for piece in message["tool_calls"].as_array().into_iter().flatten() {
                let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
                self.calls.push(Call {
                    key: 0,
                    id: text(&piece["id"]),
                    name: text(&piece["function"]["name"]),
                    arguments: text(&piece["function"]["arguments"]),
                });
            }
            // servers on this computer can leave the reason out
            self.chat_stop(choice["finish_reason"].as_str().unwrap_or_default());
        }
        Ok(())
    }

    /// The reply, checked. Calls that cannot be run as they are come back as an empty frame, for the caller to refuse.
    pub fn finish(
        mut self,
        ask: &Ask<'_>,
        counted: &mut dyn FnMut(u64, u64),
    ) -> Result<Output, Failure> {
        match self.whole {
            Some(true) => self.read_whole()?,
            Some(false) => {
                // a last event without its blank line
                if !self.pending.is_empty() {
                    self.push(b"\n", &mut |_| {})?;
                }
                if !self.data.is_empty() {
                    let data = std::mem::take(&mut self.data);
                    self.event(&data, &mut |_| {})?;
                }
            }
            None => {}
        }
        if self.events == 0 {
            return Err(rejected(NOT_A_REPLY));
        }
        if let (Some(input), Some(output)) = (self.input, self.output) {
            counted(input, output);
        }
        let end = self.stop.filter(|_| self.closed || !self.claude);
        if end == Some(End::Refused) {
            return Err(rejected("The model refused to answer."));
        }
        if self.calls.is_empty() && !self.broken {
            return match end {
                Some(End::Complete) => Ok(Output::Frame(self.text)),
                Some(End::Cut) => Err(rejected(CUT)),
                _ => Err(Failure::Failed(State::Unreachable, UNFINISHED.to_owned())),
            };
        }
        let unusable = Ok(Output::Frame(String::new()));
        if end != Some(End::Complete) || self.broken {
            return unusable;
        }
        let mut calls: Vec<ToolCall> = Vec::with_capacity(self.calls.len());
        for call in &self.calls {
            // Claude streams no input for a call without arguments; its block holds the empty object
            let started = usize::try_from(call.key)
                .ok()
                .filter(|_| self.claude && call.arguments.is_empty())
                .map(|index| self.blocks[index]["input"].to_string());
            let arguments = started.as_deref().unwrap_or(&call.arguments);
            let Some(arguments) = preview::strict_object(arguments) else {
                return unusable;
            };
            let known = ask.tools.iter().any(|tool| tool.name == call.name);
            let repeated = calls.iter().any(|seen| seen.id == call.id);
            if call.id.is_empty() || !known || repeated {
                return unusable;
            }
            calls.push(ToolCall {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments,
            });
        }
        let mut blocks = self.blocks;
        if self.claude {
            for (call, read) in calls.iter().zip(&self.calls) {
                if let Some(block) = usize::try_from(read.key)
                    .ok()
                    .and_then(|index| blocks.get_mut(index))
                {
                    block["input"] = Value::Object(call.arguments.clone());
                }
            }
            // the route refuses an empty text block it is sent back
            blocks.retain(|block| block["type"] != "text" || block["text"] != "");
        }
        Ok(Output::Calls(Batch {
            calls,
            text: self.text,
            blocks,
        }))
    }
}
