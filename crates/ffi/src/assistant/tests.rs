//! The assistant against a stand-in model server on this computer.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use basa_vault::session::OpenOptions;
use serde_json::{Value, json};

use super::*;

mod access;
mod connected;
mod echo;
mod recovery;
mod retrieve;
mod short_window;
mod stop;

const NOTE: &str = "---\nid: \"note\"\n---\nfirst\n\nmiddle\n\nlast\n";

fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, Arc<VaultHandle>) {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let file = root.path().join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let handle = VaultHandle::open_with(
        root.path().join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.path().join("state")),
        },
    )
    .unwrap();
    (root, handle)
}

/// The body of the request on `stream`.
fn received(stream: &TcpStream) -> Value {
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
    serde_json::from_slice(&body).unwrap()
}

fn local(listener: &TcpListener) -> FfiAssistantConfig {
    FfiAssistantConfig {
        provider: FfiAssistantProvider::OpenAiCompatible,
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        model: "m".into(),
        command: None,
        via_orca: false,
    }
}

/// A server that gives `answers` in turn, calling `before` ahead of each. Returns its config and what it was asked.
fn model(
    answers: Vec<Value>,
    before: impl Fn(usize) + Send + 'static,
) -> (FfiAssistantConfig, Arc<Mutex<Vec<Value>>>) {
    let messages = answers
        .into_iter()
        .map(|answer| {
            let content = match answer {
                Value::String(raw) => raw,
                other => other.to_string(),
            };
            json!({"content": content})
        })
        .collect();
    server(messages, before)
}

