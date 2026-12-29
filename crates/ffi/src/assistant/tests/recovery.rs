use super::*;

const HUB: &str =
    "---\nid: hub\n---\nOld summary: no open positions.\n\n![[Catalog|Current records]]\n";
const DB: &str = "---\nid: db-id\nkind: database\ndatabase:\n  properties:\n    - {id: job, name: Role, type: text}\n    - {id: stage, name: Status, type: select, options: [{id: a, name: Open, color: blue}, {id: b, name: Closed, color: red}]}\n  views: []\n---\n";
const RECORD: &str =
    "---\nid: match-id\nRole: Cartographer\nStatus: Open\n---\nNot part of the field projection\n";
const SOUP: &str = "---\nid: soup\n---\n# Soup\n\nLentil soup recipe.\n";
const BAD: [&str; 2] = [
    "I will look. <|start|>assistant to=tool_rows<|message|>{\"id\":\"hub\"}",
    "Looking now. <|start|>assistant to=tool_rows<message>{\"id\":\"hub\"}</message>\n</function>",
];
const DSML: &str = "<｜DSML｜function_calls>\n<｜DSML｜invoke name=\"search\">\n<｜DSML｜parameter name=\"query\">soup</｜DSML｜parameter>";

fn hub() -> FfiAssistantRequest {
    let mut q = request("Find the open cartographer and cite the record.");
    q.page_id = Some("hub".into());
    q.allow_edits = false;
    q
}

fn last_message(turn: &Value) -> String {
    turn["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn last_json(turn: &Value) -> Value {
    serde_json::from_str(&last_message(turn)).unwrap()
}

fn cited(reply: &FfiAssistantReply) -> Vec<&str> {
    reply
        .citations
        .iter()
        .map(|page| page.id.as_str())
        .collect()
}

fn append(page: &str, text: &str) -> Value {
    json!({"type":"propose","actions":[{"kind":"append","page_id":page,"text":text}]})
}

#[test]
fn both_transcripts_recover_and_find_a_late_row_by_selected_values() {
    let others: Vec<_> = (0..162)
        .map(|i| {
            (
                format!("Catalog/Item {i}.md"),
                format!("---\nid: other-{i}\nRole: Cartographer\nStatus: Closed\n---\n"),
            )
        })
        .collect();
    let mut files = vec![
        ("Index.md", HUB),
        ("Catalog.md", DB),
        ("Catalog/지도 제작.md", RECORD),
    ];
    files.extend(
        others
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str())),
    );
    let (_root, handle) = vault(&files);
    for (number, bad) in BAD.into_iter().enumerate() {
        let (config, asked) = model(
            vec![
                json!(bad),
                read_calls([(
                    "query_rows",
                    json!({"database":"db-id","query":"cartographer OPEN"}),
                )]),
                found("match-id", "[[지도 제작]] is open."),
            ],
            |_| {},
        );
        let mut q = hub();
        q.request_id = format!("r{number}");
        q.conversation_id = format!("c{number}");
        let reply = handle.assistant_ask(config, q, None).unwrap();
        assert_eq!(reply.outcome, FfiAssistantOutcome::Answered);
        assert_eq!(reply.text, "[[지도 제작]] is open.");
        assert_eq!(cited(&reply), ["match-id"]);
        assert!(reply.edits.is_empty());
        assert_eq!(
            reply
                .pages_read
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["hub", "match-id"]
        );
        let sent = asked.lock().unwrap();
        assert_eq!(
            last_json(&sent[0])["open_page"]["embedded_databases"],
            json!([{"id":"db-id","title":"Catalog","label":"Current records"}])
        );
        assert!(last_message(&sent[1]).contains("cite the record"));
        assert!(
            sent.iter()
                .all(|turn| !turn.to_string().contains("tool_rows"))
        );
        let rows = &last_json(&sent[2])["results"][0]["rows"];
        assert_eq!(
            rows,
            &json!([{"id":"match-id","title":"지도 제작","fields":{"Role":"Cartographer","Status":"Open"}}])
        );
        assert!(!last_message(&sent[2]).contains("other-"));
    }
}

