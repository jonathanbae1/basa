//! Streaming, native calls and stopping against a stand-in server on this computer.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use serde_json::json;

use super::*;

/// A server for one request, which `answer` replies to. Returns its address and what it was asked.
fn server(answer: impl FnOnce(&mut TcpStream) + Send + 'static) -> (String, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (seen, asked) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            if line.trim().is_empty() {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let _ = seen.send(if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        });
        answer(&mut stream);
    });
    (base, asked)
}

/// Replies with `body` as one object.
fn whole(status: u16, body: &Value) -> impl FnOnce(&mut TcpStream) + Send + 'static {
    let body = body.to_string();
    move |stream| {
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

/// Sends `events` as an event stream, in pieces that split lines and characters.
fn stream(events: &[Value]) -> impl FnOnce(&mut TcpStream) + Send + 'static {
    let mut body: String = events
        .iter()
        .map(|event| format!("data: {event}\r\n\r\n"))
        .collect();
    body.push_str("data: [DONE]\r\n\r\n");
    move |stream| {
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
            )
            .unwrap();
        for piece in body.as_bytes().chunks(7) {
            if stream.write_all(piece).is_err() {
                return;
            }
            stream.flush().unwrap();
        }
    }
}

fn tools() -> Vec<ToolSpec> {
    ["find_passages", "finish_turn"]
        .map(|name| ToolSpec {
            name: name.to_owned(),
            description: String::new(),
            schema: json!({"type": "object"}),
        })
        .into()
}

/// One turn with a local server, and what was shown of it.
fn turn(
    base: &str,
    claude: bool,
    tools: &[ToolSpec],
    steps: &[Step],
    stop: &dyn Fn() -> bool,
) -> (Result<Output, Failure>, Vec<String>) {
    let mut server = Server::new(base, None).ok().unwrap();
    server.claude = claude;
    let shown = RefCell::new(Vec::new());
    let admit = |_: &Map<String, Value>| true;
    let emit = |preview: Preview<'_>| {
        shown.borrow_mut().push(match preview {
            Preview::Delta(text) => text.to_owned(),
            Preview::Reset => "<reset>".to_owned(),
            Preview::Usage { input, output } => format!("<{input}:{output}>"),
        });
    };
    let live = Live {
        admit: &admit,
        emit: &emit,
    };
    let mut preview = preview::Shown::new(Some(&live));
    let messages = [
        Message::new(Role::System, "rules"),
        Message::new(Role::Person, "question"),
    ];
    let ask = Ask {
        messages: &messages,
        steps,
        tools,
    };
    let reply = server.turn("m", &ask, &mut preview, stop);
    (reply, shown.into_inner())
}