/// As `model`, with each reply's whole message.
fn server(
    messages: Vec<Value>,
    before: impl Fn(usize) + Send + 'static,
) -> (FfiAssistantConfig, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = local(&listener);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    std::thread::spawn(move || {
        for (index, message) in messages.into_iter().enumerate() {
            let (mut stream, _) = listener.accept().unwrap();
            let body = received(&stream);
            seen.lock().unwrap().push(body);
            before(index);
            let reply = json!({"choices": [{"message": message}]}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (config, asked)
}

fn request(prompt: &str) -> FfiAssistantRequest {
    FfiAssistantRequest {
        request_id: "r".into(),
        conversation_id: "conversation".into(),
        reply_to: None,
        use_earlier: false,
        account_generation: 0,
        page_authored: false,
        scope: FfiAssistantScope::Workspace,
        events: vec![],
        local_date: "2026-01-02".into(),
        prompt: prompt.into(),
        page_id: Some("note".into()),
        added_page_ids: Vec::new(),
        selection: None,
        allow_edits: true,
        propose_only: false,
        excluded_fact_ids: Vec::new(),
        draft_generation: None,
        page_only: false,
    }
}

/// Script a batch without relying on the order of JSON object keys.
fn read_calls<const N: usize>(calls: [(&str, Value); N]) -> Value {
    let calls: Vec<_> = calls.into_iter().enumerate().map(|(index, (tool, arguments))| {
        json!({"id":format!("call-{index}"),"tool":tool,"arguments":arguments})
    }).collect();
    json!({"type":"read","calls":calls})
}

fn found(page: &str, text: &str) -> Value {
    json!({"type":"answer","kind":"found","items":[{"page":page}],"text":text})
}

#[test]
fn a_text_goes_alone_and_only_to_the_model_that_is_stored() {
    let (_root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, asked) = model(vec![json!({"summary": []})], |_| {});
    let write = |stop: bool| {
        handle.assistant_write(config.clone(), None, "w", "Rules.", "Words.", &|| stop)
    };

    // Nothing is stored, then another model is.
    assert!(matches!(write(false), Err(FfiAssistantError::Cancelled)));
    let other = FfiAssistantConfig {
        model: "other".into(),
        ..config.clone()
    };
    handle.assistant_set_config(Some(other)).unwrap();
    assert!(matches!(write(false), Err(FfiAssistantError::Cancelled)));
    handle.assistant_set_config(Some(config.clone())).unwrap();
    assert!(asked.lock().unwrap().is_empty());

    assert_eq!(write(false).unwrap(), r#"{"summary":[]}"#);
    assert_eq!(
        asked.lock().unwrap()[0]["messages"],
        json!([
            {"role": "system", "content": "Rules."},
            {"role": "user", "content": "Words."},
        ])
    );
    assert!(handle.assistant_edits(None).unwrap().is_empty());
}

#[test]
fn choosing_another_model_ends_a_text_that_is_being_written() {
    let (_root, handle) = vault(&[("Note.md", NOTE)]);
    let changed = Arc::clone(&handle);
    let (config, _) = model(vec![json!({"summary": []})], move |_| {
        changed.assistant_set_config(None).unwrap();
    });
    handle.assistant_set_config(Some(config.clone())).unwrap();
    let answer = handle.assistant_write(config, None, "w", "Rules.", "Words.", &|| false);
    assert!(matches!(answer, Err(FfiAssistantError::Cancelled)));
}

fn reword() -> Value {
    json!({"type":"propose","actions":[
        {"kind":"edit","page_id":"note","find":"first","replace":"FIRST","why":"louder"}]})
}

#[test]
fn immediate_text_merges_but_creation_requires_review_and_does_not_file_the_chat() {
    let (root, handle) = vault(&[
        ("Note.md", NOTE),
        ("Diet.md", "---\nid: \"diet\"\n---\nketo rules\n"),
    ]);
    let file = root.path().join("vault/Note.md");
    let typed = file.clone();
    let (config, asked) = model(
        vec![
            json!({"type":"read","calls":[
                {"id":"1","tool":"find_passages","arguments":{"query":"keto"}},
                {"id":"2","tool":"read_page","arguments":{"page":"Diet"}}]}),
            json!({"type":"propose","actions":[
                {"kind":"edit","page_id":"note","find":"first","replace":"FIRST"},
                {"kind":"create","title":"Keto","under":"Topics","text":"Keto is a diet."}]}),
        ],
        move |index| {
            if index == 1 {
                fs::write(&typed, NOTE.replace("last", "last, typed")).unwrap();
            }
        },
    );
    let reply = handle
        .assistant_ask(
            config,
            request("Change first to FIRST and create Keto from Diet"),
            None,
        )
        .unwrap();

    assert_eq!(reply.outcome, FfiAssistantOutcome::Partial);
    assert_eq!(reply.notices, Vec::<String>::new());
    let read: Vec<&str> = reply
        .pages_read
        .iter()
        .map(|page| page.id.as_str())
        .collect();
    assert_eq!(read, ["note", "diet"]);
    let asked = asked.lock().unwrap();
    let last = |index: usize| {
        let messages = asked[index]["messages"].as_array().unwrap();
        messages.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(last(1).contains("keto rules"));

    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("FIRST") && text.contains("last, typed"),
        "{text}"
    );
    let create = reply.edits.iter().find(|edit| edit.creates_page).unwrap();
    assert_eq!(create.state, FfiAssistantEditState::Proposed);
    assert_eq!(create.destination.as_deref(), Some("Topics"));
    assert!(!create.side_effects.is_empty());
    assert!(!root.path().join("vault/Topics.md").exists());
    handle.assistant_accept(create.id.clone()).unwrap();
    let topic = fs::read_to_string(root.path().join("vault/Topics/Keto.md")).unwrap();
    assert!(topic.contains("Keto is a diet."));
    assert!(!root.path().join("vault/Sources.md").exists());
    // every write shows in the Inbox under the assistant's own name
    assert!(
        handle
            .agent_changes(0)
            .unwrap()
            .iter()
            .all(|change| change.writer == "basa-agent")
    );

    let edit = reply.edits.iter().find(|edit| !edit.creates_page).unwrap();
    assert_eq!(edit.state, FfiAssistantEditState::Applied);
    let undone = handle.assistant_undo(edit.id.clone()).unwrap();
    assert_eq!(undone.state, FfiAssistantEditState::Undone);
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("first\n") && text.contains("last, typed"),
        "{text}"
    );
}

#[test]
fn a_bad_edit_cannot_trigger_an_automatic_partial_write_or_a_second_attempt() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, asked) = model(
        vec![json!({"type":"propose","actions":[
        {"kind":"edit","page_id":"note","find":"first","replace":"FIRST"},
        {"kind":"edit","page_id":"note","find":"not there","replace":"SECOND"}]})],
        |_| {},
    );
    let reply = handle
        .assistant_ask(config, request("Change two lines"), None)
        .unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(!reply.notices.is_empty());
    assert!(
        reply
            .edits
            .iter()
            .all(|edit| edit.state == FfiAssistantEditState::Proposed)
    );
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
        NOTE
    );
}

fn snapshot() -> FfiAssistantEvent {
    FfiAssistantEvent {
        title: "Private appointment".into(),
        start: "2026-01-05T09:30".into(),
        end: "2026-01-05T10:30".into(),
        calendar: "Local".into(),
    }
}

#[test]
fn provided_limits_all_lookups_and_answers_only_discards_writes() {
    let (root, handle) = vault(&[
        ("Note.md", NOTE),
        (
            "Board.md",
            "---\nid: db\nkind: database\ndatabase: {properties: [], views: []}\n---\n",
        ),
        (
            "Board/Secret.md",
            "---\nid: private\nRegion: HiddenField\n---\n- [ ] HiddenTask\nconfidential content\n",
        ),
    ]);
    let (config, asked) = model(
        vec![
            json!({"type":"read","calls":[
                {"id":"1","tool":"find_passages","arguments":{"query":"confidential"}},
                {"id":"2","tool":"find_passages","arguments":{"query":"middle"}},
                {"id":"3","tool":"read_page","arguments":{"page":"private"}},
                {"id":"4","tool":"read_page","arguments":{"page":"Note"}},
                {"id":"5","tool":"list_tasks","arguments":{}},
                {"id":"6","tool":"page_properties","arguments":{"page":"private"}},
                {"id":"7","tool":"query_rows","arguments":{"database":"db","query":"x"}},
                {"id":"8","tool":"calendar_events","arguments":{}}]}),
            json!({"type":"propose","actions":[{"kind":"append","page_id":"note","text":"bad"},
                {"kind":"calendar_draft","title":"Bad","start":"2026-02-02","end":"2026-02-03"}]}),
            json!({"type":"answer","kind":"found","items":[{"page":"note"}],"text":"Middle."}),
        ],
        |_| {},
    );
    let mut q = request("Find middle");
    q.scope = FfiAssistantScope::Provided;
    // Opening a database does not connect its rows. The separate Note is connected.
    q.page_id = Some("db".into());
    q.added_page_ids.push("note".into());
    q.events.push(snapshot());
    q.allow_edits = false;
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(reply.edits.is_empty() && reply.calendar_drafts.is_empty());
    assert!(handle.assistant_edits(None).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
        NOTE
    );
    let sent = asked.lock().unwrap();
    let results = sent[1]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(results.contains("middle"));
    for secret in [
        "confidential content",
        "HiddenTask",
        "HiddenField",
        "Private appointment",
        "private",
        "Secret",
    ] {
        assert!(!results.contains(secret), "{results}");
    }
}

#[test]
fn structured_read_and_review_have_independent_outcomes() {
    let (root, handle) = vault(&[
        ("Note.md", NOTE),
        (
            "Board.md",
            "---\nid: db\nkind: database\ndatabase:\n  properties:\n    - {id: points, name: Points, type: number}\n  views: []\n---\n",
        ),
        (
            "Board/Row.md",
            "---\nid: row\nPoints: 3\n---\n- [ ] Read this\n",
        ),
    ]);
    let (config, asked) = model(
        vec![
            json!({"type":"read","calls":[
                {"id":"1","tool":"read_page","arguments":{"page":"row"}},
                {"id":"2","tool":"page_properties","arguments":{"page":"row"}},
                {"id":"3","tool":"query_rows","arguments":{"database":"db","query":"Row"}},
                {"id":"4","tool":"list_tasks","arguments":{}},
                {"id":"5","tool":"calendar_events","arguments":{}}]}),
            json!({"type":"propose","actions":[
                {"kind":"properties","page_id":"row","values":{"property:points":5}},
                {"kind":"properties","page_id":"row","values":{"property:unknown":42}},
                {"kind":"rename","page_id":"note","title":"Report"},
                {"kind":"task","task":{"title":"Review report","due":"2026-01-04"}},
                {"kind":"calendar_draft","title":"Review","start":"2026-01-04","end":"2026-01-05"}]}),
        ],
        |_| {},
    );
    let mut q = request("Prepare changes");
    q.events.push(snapshot());
    let reply = handle.assistant_ask(config, q, None).unwrap();
    let sent = asked.lock().unwrap();
    let results = sent[1]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    for expected in [
        "property:points",
        "Private appointment",
        "Read this",
        "rows",
    ] {
        assert!(results.contains(expected), "{results}");
    }
    assert_eq!(reply.notices.len(), 1, "{:?}", reply.notices);
    assert_eq!(reply.calendar_drafts[0].title, "Review");
    assert_eq!(reply.edits.len(), 3);
    assert!(
        reply
            .edits
            .iter()
            .all(|e| e.state == FfiAssistantEditState::Proposed)
    );
    assert!(handle.personal_tasks().unwrap().tasks.is_empty());
    let row = root.path().join("vault/Board/Row.md");
    let before = fs::read_to_string(&row).unwrap();
    for edit in &reply.edits {
        let applied = handle.assistant_accept(edit.id.clone()).unwrap();
        match edit.operation {
            FfiAssistantOperation::Properties => {
                assert!(fs::read_to_string(&row).unwrap().contains("Points: 5"));
            }
            FfiAssistantOperation::PersonalTask => {
                assert!(applied.page_id.is_none());
                assert_eq!(
                    handle.personal_tasks().unwrap().tasks[0].title,
                    "Review report"
                );
            }
            FfiAssistantOperation::Rename => assert!(root.path().join("vault/Report.md").exists()),
            _ => panic!("unexpected operation"),
        }
        assert_eq!(
            handle.assistant_undo(edit.id.clone()).unwrap().state,
            FfiAssistantEditState::Undone
        );
    }
    assert_eq!(fs::read_to_string(&row).unwrap(), before);
    assert!(root.path().join("vault/Note.md").exists());
    assert!(handle.personal_tasks().unwrap().tasks.is_empty());
}

#[test]
fn an_informational_answer_is_not_a_failed_write_and_invalid_drafts_are_reported() {
    let (_root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, _) = model(
        vec![json!({"type":"answer","kind":"general","text":"I can help with your notes."})],
        |_| {},
    );
    let reply = handle
        .assistant_ask(config, request("What can you do?"), None)
        .unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Answered);
    assert!(reply.edits.is_empty() && reply.notices.is_empty());
    let invalid = json!({"type":"propose","actions":[
        {"kind":"calendar_draft","title":"Bad date","start":"2026-02-29","end":"2026-03-01"},
        {"kind":"calendar_draft","title":"Bad time","start":"2026-03-02T23:60","end":"2026-03-03T12:00"},
        {"kind":"calendar_draft","title":"Backwards","start":"2026-03-02","end":"2026-03-01"},
        {"kind":"calendar_draft","title":"External","start":"2026-03-01","end":"2026-03-02","send":true}
    ]});
    let (config, _) = model(vec![invalid], |_| {});
    let mut q = request("Prepare drafts");
    q.request_id = "drafts".into();
    q.conversation_id = "calendar".into();
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(reply.calendar_drafts.is_empty());
    assert_eq!(reply.notices.len(), 4);
}

