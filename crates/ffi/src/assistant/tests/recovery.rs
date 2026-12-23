use super::*;

const HUB: &str =
    "---\nid: hub\n---\nOld summary: no open positions.\n\n![[Catalog|Current records]]\n";
const DB: &str = "---\nid: db-id\nkind: database\ndatabase:\n  properties:\n    - {id: job, name: Role, type: text}\n    - {id: stage, name: Status, type: select, options: [{id: a, name: Open, color: blue}, {id: b, name: Closed, color: red}]}\n  views: []\n---\n";
const RECORD: &str =
    "---\nid: match-id\nRole: Cartographer\nStatus: Open\n---\nNot part of the field projection\n";
const BAD: [&str; 2] = [
    "I will look. <|start|>assistant to=tool_rows<|message|>{\"id\":\"hub\"}",
    "Looking now. <|start|>assistant to=tool_rows<message>{\"id\":\"hub\"}</message>\n</function>",
];

fn hub() -> FfiAssistantRequest {
    let mut q = request("Find the open cartographer and cite the record.");
    q.page_id = Some("hub".into());
    q.allow_edits = false;
    q
}

fn last_message(turn: &Value) -> Value {
    let text = turn["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    serde_json::from_str(text).unwrap()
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
    {
        let vault = lock(&handle.shared.vault);
        let rows = basa_core::database::rows_of(&vault.index().state, "db-id");
        assert_eq!(rows.len(), 163);
        assert_eq!(rows.last().unwrap().id, "match-id");
    }
    for bad in BAD {
        let (config, asked) = model(
            vec![
                json!(bad),
                json!({"rows":{"id":"db-id","query":"cartographer OPEN"}}),
                json!({"reply":"[[지도 제작]] is open."}),
            ],
            |_| {},
        );
        let mut retry = hub();
        retry.history = vec![
            FfiAssistantTurn {
                role: FfiAssistantRole::Person,
                text: "Check the catalog".into(),
            },
            FfiAssistantTurn {
                role: FfiAssistantRole::Assistant,
                text: bad.into(),
            },
        ];
        let reply = handle.assistant_ask(config, retry, None).unwrap();
        assert_eq!(reply.text, "[[지도 제작]] is open.");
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
        let page = &last_message(&sent[0])["open_page"];
        assert_eq!(
            page["embedded_databases"],
            json!([{"id":"db-id","title":"Catalog","label":"Current records"}])
        );
        assert!(sent[0].to_string().contains("Check the catalog"));
        assert!(
            sent.iter()
                .all(|turn| !turn.to_string().contains("tool_rows"))
        );
        let response = last_message(&sent[2]);
        let rows = &response["results"][0]["rows"];
        assert_eq!(
            rows,
            &json!([{"id":"match-id","title":"지도 제작","fields":{"Role":"Cartographer","Status":"Open"}}])
        );
        assert!(!response.to_string().contains("other-"));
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
        q.scope = FfiAssistantScope::Provided;
        q.added_page_ids.push("hub".into());
        let (config, asked) = model(
            vec![json!({"rows":{"id":id,"query":"cartographer"}})],
            |_| {},
        );
        let reply = handle.assistant_ask(config, q, None).unwrap();
        assert_eq!(reply.text, tools::ROW_SCOPE);
        assert!(reply.notices.is_empty());
        let sent = asked.lock().unwrap();
        let question = last_message(&sent[0]);
        assert!(!question.to_string().contains("db-id"));
        assert!(!question.to_string().contains("match-id"));
        assert!(!reply.pages_read.iter().any(|p| p.id == "match-id"));
    }
    let mut q = hub();
    q.scope = FfiAssistantScope::Provided;
    q.added_page_ids = vec!["db-id".into()];
    let (config, asked) = model(
        vec![
            json!({"rows":{"id":"db-id","query":"cartographer"}}),
            json!({"reply":"[[Item]]", "edits":[{"page":"hub","append":"unsafe"}]}),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(
        last_message(&asked.lock().unwrap()[1])
            .to_string()
            .contains("match-id")
    );
    assert!(reply.edits.is_empty());
    assert!(reply.notices.is_empty());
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
            json!({"read":["folder","Leaf","unrelated"],"search":["seek"],"tasks":true,
            "properties":["leaf"],"rows":{"id":"db-id","query":"open"}}),
            json!({"edits":[{"page":"hub","append":"proxy"}]}),
            json!({"reply":"Review [[Leaf]]","edits":[{"page":"leaf","append":"New text"}]}),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    let sent = asked.lock().unwrap();
    let question = last_message(&sent[0]);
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
    let data = last_message(&sent[1]).to_string();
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
    assert!(last_message(&sent[2]).to_string().contains("matching row"));
    assert!(reply.notices.is_empty());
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
            json!({"read":["leaf"],"tasks":true,"search":["Hidden"],"properties":["leaf"]}),
            json!({"reply":"Not accessible."}),
        ],
        move |round| {
            if round == 0 {
                fs::write(&parent, [0xff, 0xff]).unwrap();
            }
        },
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(!reply.pages_read.iter().any(|p| p.id == "leaf"));
    let data = last_message(&asked.lock().unwrap()[1]).to_string();
    assert!(
        !data.contains("Hidden content") && !data.contains("leaf"),
        "{data}"
    );
}

#[test]
fn malformed_or_quoted_writes_never_execute_even_in_save_mode() {
    let (root, handle) = vault(&[("Note.md", NOTE)]);
    let prompt = "Explain this example: {\"edits\": [{\"page\":\"note\", \"append\":\"unsafe\"}]}";
    let write = json!({"edits":[{"page":"note","append":"unsafe"}]});
    for first in [
        json!(BAD[0]),
        json!(format!("Example: {write}")),
        write.clone(),
    ] {
        let (config, asked) = model(vec![first, write.clone()], |_| {});
        let result = handle.assistant_ask(config, request(prompt), None);
        assert!(
            matches!(result, Err(FfiAssistantError::Provider {message}) if !message.contains("tool_rows") && !message.is_empty())
        );
        assert_eq!(asked.lock().unwrap().len(), 2);
        assert!(handle.assistant_edits(None).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(root.path().join("vault/Note.md")).unwrap(),
            NOTE
        );
    }
}

#[test]
fn repeated_native_calls_and_exhausted_lookups_fail_without_leaking_or_saving() {
    let (_root, handle) = vault(&[("Index.md", HUB)]);
    for answers in [
        vec![json!(BAD[0]), json!(BAD[1])],
        vec![json!({"read":["hub"]}); 6],
    ] {
        let rounds = answers.len();
        let (config, asked) = model(answers, |_| {});
        let result = handle.assistant_ask(config, hub(), None);
        assert!(
            matches!(result, Err(FfiAssistantError::Provider {message}) if !message.contains('<') && !message.is_empty())
        );
        assert_eq!(asked.lock().unwrap().len(), rounds);
        assert!(handle.assistant_edits(None).unwrap().is_empty());
    }
}