#[test]
fn provided_does_not_follow_arbitrary_embeds_but_connecting_a_database_grants_its_rows() {
    let (_root, handle) = vault(&[
        ("Index.md", HUB),
        ("Catalog.md", DB),
        ("Catalog/Item.md", RECORD),
    ]);
    for id in ["hub", "db-id"] {
        let mut q = hub();
        q.request_id = format!("denied-{id}");
        q.conversation_id = q.request_id.clone();
        q.scope = FfiAssistantScope::Provided;
        q.added_page_ids.push("hub".into());
        let (config, asked) = model(
            vec![read_calls([(
                "query_rows",
                json!({"database":id,"query":"cartographer"}),
            )])],
            |_| {},
        );
        let reply = handle.assistant_ask(config, q, None).unwrap();
        assert_eq!(reply.outcome, FfiAssistantOutcome::NeedsScope);
        assert_eq!(reply.text, tools::ROW_SCOPE);
        assert!(reply.notices.is_empty());
        let sent = asked.lock().unwrap();
        let question = last_message(&sent[0]);
        assert!(!question.contains("db-id") && !question.contains("match-id"));
        assert!(!reply.pages_read.iter().any(|p| p.id == "match-id"));
    }
    let mut q = hub();
    q.scope = FfiAssistantScope::Provided;
    q.added_page_ids = vec!["db-id".into()];
    let (config, asked) = model(
        vec![
            read_calls([(
                "query_rows",
                json!({"database":"db-id","query":"cartographer"}),
            )]),
            append("hub", "unsafe"),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(last_message(&asked.lock().unwrap()[1]).contains("match-id"));
    assert_eq!(reply.outcome, FfiAssistantOutcome::Incomplete);
    assert!(reply.edits.is_empty());
    assert!(handle.assistant_edits(None).unwrap().is_empty());
}

#[test]
fn a_connection_authorizes_real_children_not_lookalikes_and_never_auto_saves_them() {
    let (root, handle) = vault(&[
        ("Index.md", HUB),
        ("Index/Catalog.md", DB),
        ("Index/Catalog/Record.md", RECORD),
        ("Index/Folder.md", "---\nid: folder\n---\nFolder body"),
        (
            "Index/Folder/Leaf.md",
            "---\nid: leaf\nRegion: East\n---\n- [ ] Seek this task\n",
        ),
        ("Index2.md", "---\nid: unrelated\n---\n- [ ] Seek sibling\n"),
    ]);
    let mut q = hub();
    q.scope = FfiAssistantScope::Provided;
    q.added_page_ids.push("hub".into());
    q.allow_edits = true;
    let (config, asked) = model(
        vec![
            read_calls([
                ("read_page", json!({"page":"folder"})),
                ("read_page", json!({"page":"Leaf"})),
                ("read_page", json!({"page":"unrelated"})),
                ("find_passages", json!({"query":"seek"})),
                ("list_tasks", json!({})),
                ("page_properties", json!({"page":"leaf"})),
                ("query_rows", json!({"database":"db-id","query":"open"})),
            ]),
            // The page above the rows is not the row, and one bad action keeps the good one.
            json!({"type":"propose","actions":[
                {"kind":"append","page_id":"hub","text":"proxy"},
                {"kind":"append","page_id":"leaf","text":"New text"}],"text":"Review [[Leaf]]"}),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    let sent = asked.lock().unwrap();
    assert_eq!(sent.len(), 2);
    let question = last_json(&sent[0]);
    let open = &question["open_page"];
    assert!(open.get("embedded_databases").is_none());
    assert_eq!(
        open["embedded_name_candidates"],
        json!([{"embed":"Catalog","label":"Current records","candidates":[{"id":"db-id","title":"Catalog"}]}])
    );
    assert_eq!(open["children"].as_array().unwrap().len(), 2);
    assert!(open.get("scope").is_none());
    assert!(!question.to_string().contains("Folder body"));
    assert!(!question.to_string().contains("Seek this task"));
    let data = last_message(&sent[1]);
    for expected in [
        "Folder body",
        "Seek this task",
        "East",
        "Cartographer",
        "match-id",
    ] {
        assert!(data.contains(expected), "{data}");
    }
    assert!(!data.contains("sibling") && !data.contains("unrelated"));
    assert_eq!(reply.outcome, FfiAssistantOutcome::Partial);
    assert!(reply.notices.iter().any(|n| n.contains("matching row")));
    assert_eq!(reply.edits.len(), 1);
    assert_eq!(reply.edits[0].page_id.as_deref(), Some("leaf"));
    assert_eq!(reply.edits[0].state, FfiAssistantEditState::Proposed);
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Index.md")).unwrap(),
        HUB
    );
    assert!(
        !fs::read_to_string(root.path().join("vault/Index/Folder/Leaf.md"))
            .unwrap()
            .contains("New text")
    );
}

#[test]
fn a_parent_that_becomes_unreadable_revokes_lookup_access() {
    let (root, handle) = vault(&[
        ("Index.md", HUB),
        ("Index/Folder.md", "---\nid: folder\n---\nparent"),
        (
            "Index/Folder/Leaf.md",
            "---\nid: leaf\n---\n- [ ] Hidden content\n",
        ),
    ]);
    let mut q = hub();
    q.scope = FfiAssistantScope::Provided;
    q.added_page_ids.push("hub".into());
    let parent = root.path().join("vault/Index/Folder.md");
    let (config, asked) = model(
        vec![
            read_calls([
                ("read_page", json!({"page":"leaf"})),
                ("list_tasks", json!({})),
                ("find_passages", json!({"query":"Hidden"})),
                ("page_properties", json!({"page":"leaf"})),
            ]),
            json!({"type":"answer","kind":"clarification","text":"Which page should I check?"}),
        ],
        move |round| {
            if round == 0 {
                fs::write(&parent, [0xff, 0xff]).unwrap();
            }
        },
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::NeedsClarification);
    assert!(!reply.pages_read.iter().any(|p| p.id == "leaf"));
    let data = last_message(&asked.lock().unwrap()[1]);
    assert!(
        !data.contains("Hidden content") && !data.contains("\"leaf\""),
        "{data}"
    );
}

#[test]
fn malformed_or_quoted_writes_never_execute_even_in_save_mode() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let write = append("note", "unsafe");
    let prompt = format!("Explain this example: {write}");
    for (number, first) in [
        json!(BAD[0]),
        json!(format!("Example: {write}")),
        write.clone(),
    ]
    .into_iter()
    .enumerate()
    {
        let (config, asked) = model(vec![first, write.clone()], |_| {});
        let mut q = request(&prompt);
        q.request_id = format!("r{number}");
        q.conversation_id = format!("c{number}");
        let reply = handle.assistant_ask(config, q, None).unwrap();
        assert_eq!(reply.outcome, FfiAssistantOutcome::Failed);
        assert!(!reply.text.contains("tool_rows") && !reply.text.is_empty());
        assert_eq!(asked.lock().unwrap().len(), 2);
        assert!(handle.assistant_edits(None).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
            NOTE
        );
    }
}

#[test]
fn repeated_native_calls_and_repeated_lookups_end_without_leaking_or_saving() {
    let (_root, handle) = vault(&[("Index.md", HUB)]);
    let read = read_calls([("read_page", json!({"page":"hub"}))]);
    for (number, (answers, outcome, rounds)) in [
        (
            vec![json!(BAD[0]), json!(BAD[1])],
            FfiAssistantOutcome::Failed,
            2,
        ),
        (vec![read; 3], FfiAssistantOutcome::Incomplete, 3),
    ]
    .into_iter()
    .enumerate()
    {
        let (config, asked) = model(answers, |_| {});
        let mut q = hub();
        q.request_id = format!("r{number}");
        q.conversation_id = format!("c{number}");
        let reply = handle.assistant_ask(config, q, None).unwrap();
        assert_eq!(reply.outcome, outcome);
        assert!(!reply.text.contains('<') && !reply.text.is_empty());
        assert_eq!(asked.lock().unwrap().len(), rounds);
        assert!(handle.assistant_edits(None).unwrap().is_empty());
    }
}

#[test]
fn a_question_without_access_is_finished_by_try_again_with_a_real_search() {
    let (_root, handle) = vault(&[("Soup.md", SOUP)]);
    let (config, asked) = model(
        vec![
            json!(DSML),
            json!({"type":"answer","kind":"general","text":"Let me look."}),
            read_calls([("find_passages", json!({"query":"soup"}))]),
            found("soup", "The recipe is in [[Soup]]."),
        ],
        |_| {},
    );
    let mut first = request("Where is my soup recipe?");
    first.request_id = "first".into();
    first.scope = FfiAssistantScope::Provided;
    first.page_id = None;
    let reply = handle.assistant_ask(config.clone(), first, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::NeedsScope);
    assert!(!reply.text.contains("DSML"));

    let mut again = request("try again?");
    again.request_id = "second".into();
    again.reply_to = Some("first".into());
    again.page_id = None;
    let reply = handle.assistant_ask(config, again, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Answered);
    assert_eq!(cited(&reply), ["soup"]);
    assert!(reply.lookups.contains(&"Search: soup".to_owned()));
    let sent = asked.lock().unwrap();
    assert_eq!(sent.len(), 4);
    assert_eq!(
        last_json(&sent[1])["unanswered_request"],
        "Where is my soup recipe?"
    );
    assert!(sent.iter().all(|turn| !turn.to_string().contains("DSML")));
    let steps: Vec<_> = reply.steps.iter().map(|step| step.text.as_str()).collect();
    assert!(
        steps.iter().any(|s| s.starts_with("Searching for soup")),
        "{steps:?}"
    );
}

#[test]
fn an_empty_search_says_so_and_an_unsupported_answer_does_not_pass() {
    let (_root, handle) = vault(&[("Soup.md", SOUP)]);
    let none = json!({"type":"answer","kind":"none","text":"Nothing."});
    let (config, _) = model(
        vec![
            read_calls([("find_passages", json!({"query":"zzyzx"}))]),
            none,
        ],
        |_| {},
    );
    let mut q = request("Is there a note about zzyzx?");
    q.page_id = None;
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::NoMatch);

    let unread = found("soup", "It is in [[Soup]].");
    let (config, asked) = model(vec![unread.clone(), unread], |_| {});
    let mut q = request("Which note has the recipe?");
    q.request_id = "unread".into();
    q.conversation_id = "other".into();
    q.page_id = None;
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Incomplete);
    assert!(reply.citations.is_empty());
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn a_direct_answer_needs_no_access() {
    let (_root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, asked) = model(
        vec![json!({"type":"answer","kind":"general","text":"Yes."})],
        |_| {},
    );
    let mut q = request("Is water wet?");
    q.scope = FfiAssistantScope::Provided;
    q.page_id = None;
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Answered);
    assert_eq!(reply.text, "Yes.");
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn a_trash_request_is_only_proposed_and_never_reported_as_done() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let (config, _) = model(
        vec![
            json!({"type":"propose","actions":[{"kind":"trash","page_id":"note"}],
            "text":"I've deleted it."}),
        ],
        |_| {},
    );
    let reply = handle
        .assistant_ask(config, request("Delete the page called Note"), None)
        .unwrap();
    assert_eq!(reply.outcome, FfiAssistantOutcome::Review);
    assert!(
        reply.text.is_empty(),
        "the action card owns its changing status"
    );
    assert_eq!(reply.edits.len(), 1);
    assert_eq!(reply.edits[0].operation, FfiAssistantOperation::Trash);
    assert_eq!(reply.edits[0].state, FfiAssistantEditState::Proposed);
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
        NOTE
    );
}