#[test]
fn pages_attached_by_hand_are_given_once_and_a_missing_one_is_said() {
    let (_root, handle) = vault(&[
        ("Note.md", NOTE),
        ("Other.md", "---\nid: \"other\"\n---\nbeside the note\n"),
    ]);
    let (config, asked) = model(
        vec![
            json!({"type":"answer","kind":"found","items":[{"page":"note"},{"page":"other"}],"text":"Two different notes."}),
        ],
        |_| {},
    );
    let mut question = request("Compare them");
    question.added_page_ids = ["other", "note", "other", "gone"].map(String::from).into();
    let reply = handle.assistant_ask(config, question, None).unwrap();

    assert_eq!(reply.pages_read.len(), 2);
    assert_eq!(reply.notices.len(), 1, "{:?}", reply.notices);
    let asked = asked.lock().unwrap();
    let said: Value = serde_json::from_str(
        asked[0]["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(said["added_pages"].as_array().unwrap().len(), 1, "{said}");
    assert_eq!(said["added_pages"][0]["text"], "beside the note\n");
}

#[cfg(unix)]
#[test]
fn an_applied_edit_that_cannot_be_read_back_is_said_and_does_not_fail_the_reply() {
    use std::os::unix::fs::PermissionsExt;

    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let file = root.path().join("vault/Note.md");
    let (config, _) = model(vec![reword()], |_| {});
    let reply = handle
        .assistant_ask(config, request("Change first to FIRST"), None)
        .unwrap();
    assert_eq!(reply.edits[0].state, FfiAssistantEditState::Applied);

    let vault = lock(&handle.shared.vault);
    let edit = vault.assistant_edit(&reply.edits[0].id).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    let mut notices = Vec::new();
    let shown = edits_out(&vault, vec![edit], &mut notices);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

    assert!(shown.is_empty());
    assert!(notices[0].contains("was changed"), "{notices:?}");
}

#[test]
fn a_prompt_from_a_page_and_a_cancelled_question_write_nothing() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let file = root.path().join("vault/Note.md");
    let (config, _) = model(vec![reword()], |_| {});
    let mut from_page = request("Change first to FIRST");
    from_page.request_id = "embedded".into();
    from_page.conversation_id = "page-initiated".into();
    from_page.page_authored = true;
    let reply = handle.assistant_ask(config, from_page, None).unwrap();
    assert_eq!(reply.edits[0].state, FfiAssistantEditState::Proposed);
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE);
    let accepted = handle.assistant_accept(reply.edits[0].id.clone()).unwrap();
    assert_eq!(accepted.state, FfiAssistantEditState::Applied);
    assert!(fs::read_to_string(&file).unwrap().contains("FIRST"));

    let before = fs::read_to_string(&file).unwrap();
    let other = Arc::clone(&handle);
    let (config, _) = model(vec![reword()], move |_| {
        assert!(other.assistant_cancel("r".into()));
        std::thread::sleep(std::time::Duration::from_millis(300));
    });
    assert!(matches!(
        handle.assistant_ask(config, request("Shout"), None),
        Err(FfiAssistantError::Cancelled)
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    assert!(handle.assistant_events("r".into(), 0).is_empty());
}

#[test]
fn a_follow_up_does_not_repeat_an_immediate_append() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let append =
        json!({"type":"propose","actions":[{"kind":"append","page_id":"note","text":"One line."}]});
    let (config, _) = model(vec![append.clone(), append], |_| {});
    let first = handle
        .assistant_ask(config.clone(), request("Append one line."), None)
        .unwrap();
    assert_eq!(first.outcome, FfiAssistantOutcome::Applied);
    let mut follow = request("Try again?");
    follow.request_id = "follow".into();
    follow.reply_to = Some("r".into());
    let second = handle.assistant_ask(config, follow, None).unwrap();
    assert_ne!(second.outcome, FfiAssistantOutcome::Applied);
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md"))
            .unwrap()
            .matches("One line.")
            .count(),
        1
    );
}

