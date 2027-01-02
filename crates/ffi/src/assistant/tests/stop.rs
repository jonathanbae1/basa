//! Stop while a reply streams in.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

const LIMIT: Duration = Duration::from_secs(10);

/// A server that starts each reply in `parts` as an event stream and never ends it. Says when a part is sent, and
/// then whether Basa closed the connection.
fn stalling(parts: Vec<&str>) -> (FfiAssistantConfig, mpsc::Receiver<()>, mpsc::Receiver<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = local(&listener);
    let (sent, was_sent) = mpsc::channel();
    let (closed, was_closed) = mpsc::channel();
    let parts: Vec<String> = parts.into_iter().map(str::to_owned).collect();
    std::thread::spawn(move || {
        for part in parts {
            let (mut stream, _) = listener.accept().unwrap();
            received(&stream);
            let event = json!({"choices":[{"index":0,"delta":{"content":part}}]});
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: {event}\n\n"
            )
            .unwrap();
            sent.send(()).unwrap();
            let _ = closed.send(stream.read(&mut [0; 1]).map_or(true, |read| read == 0));
        }
    });
    (config, was_sent, was_closed)
}

#[test]
fn nothing_is_delivered_once_a_stop_is_taken() {
    let runs = Runs::default();
    let running = runs.start("r", false).unwrap().unwrap();
    running.emit(AssistantTurnEventKind::Delta, "before".into());
    assert!(runs.cancel("r"));
    running.emit(AssistantTurnEventKind::Delta, "after".into());
    let events = runs.all()["r"].events.after(0);
    let texts: Vec<&str> = events.iter().map(|event| event.text.as_str()).collect();
    assert_eq!(texts, ["before"]);
}

#[test]
fn a_stop_mid_stream_ends_the_turn_without_a_change_and_the_next_one_works() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, was_sent, was_closed) = stalling(vec![
        r#"{"type":"answer","kind":"general","items":[],"text":"Half an "#,
        // a whole change, in a reply that never ends
        r#"{"type":"propose","actions":[{"kind":"append","page_id":"note","text":"x"}]}"#,
    ]);
    for (id, prompt) in [("one", "What is soup?"), ("two", "Add x to this page")] {
        let mut question = request(prompt);
        question.request_id = id.into();
        let asking = {
            let handle = Arc::clone(&handle);
            let config = config.clone();
            std::thread::spawn(move || handle.assistant_ask(config, question, None))
        };
        was_sent.recv_timeout(LIMIT).unwrap();
        if id == "one" {
            let start = Instant::now();
            while !handle
                .assistant_events(id.into(), 0)
                .iter()
                .any(|event| event.kind == AssistantTurnEventKind::Delta)
            {
                assert!(start.elapsed() < LIMIT, "nothing was shown");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(handle.assistant_cancel(id.into()));

        let result = asking.join().unwrap();
        assert!(
            matches!(result, Err(FfiAssistantError::Cancelled)),
            "{result:?}"
        );
        assert!(was_closed.recv_timeout(LIMIT).unwrap());
    }
    assert!(handle.assistant_edits(None).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
        NOTE
    );

    let (config, _) = model(vec![reword()], |_| {});
    let mut next = request("Change first to FIRST");
    next.request_id = "three".into();
    let reply = handle.assistant_ask(config.clone(), next, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Applied);
    let conversation = handle
        .assistant_conversation("conversation".into(), Some(config), 0)
        .unwrap()
        .unwrap();
    let states: Vec<_> = conversation
        .exchanges
        .iter()
        .map(|exchange| (exchange.state, exchange.reply.is_some()))
        .collect();
    assert_eq!(
        states,
        [
            (FfiAssistantExchangeState::Failed, false),
            (FfiAssistantExchangeState::Failed, false),
            (FfiAssistantExchangeState::Answered, true),
        ]
    );
}