fn choice(delta: Value, reason: Option<&str>) -> Value {
    json!({"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]})
}

fn call(index: u64, id: &str, name: &str, arguments: &str) -> Value {
    choice(
        json!({"tool_calls": [{"index": index, "id": id, "function": {"name": name, "arguments": arguments}}]}),
        None,
    )
}

fn more(index: u64, arguments: &str) -> Value {
    choice(
        json!({"tool_calls": [{"index": index, "function": {"arguments": arguments}}]}),
        None,
    )
}

fn calls(reply: Result<Output, Failure>) -> Batch {
    let Ok(Output::Calls(batch)) = reply else {
        panic!("no calls");
    };
    batch
}

#[test]
fn a_streamed_text_frame_shows_as_it_arrives_and_comes_back_whole() {
    let frame = r#"{"type":"answer","text":"Soup 국 is ready."}"#;
    let events: Vec<Value> = frame
        .chars()
        .map(|c| choice(json!({"content": c}), None))
        .chain([choice(json!({}), Some("stop"))])
        .collect();
    let (base, asked) = server(stream(&events));
    let (reply, shown) = turn(&base, false, &[], &[], &|| false);
    assert!(matches!(reply, Ok(Output::Frame(text)) if text == frame));
    assert!(shown.len() > 3, "{shown:?}");
    assert_eq!(shown.concat(), "Soup 국 is ready.");
    let asked = asked.recv().unwrap();
    assert_eq!(asked["stream"], true);
    assert!(asked.get("tools").is_none());
}

#[test]
fn native_chat_calls_keep_their_ids_and_go_back_with_their_results() {
    let (base, asked) = server(stream(&[
        call(0, "a", "find_passages", r#"{"query":"#),
        call(1, "b", "find_passages", r#"{"query":"two"}"#),
        more(0, r#""one"}"#),
        choice(json!({}), Some("tool_calls")),
    ]));
    let (reply, shown) = turn(&base, false, &tools(), &[], &|| false);
    let batch = calls(reply);
    assert_eq!(
        asked.recv().unwrap()["tools"][1]["function"]["name"],
        "finish_turn"
    );
    let read: Vec<(&str, &Value)> = batch
        .calls
        .iter()
        .map(|call| (call.id.as_str(), &call.arguments["query"]))
        .collect();
    assert_eq!(read, [("a", &json!("one")), ("b", &json!("two"))]);
    assert!(shown.is_empty());

    let steps = [Step::Tools {
        batch,
        results: vec!["first".to_owned(), "second".to_owned()],
    }];
    let finish = r#"{"type":"answer","text":"Done."}"#;
    let (base, asked) = server(stream(&[
        call(0, "c", "finish_turn", &finish[..30]),
        more(0, &finish[30..]),
        choice(json!({}), Some("tool_calls")),
    ]));
    let (reply, shown) = turn(&base, false, &tools(), &steps, &|| false);
    assert_eq!(calls(reply).calls[0].arguments["text"], "Done.");
    assert_eq!(shown.concat(), "Done.");
    let turns = asked.recv().unwrap()["messages"].take();
    assert_eq!(turns[2]["tool_calls"][1]["id"], "b");
    assert_eq!(
        turns[3],
        json!({"role": "tool", "tool_call_id": "a", "content": "first"})
    );
    assert_eq!(turns[4]["tool_call_id"], "b");
}

#[test]
fn claude_calls_come_back_with_the_thought_that_led_to_them() {
    let start = |index: u64, block: Value| json!({"type": "content_block_start", "index": index, "content_block": block});
    let delta = |index: u64, delta: Value| json!({"type": "content_block_delta", "index": index, "delta": delta});
    let (base, _) = server(stream(&[
        start(
            0,
            json!({"type": "thinking", "thinking": "", "signature": ""}),
        ),
        delta(0, json!({"type": "thinking_delta", "thinking": "hm"})),
        delta(0, json!({"type": "signature_delta", "signature": "sig"})),
        start(
            1,
            json!({"type": "tool_use", "id": "t", "name": "find_passages", "input": {}}),
        ),
        delta(
            1,
            json!({"type": "input_json_delta", "partial_json": "{\"query\":\"q\"}"}),
        ),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        json!({"type": "message_stop"}),
    ]));
    let (reply, shown) = turn(&base, true, &tools(), &[], &|| false);
    let batch = calls(reply);
    assert_eq!(batch.calls[0].arguments["query"], "q");
    assert!(
        shown.is_empty(),
        "a thought or an argument was shown: {shown:?}"
    );

    let steps = [Step::Tools {
        batch,
        results: vec!["found".to_owned()],
    }];
    let (base, asked) = server(stream(&[json!({"type": "message_stop"})]));
    let _ = turn(&base, true, &tools(), &steps, &|| false);
    let asked = asked.recv().unwrap();
    assert_eq!(asked["system"], "rules");
    assert_eq!(asked["messages"][1]["content"][0]["signature"], "sig");
    assert_eq!(asked["messages"][1]["content"][1]["input"]["query"], "q");
    assert_eq!(asked["messages"][2]["content"][0]["tool_use_id"], "t");
}

#[test]
fn calls_that_cannot_be_run_as_they_came_are_not_returned() {
    let end = || choice(json!({}), Some("tool_calls"));
    for events in [
        vec![
            call(0, "a", "find_passages", r#"{"query":1,"query":2}"#),
            end(),
        ],
        vec![call(0, "a", "find_passages", r#"{"query":1}{}"#), end()],
        vec![call(0, "a", "find_passages", ""), end()],
        vec![call(0, "a", "delete_all", "{}"), end()],
        vec![
            call(0, "a", "find_passages", "{}"),
            call(1, "a", "find_passages", "{}"),
            end(),
        ],
        vec![
            call(0, "a", "find_passages", "{}"),
            choice(json!({}), Some("length")),
        ],
        // the stream ends without saying the reply is complete
        vec![call(0, "a", "find_passages", "{}")],
    ] {
        let (base, _) = server(stream(&events));
        let (reply, _) = turn(&base, false, &tools(), &[], &|| false);
        assert!(
            matches!(&reply, Ok(Output::Frame(text)) if text.is_empty()),
            "{events:?}"
        );
    }
}

#[test]
fn a_cut_refused_or_unfinished_answer_is_an_error_and_takes_the_preview_back() {
    let part = || choice(json!({"content": r#"{"type":"answer","text":"Half"#}), None);
    for (last, word) in [
        (Some(choice(json!({}), Some("length"))), "too long"),
        (Some(choice(json!({}), Some("content_filter"))), "refused"),
        (
            Some(choice(json!({"refusal": "no"}), Some("stop"))),
            "refused",
        ),
        (None, "before its answer was complete"),
    ] {
        let events: Vec<Value> = std::iter::once(part()).chain(last).collect();
        let (base, _) = server(stream(&events));
        let (reply, _) = turn(&base, false, &[], &[], &|| false);
        let Err(Failure::Failed(_, message)) = reply else {
            panic!("{word}");
        };
        assert!(message.contains(word), "{message}");
    }

    let (base, _) = server(stream(&[part()]));
    let shown = RefCell::new(Vec::new());
    let admit = |_: &Map<String, Value>| true;
    let emit = |preview: Preview<'_>| shown.borrow_mut().push(matches!(preview, Preview::Reset));
    let live = Live {
        admit: &admit,
        emit: &emit,
    };
    let config = Config {
        provider: Provider::OpenAiCompatible,
        base_url: base,
        model: "m".into(),
        command: None,
        via_orca: false,
    };
    let messages = [Message::new(Role::Person, "question")];
    let asked = Ask {
        messages: &messages,
        steps: &[],
        tools: &[],
    };
    assert!(ask(&config, None, &asked, Some(&live), &|| false).is_err());
    assert_eq!(shown.into_inner(), [false, true]);
}

#[test]
fn stopping_ends_a_stalled_request_and_nothing_arrives_after() {
    let part = choice(json!({"content": r#"{"type":"answer","text":"Half"#}), None);
    for sent in [
        None,
        Some("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n".to_owned()),
        Some(format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: {part}\n\ndata: {{\"cho"
        )),
    ] {
        let waiting = Arc::new(AtomicBool::new(false));
        let (closed, was_closed) = mpsc::channel();
        let there = Arc::clone(&waiting);
        let (base, _) = server(move |stream| {
            if let Some(sent) = sent {
                stream.write_all(sent.as_bytes()).unwrap();
            }
            std::thread::sleep(Duration::from_millis(200));
            there.store(true, Ordering::Relaxed);
            // ends when the other side closes the connection
            let _ = closed.send(stream.read(&mut [0; 1]).map_or(true, |read| read == 0));
        });
        let start = Instant::now();
        let (reply, shown) = turn(&base, false, &[], &[], &|| waiting.load(Ordering::Relaxed));
        assert!(matches!(reply, Err(Failure::Cancelled)));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(shown.concat() == "Half" || shown.is_empty(), "{shown:?}");
        assert!(was_closed.recv_timeout(Duration::from_secs(5)).unwrap());
    }
}

#[test]
fn tokens_are_counted_only_as_the_provider_reports_them() {
    let usage = json!({"prompt_tokens": 11, "completion_tokens": 7});
    let stop = || choice(json!({"content": "ok"}), Some("stop"));
    let claude_start = json!({"type": "message_start",
        "message": {"usage": {"input_tokens": 20, "output_tokens": 1}}});
    let claude_end = json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"},
        "usage": {"output_tokens": 5}});
    let done = json!({"type": "message_stop"});
    for (claude, events, counted) in [
        (
            false,
            vec![stop(), json!({"choices": [], "usage": usage})],
            Some("<11:7>"),
        ),
        (false, vec![stop()], None),
        (
            true,
            vec![claude_start, claude_end.clone(), done.clone()],
            Some("<20:5>"),
        ),
        // the input count is missing, so there is nothing to give
        (true, vec![claude_end, done], None),
    ] {
        let (base, _) = server(stream(&events));
        let (reply, shown) = turn(&base, claude, &[], &[], &|| false);
        assert!(reply.is_ok());
        assert_eq!(shown, counted.into_iter().collect::<Vec<_>>(), "{events:?}");
    }

    for (claude, body) in [
        (
            false,
            json!({"choices": [{"message": {"content": "ok"}}], "usage": usage}),
        ),
        (
            true,
            json!({"content": [], "stop_reason": "end_turn",
            "usage": {"input_tokens": 11, "output_tokens": 7}}),
        ),
    ] {
        let (base, _) = server(whole(200, &body));
        let (_, shown) = turn(&base, claude, &[], &[], &|| false);
        assert_eq!(shown, ["<11:7>"]);
    }
}

#[test]
fn a_question_never_carries_the_providers_own_words() {
    let secret = json!({"error": {"type": "x", "message": "PRIVATE words"}});
    for (base, _asked) in [
        server(whole(500, &secret)),
        server(whole(429, &secret)),
        server(stream(std::slice::from_ref(&secret))),
    ] {
        let (reply, shown) = turn(&base, false, &[], &[], &|| false);
        let Err(Failure::Failed(_, message)) = reply else {
            panic!("answered");
        };
        assert!(
            !message.contains("PRIVATE") && shown.is_empty(),
            "{message}"
        );
    }
}

#[test]
fn a_reply_that_stalls_past_its_limit_is_an_error() {
    let (release, held) = mpsc::channel::<()>();
    let (base, _) = server(move |stream| {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhalf")
            .unwrap();
        let _ = held.recv();
    });
    let server = Server::new(&base, None).ok().unwrap();
    let limit = Duration::from_millis(300);
    let body = Some("{}".to_owned());
    let reply = server.call("/x", body, limit, &|| false, &mut |_| Ok(()));
    let Err(Failure::Failed(State::Unreachable, message)) = reply else {
        panic!("answered");
    };
    assert!(message.contains("too long"), "{message}");
    drop(release);
}

#[test]
fn local_tool_support_comes_from_the_selected_model_not_the_address() {
    for (advertised, expected) in [
        (json!(["completion"]), false),
        (json!(["completion", "tools"]), true),
    ] {
        let (base, asked) = server(whole(200, &json!({"capabilities":advertised})));
        let local = Server::new(base.trim_end_matches("/v1"), None)
            .ok()
            .unwrap();
        assert_eq!(local.model_tools("example", &|| false).ok(), Some(expected));
        assert_eq!(asked.recv().unwrap(), json!({"model":"example"}));
    }
}

#[test]
fn local_window_is_the_running_models_allocation_not_another_checkpoint() {
    let (base, _) = server(whole(
        200,
        &json!({"models":[
            {"name":"another","context_length":128_000},{"model":"selected","context_length":3072}
        ]}),
    ));
    let local = Server::new(base.trim_end_matches("/v1"), None)
        .ok()
        .unwrap();
    assert_eq!(local.running_window("selected", &|| false).ok(), Some(3072));
}

#[test]
fn only_known_providers_get_native_calls() {
    let config = |base_url: &str, model: &str| Config {
        provider: Provider::OpenAiCompatible,
        base_url: base_url.into(),
        model: model.into(),
        command: None,
        via_orca: false,
    };
    assert!(native(&config(
        "https://api.anthropic.com/v1",
        "claude-sonnet-4-5"
    )));
    assert!(native(&config("https://api.openai.com/v1", "gpt-5-mini")));
    for (base, model) in [
        ("https://api.openai.com/v1", "gpt-4o-audio-preview"),
        ("https://api.openai.com.example.com/v1", "gpt-5"),
        ("http://localhost:11434/v1", "gpt-4"),
        ("https://openrouter.ai/api/v1", "claude-sonnet-4-5"),
    ] {
        assert!(!native(&config(base, model)), "{base} {model}");
    }
}