#[test]
fn upkeep_cannot_edit_beyond_its_excerpt() {
    let long = format!(
        "{NOTE}{}\nend of document",
        "word ".repeat(PAGE_LIMIT / 5 + 1)
    );
    let (root, handle) = vault(&[("Note.md", &long)]);
    handle
        .assistant_set_upkeep(FfiUpkeepScope::Vault, Some(true))
        .unwrap();
    let (config, sent) = model(
        vec![json!({"type":"propose","actions":[
        {"kind":"append","page_id":"note","text":"unseen append"}]})],
        |_| {},
    );
    let report = handle
        .assistant_upkeep_run(config, "upkeep".into(), None)
        .unwrap();
    assert!(report.proposed.is_empty());
    assert!(
        report
            .notices
            .iter()
            .any(|notice| notice.contains("excerpt"))
    );
    assert!(
        !sent.lock().unwrap()[0]
            .to_string()
            .contains("end of document")
    );
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
        long
    );
}

#[test]
fn upkeep_asks_only_about_pages_that_are_on_and_only_proposes() {
    let (root, handle) = vault(&[
        ("Note.md", NOTE),
        (
            "Private.md",
            "---\nid: \"private\"\n---\nabout [[Note]], secret\n",
        ),
    ]);
    let run = |config: &FfiAssistantConfig| {
        handle
            .assistant_upkeep_run(config.clone(), "u".into(), None)
            .unwrap()
    };
    let mut answer = reword();
    answer["actions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"create","title":"Extra","text":"not asked for"}));
    let (config, asked) = model(vec![answer], |_| {});
    assert_eq!(run(&config).checked, 0);
    assert!(asked.lock().unwrap().is_empty());

    let scope = FfiUpkeepScope::Page {
        page_id: "note".into(),
    };
    assert_eq!(handle.assistant_upkeep_due().unwrap(), 0);
    handle.assistant_set_upkeep(scope, Some(true)).unwrap();
    assert_eq!(handle.assistant_upkeep_due().unwrap(), 1);
    let report = run(&config);
    assert_eq!((report.checked, report.waiting), (1, 0));
    assert_eq!(handle.assistant_upkeep_due().unwrap(), 0);
    assert_eq!(report.proposed.len(), 1);
    assert_eq!(report.proposed[0].state, FfiAssistantEditState::Proposed);
    assert!(!asked.lock().unwrap()[0].to_string().contains("secret"));
    let file = root.path().join("vault/Note.md");
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE);

    // accepted, and not a reason to ask about the page again
    handle
        .assistant_accept(report.proposed[0].id.clone())
        .unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains("FIRST"));
    assert_eq!(run(&config).checked, 0);
}

