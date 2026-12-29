//! What goes to a model again, checked through the messages a request would send.

use std::fs;
use std::sync::Arc;

use basa_vault::session::OpenOptions;

use super::*;
use crate::assistant::FfiAssistantProvider;

const HUB: &str = "---\nid: hub\n---\nHub index.\n";
const LEAF: &str = "---\nid: leaf\n---\nThe gate code is SENTINEL-77.\n";

fn open(root: &tempfile::TempDir) -> Arc<VaultHandle> {
    VaultHandle::open_with(
        root.path().join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.path().join("state")),
        },
    )
    .unwrap()
}

fn vault() -> (tempfile::TempDir, Arc<VaultHandle>) {
    let root = tempfile::tempdir().unwrap();
    for (path, text) in [("Hub.md", HUB), ("Hub/Leaf.md", LEAF)] {
        let file = root.path().join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let handle = open(&root);
    (root, handle)
}

fn config() -> FfiAssistantConfig {
    FfiAssistantConfig {
        provider: FfiAssistantProvider::OpenAiCompatible,
        base_url: "https://models.example.com/v1".into(),
        model: "gpt-5".into(),
        command: None,
        via_orca: false,
    }
}

fn request(id: &str, prompt: &str) -> FfiAssistantRequest {
    FfiAssistantRequest {
        request_id: id.into(),
        conversation_id: "c1".into(),
        reply_to: None,
        use_earlier: false,
        account_generation: 0,
        page_authored: false,
        scope: FfiAssistantScope::Provided,
        events: Vec::new(),
        local_date: "2026-01-05".into(),
        prompt: prompt.into(),
        page_id: None,
        added_page_ids: Vec::new(),
        selection: None,
        allow_edits: false,
        propose_only: false,
        excluded_fact_ids: Vec::new(),
        draft_generation: None,
        page_only: false,
    }
}

fn connected(id: &str, prompt: &str) -> FfiAssistantRequest {
    let mut request = request(id, prompt);
    request.added_page_ids.push("hub".into());
    request
}

fn reply(text: &str, outcome: FfiAssistantOutcome, read: &[&str]) -> FfiAssistantReply {
    FfiAssistantReply {
        text: text.into(),
        pages_read: read
            .iter()
            .map(|id| FfiPageRef {
                id: (*id).into(),
                title: (*id).into(),
                icon: None,
                path: Vec::new(),
                updated_at: 0.0,
            })
            .collect(),
        edits: Vec::new(),
        notices: Vec::new(),
        outcome,
        steps: Vec::new(),
        citations: Vec::new(),
        lookups: Vec::new(),
        calendar_drafts: Vec::new(),
    }
}

fn start(handle: &VaultHandle, request: &FfiAssistantRequest) -> Session {
    begin(&handle.shared, &config_in(config()), request).unwrap()
}

fn turn(handle: &VaultHandle, request: &FfiAssistantRequest, reply: &FfiAssistantReply) {
    start(handle, request)
        .finish(&handle.shared, request, reply)
        .unwrap();
}

fn sent(session: &Session) -> String {
    session
        .history
        .iter()
        .map(|message| message.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn what_was_built_under_a_removed_connection_never_goes_again_even_second_hand() {
    let (root, handle) = vault();
    turn(
        &handle,
        &connected("r1", "what is the gate code?"),
        &reply(
            "It is SENTINEL-77.",
            FfiAssistantOutcome::Answered,
            &["leaf"],
        ),
    );
    let followup = connected("r2", "say it once more please");
    let session = start(&handle, &followup);
    assert!(sent(&session).contains("SENTINEL-77"));
    session
        .finish(
            &handle.shared,
            &followup,
            &reply("Again: SENTINEL-77.", FfiAssistantOutcome::Answered, &[]),
        )
        .unwrap();

    // Nothing connected, and only the root page open: neither grants the page it was read from.
    assert!(!sent(&start(&handle, &request("r3", "repeat"))).contains("SENTINEL"));
    let mut open_root = request("r4", "repeat");
    open_root.page_id = Some("hub".into());
    assert!(!sent(&start(&handle, &open_root)).contains("SENTINEL"));

    let cfg = config_in(config());
    let other_model = Config {
        model: "gpt-4o".into(),
        ..cfg
    };
    let ask = connected("r5", "repeat");
    let session = begin(&handle.shared, &other_model, &ask).unwrap();
    assert!(!sent(&session).contains("SENTINEL"));
    let mut other_account = connected("r6", "repeat");
    other_account.account_generation = 1;
    assert!(!sent(&start(&handle, &other_account)).contains("SENTINEL"));

    drop(handle);
    let handle = open(&root);
    assert!(sent(&start(&handle, &connected("r7", "repeat"))).contains("SENTINEL-77"));
    fs::remove_file(root.path().join("vault/Hub/Leaf.md")).unwrap();
    lock(&handle.shared.vault).refresh(&[], &[]);
    assert!(!sent(&start(&handle, &connected("r8", "repeat"))).contains("SENTINEL"));
}

#[test]
fn an_unanswered_question_is_carried_on_and_an_answered_attempt_is_not_run_twice() {
    let (_root, handle) = vault();
    turn(
        &handle,
        &request("r1", "find the soup recipe"),
        &reply("I need access.", FfiAssistantOutcome::NeedsScope, &[]),
    );
    let mut retry = request("r2", "try again?");
    retry.scope = FfiAssistantScope::Workspace;
    let session = start(&handle, &retry);
    assert_eq!(session.goal.as_deref(), Some("find the soup recipe"));
    session.abort(&handle.shared, &retry).unwrap();

    let mut korean = request("r3", "다시 해줘");
    korean.scope = FfiAssistantScope::Workspace;
    let session = start(&handle, &korean);
    assert_eq!(session.goal.as_deref(), Some("find the soup recipe"));
    session
        .finish(
            &handle.shared,
            &korean,
            &reply("Found it.", FfiAssistantOutcome::Answered, &[]),
        )
        .unwrap();

    let again = start(&handle, &korean);
    assert_eq!(
        again.duplicate.map(|reply| reply.text).as_deref(),
        Some("Found it.")
    );
    assert_eq!(start(&handle, &request("r4", "so?")).goal, None);
    assert!(
        begin(
            &handle.shared,
            &config_in(config()),
            &request("r3", "another question")
        )
        .is_err()
    );
}

#[test]
fn an_interrupted_attempt_is_not_rerun_and_a_page_request_stays_review_only() {
    let (_root, handle) = vault();
    let mut authored = request("r1", "tidy this");
    authored.page_authored = true;
    // The app stops before anything is saved.
    drop(start(&handle, &authored));
    let again = start(&handle, &authored);
    assert_eq!(
        again.duplicate.map(|reply| reply.outcome),
        Some(FfiAssistantOutcome::Incomplete)
    );
    assert!(start(&handle, &request("r2", "and now change it")).propose_only);
    let history = handle.assistant_history(Some(config()), 0).unwrap();
    assert!(history.conversations[0].interrupted);
}

#[test]
fn this_page_omits_prior_answers_and_memory_even_in_the_same_chat() {
    let (_root, handle) = vault();
    let first = request("r1", "my old question");
    start(&handle, &first)
        .finish(
            &handle.shared,
            &first,
            &reply("Previous answer", FfiAssistantOutcome::Answered, &[]),
        )
        .unwrap();
    handle
        .assistant_remember(
            config(),
            0,
            "Private memory".into(),
            FfiAssistantFactSource::Typed,
        )
        .unwrap();
    let mut isolated = request("r2", "summarize");
    isolated.page_only = true;
    let context = sent(&start(&handle, &isolated));
    assert!(!context.contains("Previous answer") && !context.contains("Private memory"));
    isolated.added_page_ids.push("other".into());
    assert!(handle.assistant_context(config(), isolated).is_err());
    let restored = sent(&start(&handle, &request("r3", "resume")));
    assert!(restored.contains("Previous answer") && restored.contains("Private memory"));
}

#[test]
fn a_corrected_fact_takes_its_old_value_out_of_later_requests() {
    let (_root, handle) = vault();
    let fact = handle
        .assistant_remember(
            config(),
            0,
            "Lunch is at 12:00".into(),
            FfiAssistantFactSource::Typed,
        )
        .unwrap();
    let first = request("r1", "when do I eat?");
    let session = start(&handle, &first);
    assert!(sent(&session).contains("12:00"));
    session
        .finish(
            &handle.shared,
            &first,
            &reply("At 12:00.", FfiAssistantOutcome::Answered, &[]),
        )
        .unwrap();

    let fact = handle
        .assistant_correct_fact(fact.id, "Lunch is at 13:00".into(), 1)
        .unwrap();
    assert!(
        handle
            .assistant_correct_fact(fact.id.clone(), "Lunch is at 14:00".into(), 1)
            .is_err()
    );
    let later = sent(&start(&handle, &request("r2", "and tomorrow?")));
    assert!(
        later.contains("13:00") && !later.contains("12:00"),
        "{later}"
    );

    let mut skipped = request("r3", "without it");
    skipped.excluded_fact_ids.push(fact.id.clone());
    assert!(!sent(&start(&handle, &skipped)).contains("13:00"));
    handle.assistant_forget_fact(fact.id).unwrap();
    assert!(!sent(&start(&handle, &request("r4", "now?"))).contains("13:00"));
}

#[test]
fn a_fact_from_an_answer_keeps_needing_its_pages() {
    let (_root, handle) = vault();
    turn(
        &handle,
        &connected("r1", "what is the gate code?"),
        &reply("SENTINEL-77.", FfiAssistantOutcome::Answered, &["leaf"]),
    );
    let fact = handle
        .assistant_remember(
            config(),
            0,
            "Gate: SENTINEL-77".into(),
            FfiAssistantFactSource::Exchange {
                conversation_id: "c1".into(),
                request_id: "r1".into(),
            },
        )
        .unwrap();
    assert!(fact.page_ids.contains(&"leaf".to_owned()));
    let mut elsewhere = request("r2", "gate?");
    elsewhere.conversation_id = "c2".into();
    assert!(!sent(&start(&handle, &elsewhere)).contains("SENTINEL"));
    let mut granted = connected("r3", "gate?");
    granted.conversation_id = "c2".into();
    assert!(sent(&start(&handle, &granted)).contains("SENTINEL"));
}

#[test]
fn sending_takes_only_the_draft_generation_that_was_sent() {
    let (_root, handle) = vault();
    let draft = |generation| FfiAssistantDraftInput {
        conversation_id: "c1".into(),
        generation,
        text: "둘째 줄\nhello".into(),
        selection_start: 3,
        selection_end: 3,
        reply_to: None,
        open_page_id: Some("gone".into()),
        attached_page_ids: vec!["hub".into()],
        page_authored: false,
    };
    let save = |generation| {
        handle
            .assistant_save_draft(draft(generation), Some(config()), 0)
            .unwrap()
    };
    let kept = || {
        handle
            .assistant_draft("c1".into(), Some(config()), 1)
            .unwrap()
    };
    assert!(save(3));
    assert!(kept().is_some_and(|draft| draft.other_provider && draft.missing_page_ids == ["gone"]));
    // Typed ahead with the same words before the send arrived.
    assert!(save(4));
    let mut first = request("r1", "둘째 줄\nhello");
    first.draft_generation = Some(3);
    drop(start(&handle, &first));
    assert_eq!(kept().map(|draft| draft.generation), Some(4));
    let mut second = request("r2", "둘째 줄\nhello");
    second.draft_generation = Some(4);
    drop(start(&handle, &second));
    assert!(kept().is_none());
    assert!(!save(4));
    assert!(save(5));
}

#[test]
fn earlier_chats_are_recalled_only_when_asked_and_only_for_the_same_model() {
    let (_root, handle) = vault();
    turn(
        &handle,
        &request("r1", "김치찌개 레시피 어디 있어?"),
        &reply(
            "김치찌개 레시피는 부엌 노트에 있어요.",
            FfiAssistantOutcome::Answered,
            &[],
        ),
    );
    let ask = |id: &str, use_earlier| {
        let mut request = request(id, "김치찌개를 알려줘");
        request.conversation_id = "c2".into();
        request.use_earlier = use_earlier;
        request
    };
    assert!(!sent(&start(&handle, &ask("r2", false))).contains("부엌"));
    assert!(sent(&start(&handle, &ask("r3", true))).contains("부엌"));
    let mut other = ask("r4", true);
    other.account_generation = 7;
    assert!(!sent(&start(&handle, &other)).contains("부엌"));
    handle.assistant_delete_conversation("c1".into()).unwrap();
    assert!(!sent(&start(&handle, &ask("r5", true))).contains("부엌"));
}

#[test]
fn filing_writes_new_answers_once_and_leaves_out_answers_whose_page_is_gone() {
    let (root, handle) = vault();
    turn(
        &handle,
        &connected("r1", "what is the gate code?"),
        &reply(
            "It is SENTINEL-77.",
            FfiAssistantOutcome::Answered,
            &["leaf"],
        ),
    );
    let page = handle
        .assistant_save_conversation("c1".into(), "2026-01-05".into())
        .unwrap();
    let read = || lock(&handle.shared.vault).assistant_read(&page).unwrap().0;
    assert!(read().contains("SENTINEL-77"));
    assert!(
        handle
            .assistant_filing_preview("c1".into())
            .unwrap()
            .text
            .is_empty()
    );

    turn(
        &handle,
        &connected("r2", "and again?"),
        &reply(
            "Still SENTINEL-88.",
            FfiAssistantOutcome::Answered,
            &["leaf"],
        ),
    );
    fs::remove_file(root.path().join("vault/Hub/Leaf.md")).unwrap();
    lock(&handle.shared.vault).refresh(&[], &[]);
    handle
        .assistant_save_conversation("c1".into(), "2026-01-05".into())
        .unwrap();
    let text = read();
    assert!(
        !text.contains("SENTINEL-88") && text.contains(HIDDEN),
        "{text}"
    );
    assert_eq!(text.matches("and again?").count(), 1);
}

#[test]
fn a_question_is_carried_on_only_while_what_it_was_asked_under_is_still_granted() {
    let (_root, handle) = vault();
    let mut authored = connected("r1", "summarise the gate notes");
    authored.page_authored = true;
    start(&handle, &authored)
        .abort(&handle.shared, &authored)
        .unwrap();
    let replying = |mut request: FfiAssistantRequest, to: &str| {
        request.reply_to = Some(to.into());
        request
    };

    // The connection was removed: the words do not go again, implicitly or as a reply.
    assert_eq!(start(&handle, &request("r2", "try again?")).goal, None);
    let replied = replying(request("r3", "try again"), "r1");
    assert_eq!(start(&handle, &replied).goal, None);

    let kept = replying(connected("r4", "try again"), "r1");
    let session = start(&handle, &kept);
    assert_eq!(session.goal.as_deref(), Some("summarise the gate notes"));
    session.abort(&handle.shared, &kept).unwrap();
    // Further along the chain the first question still needs what it was asked under.
    assert_eq!(start(&handle, &request("r5", "try again")).goal, None);
    let mut widened = request("r6", "try again");
    widened.scope = FfiAssistantScope::Workspace;
    assert!(start(&handle, &widened).goal.is_some());
}

#[test]
fn a_question_that_led_to_a_change_is_not_carried_on_again() {
    let (_root, handle) = vault();
    let reply_to = |id: &str, to: &str| {
        let mut request = request(id, "try again");
        request.reply_to = Some(to.into());
        request
    };
    turn(
        &handle,
        &request("r1", "add milk to the list"),
        &reply("Added.", FfiAssistantOutcome::Applied, &[]),
    );
    assert_eq!(start(&handle, &request("r2", "try again")).goal, None);
    assert_eq!(start(&handle, &reply_to("r3", "r1")).goal, None);
    turn(
        &handle,
        &request("r4", "find the soup"),
        &reply("I could not finish.", FfiAssistantOutcome::Incomplete, &[]),
    );
    assert_eq!(
        start(&handle, &reply_to("r5", "r4")).goal.as_deref(),
        Some("find the soup")
    );
}

#[test]
fn a_paused_or_skipped_fact_stays_out_of_every_turn_that_depended_on_it() {
    let (_root, handle) = vault();
    let fact = handle
        .assistant_remember(
            config(),
            0,
            "Lunch is at 12:00".into(),
            FfiAssistantFactSource::Typed,
        )
        .unwrap();
    turn(
        &handle,
        &request("r1", "when do I eat?"),
        &reply("At 12:00.", FfiAssistantOutcome::Answered, &[]),
    );
    turn(
        &handle,
        &request("r2", "are you sure?"),
        &reply("Yes, 12:00 sharp.", FfiAssistantOutcome::Answered, &[]),
    );
    let later = |id: &str| sent(&start(&handle, &request(id, "and drinks?")));
    assert!(later("r3").contains("At 12:00."));

    handle.assistant_pause_fact(fact.id.clone(), true).unwrap();
    let paused = later("r4");
    assert!(!paused.contains("12:00"), "{paused}");
    handle.assistant_pause_fact(fact.id.clone(), false).unwrap();
    assert!(later("r5").contains("sharp"));

    let elsewhere = |id: &str, excluded: bool| {
        let mut request = request(id, "when do I eat?");
        request.conversation_id = "c2".into();
        request.use_earlier = true;
        if excluded {
            request.excluded_fact_ids.push(fact.id.clone());
        }
        sent(&start(&handle, &request))
    };
    assert!(!elsewhere("r6", true).contains("12:00"));
    assert!(elsewhere("r7", false).contains("12:00"));
}

#[test]
fn an_answer_about_one_event_needs_that_event_again() {
    let (_root, handle) = vault();
    let event = |title: &str| FfiAssistantEvent {
        title: title.into(),
        start: "2026-01-05".into(),
        end: "2026-01-06".into(),
        calendar: "Work".into(),
    };
    let ask = |id: &str, events: Vec<FfiAssistantEvent>| {
        let mut request = request(id, "what is on?");
        request.scope = FfiAssistantScope::Workspace;
        request.events = events;
        request
    };
    turn(
        &handle,
        &ask("r1", vec![event("Alpha")]),
        &reply("SENTINEL-A is on.", FfiAssistantOutcome::Answered, &[]),
    );
    let other = start(&handle, &ask("r2", vec![event("Beta")]));
    assert!(!sent(&other).contains("SENTINEL-A"));
    let both = start(&handle, &ask("r3", vec![event("Beta"), event("Alpha")]));
    assert!(sent(&both).contains("SENTINEL-A"));
}

#[test]
fn an_answer_built_from_another_chat_needs_earlier_chats_to_stay_on() {
    let (_root, handle) = vault();
    let ask = |conversation: &str, id: &str, prompt: &str, use_earlier| {
        let mut request = request(id, prompt);
        request.conversation_id = conversation.into();
        request.use_earlier = use_earlier;
        request
    };
    turn(
        &handle,
        &ask("c1", "r1", "where is the kimchi recipe?", false),
        &reply("In the pantry note.", FfiAssistantOutcome::Answered, &[]),
    );
    // Found by the search that runs before the request.
    turn(
        &handle,
        &ask("c2", "r2", "kimchi recipe please", true),
        &reply("SENTINEL-K as before.", FfiAssistantOutcome::Answered, &[]),
    );
    assert!(!sent(&start(&handle, &ask("c2", "r3", "and?", false))).contains("SENTINEL-K"));
    assert!(sent(&start(&handle, &ask("c2", "r4", "and?", true))).contains("SENTINEL-K"));

    // Found by the model's own search during the request.
    let asked = ask("c3", "r5", "bananas?", true);
    let session = start(&handle, &asked);
    assert!(!sent(&session).contains("pantry"));
    let found = recall(
        &handle.shared,
        &config_in(config()),
        &asked,
        "kimchi recipe",
    );
    assert!(found.to_string().contains("pantry"), "{found}");
    session
        .finish(
            &handle.shared,
            &asked,
            &reply("SENTINEL-R.", FfiAssistantOutcome::Answered, &[]),
        )
        .unwrap();
    assert!(!sent(&start(&handle, &ask("c3", "r6", "and?", false))).contains("SENTINEL-R"));
    assert!(sent(&start(&handle, &ask("c3", "r7", "and?", true))).contains("SENTINEL-R"));
}

#[test]
fn two_openings_of_a_vault_record_one_attempt_once() {
    let (root, handle) = vault();
    let other = open(&root);
    let ask = request("r1", "hello");
    let fresh = std::thread::scope(|threads| {
        [&handle, &other]
            .map(|handle| {
                let ask = &ask;
                threads.spawn(move || start(handle, ask).duplicate.is_none())
            })
            .map(|run| run.join().unwrap())
    });
    assert_eq!(fresh.iter().filter(|fresh| **fresh).count(), 1);
}

#[test]
fn packing_keeps_the_question_and_latest_turns_and_excerpts_long_pages() {
    let config = Config {
        base_url: "http://127.0.0.1:1/v1".into(),
        model: "small".into(),
        ..config_in(config())
    };
    let message = |role, text: String| Message { role, text };
    let mut messages = vec![message(Role::System, "rules".into())];
    for at in 0..40 {
        messages.push(message(
            Role::Person,
            format!("question {at} {}", "word ".repeat(100)),
        ));
        messages.push(message(Role::Assistant, "answer ".repeat(100)));
    }
    let body = format!(
        "# Heading\n\n{}\n\nThe marker value is 9.\n\n{}",
        "filler ".repeat(4000),
        "tail ".repeat(4000)
    );
    let question = json!({"today": "2026-01-05", "request": "what is the marker value?",
        "selected_text": "keep me", "open_page": {"id": "p", "title": "P", "text": body}});
    messages.push(message(Role::Person, question.to_string()));
    let Ok(packed) = pack(&config, &messages, 0, None) else {
        panic!("it fits once cut");
    };
    assert!(cost(&packed) <= window(&config).input());
    assert_eq!(packed[0].text, "rules");
    assert!(
        packed[1].text.starts_with("question 38"),
        "{}",
        packed[1].text
    );
    let last: Value = serde_json::from_str(&packed.last().unwrap().text).unwrap();
    assert_eq!(last["request"], "what is the marker value?");
    assert_eq!(last["selected_text"], "keep me");
    let text = last["open_page"]["text"].as_str().unwrap();
    assert!(
        text.contains("# Heading") && text.contains("marker value is 9"),
        "{text}"
    );
    assert_eq!(last["open_page"]["cut"], true);

    let huge = json!({"today": "2026-01-05", "request": "x".repeat(60_000)});
    let messages = [
        message(Role::System, "rules".into()),
        message(Role::Person, huge.to_string()),
    ];
    assert!(matches!(
        pack(&config, &messages, 0, None),
        Err(Failure::Failed(..))
    ));
}