/// Three pages with upkeep on, and what the server is asked about each: nothing to suggest but on `a`.
fn upkeep_vault() -> (tempfile::TempDir, Arc<VaultHandle>) {
    let page = |id: &str| format!("---\nid: \"{id}\"\n---\nfirst {id}\n");
    let (root, handle) = vault(&[
        ("A.md", &page("a")),
        ("B.md", &page("b")),
        ("C.md", &page("c")),
    ]);
    handle
        .assistant_set_upkeep(FfiUpkeepScope::Vault, Some(true))
        .unwrap();
    (root, handle)
}

fn suggest(page: &str) -> Value {
    json!({"type":"propose","actions":[{"kind":"edit","page_id":page,"find":"first","replace":"FIRST"}]})
}

#[test]
fn a_page_switched_off_during_a_run_is_not_sent() {
    let (_root, handle) = upkeep_vault();
    let other = Arc::clone(&handle);
    // The second page is switched off while the provider is composing its suggestion.
    let (config, asked) = model(
        vec![
            suggest("a"),
            json!({"type":"propose","actions":[{"kind":"edit","page_id":"c","find":"no","replace":"x"}]}),
            suggest("c"),
        ],
        move |index| {
            let page_id = if index == 0 { "b" } else { "c" }.to_owned();
            other
                .assistant_set_upkeep(FfiUpkeepScope::Page { page_id }, Some(false))
                .unwrap();
        },
    );
    let report = handle
        .assistant_upkeep_run(config, "u".into(), None)
        .unwrap();
    assert_eq!(
        (report.checked, report.proposed.len(), report.waiting),
        (1, 1, 0)
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(
        !asked
            .iter()
            .any(|body| body.to_string().contains("first b"))
    );
}

#[test]
fn a_stopped_upkeep_run_keeps_and_shows_what_it_has() {
    let (_root, handle) = upkeep_vault();
    let other = Arc::clone(&handle);
    let (config, asked) = model(
        vec![suggest("a"), suggest("b"), suggest("c")],
        move |index| {
            if index == 1 {
                // any change of the model stops what runs with the old one
                other.assistant_set_config(None).unwrap();
                let config = FfiAssistantConfig {
                    provider: FfiAssistantProvider::Codex,
                    base_url: String::new(),
                    model: String::new(),
                    command: None,
                    via_orca: false,
                };
                other.assistant_set_config(Some(config)).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        },
    );
    let report = handle
        .assistant_upkeep_run(config, "u".into(), None)
        .unwrap();
    assert_eq!((report.checked, report.waiting), (1, 2));
    assert_eq!(report.proposed.len(), 1);
    assert_eq!(report.notices, ["Stopped."]);
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn a_reviewed_trash_survives_restart_and_can_be_undone_only_once_from_inbox() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let dir = root.path().join("vault");
    let file = dir.join("Note.md");
    let (config, asked) = model(
        vec![json!({
            "type":"propose","actions":[{"kind":"trash","page_id":"note"}]
        })],
        |_| {},
    );
    let question = request("Delete this page.");
    let reply = handle
        .assistant_ask(config.clone(), question.clone(), None)
        .unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Review);
    assert_eq!(reply.pages_read[0].title, "Note");
    assert_eq!(reply.edits[0].operation, FfiAssistantOperation::Trash);
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE);
    let id = reply.edits[0].id.clone();
    let duplicate = handle
        .assistant_ask(config.clone(), question, None)
        .unwrap();
    assert_eq!(duplicate.edits[0].id, id);
    assert!(
        asked.lock().unwrap().is_empty(),
        "an explicit local action sends no page to a provider"
    );
    handle.assistant_accept(id.clone()).unwrap();
    assert!(!file.exists());
    assert!(handle.assistant_page_ref("note".into()).is_none());
    let mut undo = request("Undo that");
    undo.request_id = "undo".into();
    undo.page_id = None;
    let receipt = handle.assistant_ask(config, undo, None).unwrap();
    assert_eq!(receipt.edits[0].id, id);
    assert_eq!(receipt.outcome, FfiAssistantOutcome::Review);
    assert!(
        !file.exists(),
        "restoration still needs a human confirmation"
    );
    assert!(asked.lock().unwrap().is_empty());
    drop(handle);
    let reopened = VaultHandle::open_in(
        dir.to_string_lossy().into_owned(),
        root.path().join("state").to_string_lossy().into_owned(),
    )
    .unwrap();
    let feed = reopened.review_feed(0).unwrap();
    let entry = feed
        .iter()
        .find(|row| row.action.as_ref().is_some_and(|a| a.edit_id == id))
        .unwrap();
    let crate::FfiReviewId::AssistantAction { id } = &entry.id else {
        panic!("not an action")
    };
    assert_eq!(
        reopened.assistant_undo(id.clone()).unwrap().state,
        FfiAssistantEditState::Undone
    );
    assert_eq!(
        reopened.assistant_page_ref("note".into()).unwrap().title,
        "Note"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE);
    // A stale click may return the same receipt, never an extra restored copy.
    let _ = reopened.assistant_undo(id.clone());
    assert_eq!(
        reopened
            .page_tree()
            .iter()
            .filter(|p| p.title == "Note")
            .count(),
        1
    );
    assert_eq!(fs::read_to_string(file).unwrap(), NOTE);
}

#[test]
fn a_cancel_is_never_lost() {
    let runs = Runs::default();
    // before the request starts
    assert!(!runs.cancel("early"));
    assert!(matches!(
        runs.start("early", false),
        Err(FfiAssistantError::Cancelled)
    ));
    // while an upkeep run saves one page: true, and it stops before the next
    let upkeep = runs.start("u", true).ok().flatten().unwrap();
    upkeep.save().unwrap();
    assert!(runs.cancel("u") && upkeep.cancelled());
    // while a question saves its answer: too late, and it says so
    let question = runs.start("q", false).ok().flatten().unwrap();
    question.save().unwrap();
    runs.cancel_all();
    assert!(!runs.cancel("q") && !question.cancelled());
}

#[test]
fn saving_the_same_model_again_stops_nothing() {
    let (_root, handle) = vault(&[("Note.md", NOTE)]);
    let other = Arc::clone(&handle);
    let kept = Arc::new(Mutex::new(None::<FfiAssistantConfig>));
    let again = Arc::clone(&kept);
    let (config, _) = model(vec![reword()], move |_| {
        other
            .assistant_set_config(again.lock().unwrap().clone())
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
    });
    *kept.lock().unwrap() = Some(config.clone());
    handle.assistant_set_config(Some(config.clone())).unwrap();
    let reply = handle
        .assistant_ask(config, request("Change first to FIRST"), None)
        .unwrap();
    assert_eq!(reply.edits[0].state, FfiAssistantEditState::Applied);
}
