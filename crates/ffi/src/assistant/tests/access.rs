use super::*;

const LEAF: &str = "---\nid: leaf\nRegion: East\n---\n- [ ] Seek the hidden text\n";

fn files() -> [(&'static str, &'static str); 4] {
    [
        ("Hub.md", "---\nid: hub\n---\nHub"),
        ("Hub/Leaf.md", LEAF),
        ("Private.md", "---\nid: private\n---\nPrivate body"),
        ("Private/Secret.md", "---\nid: secret\n---\nSecret body"),
    ]
}

fn provided() -> FfiAssistantRequest {
    let mut q = request("Look and update.");
    q.scope = FfiAssistantScope::Provided;
    q.page_id = Some("hub".into());
    q.added_page_ids = vec!["hub".into()];
    q
}

/// The answer to the last lookup the model was sent.
fn told(turn: &Value) -> Value {
    let text = turn["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    serde_json::from_str(text).unwrap()
}

#[test]
fn a_page_that_leaves_the_connection_during_the_question_is_not_told_or_changed() {
    for to in ["Private/Leaf.md", ".trash/Leaf.md"] {
        // Before the lookup: nothing of the page is told. After it: the edit is left out.
        for leaves_at in [0, 2] {
            let (root, handle) = vault(&files());
            let (dir, shared) = (root.path().join("vault"), Arc::clone(&handle));
            let (config, asked) = model(
                vec![
                    json!({"read":["leaf","Leaf"],"search":["seek"],"tasks":true,"properties":["leaf"]}),
                    json!({"read":["hub"]}),
                    json!({"reply":"Done","edits":[{"page":"leaf","append":"unsafe"}]}),
                    json!({"reply":"Done"}),
                ],
                move |round| {
                    if round == leaves_at {
                        fs::create_dir_all(dir.join(to).parent().unwrap()).unwrap();
                        fs::rename(dir.join("Hub/Leaf.md"), dir.join(to)).unwrap();
                        lock(&shared.shared.vault).refresh(&[], &[]);
                    }
                },
            );
            let reply = handle.assistant_ask(config, provided(), None).unwrap();
            let first = told(&asked.lock().unwrap()[1]).to_string();
            assert_eq!(first.contains("hidden text"), leaves_at == 2, "{first}");
            assert_eq!(first.contains("East"), leaves_at == 2, "{first}");
            assert!(reply.edits.is_empty());
            assert!(handle.assistant_edits(None).unwrap().is_empty());
            assert_eq!(
                fs::read_to_string(root.path().join("vault").join(to)).unwrap(),
                LEAF
            );
        }
    }
}

#[test]
fn a_page_out_of_scope_answers_like_one_that_does_not_exist() {
    let (_root, handle) = vault(&files());
    let mut answers = Vec::new();
    for wanted in ["secret", "Secret", "no-such-page"] {
        let (config, asked) = model(
            vec![
                json!({"read":[wanted],"search":["Secret body"],"properties":[wanted],
                    "rows":{"id":wanted,"query":"x"}}),
                json!({"reply":"Not found."}),
            ],
            |_| {},
        );
        handle.assistant_ask(config, provided(), None).unwrap();
        answers.push(told(&asked.lock().unwrap()[1]));
    }
    assert!(!answers[0].to_string().contains("ecret body\",\"title"));
    assert_eq!(answers[0], answers[2]);
    assert_eq!(answers[1], answers[2]);
}

#[test]
fn a_connection_that_was_removed_is_not_remembered() {
    let (_root, handle) = vault(&files());
    let mut q = provided();
    q.added_page_ids.clear();
    q.history = vec![
        FfiAssistantTurn {
            role: FfiAssistantRole::Person,
            text: "Read the leaf".into(),
        },
        FfiAssistantTurn {
            role: FfiAssistantRole::Assistant,
            text: "[[Leaf]] is connected (id leaf).".into(),
        },
    ];
    let (config, asked) = model(
        vec![
            json!({"read":["leaf"],"tasks":true}),
            json!({"reply":"Not available."}),
        ],
        |_| {},
    );
    handle.assistant_ask(config, q, None).unwrap();
    let answer = told(&asked.lock().unwrap()[1]).to_string();
    assert!(
        !answer.contains("hidden text") && !answer.contains("\"leaf\""),
        "{answer}"
    );
}

#[test]
fn a_question_cancelled_while_the_model_answers_looks_nothing_up_and_changes_nothing() {
    for answer in [
        json!({"read":["leaf"],"tasks":true}),
        json!({"reply":"Done","edits":[{"page":"hub","append":"unsafe"}]}),
    ] {
        let (root, handle) = vault(&files());
        let shared = Arc::clone(&handle);
        let (config, asked) = model(vec![answer, json!({"reply":"Done"})], move |_| {
            assert!(shared.assistant_cancel("r".into()));
        });
        let result = handle.assistant_ask(config, provided(), None);
        assert!(matches!(result, Err(FfiAssistantError::Cancelled)));
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(handle.assistant_edits(None).unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(root.path().join("vault/Hub.md")).unwrap(),
            files()[0].1
        );
    }
}

#[test]
fn a_missing_database_in_the_whole_workspace_is_not_called_a_scope_limit() {
    let (_root, handle) = vault(&files());
    let mut q = provided();
    q.scope = FfiAssistantScope::Workspace;
    let (config, asked) = model(
        vec![
            json!({"rows":{"id":"no-such-page","query":"x"}}),
            json!({"reply":"There is none."}),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert_eq!(reply.text, "There is none.");
    assert!(reply.notices.is_empty());
    assert!(
        !told(&asked.lock().unwrap()[1])
            .to_string()
            .contains(tools::ROW_SCOPE)
    );
}

#[test]
fn an_embed_names_every_included_database_of_that_name_and_nothing_tells_of_a_hidden_one() {
    let db = |id: &str| {
        format!("---\nid: {id}\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n")
    };
    let hub = "---\nid: hub\n---\n![[Catalog|Records]] ![[Area/Log.md]] ![[Nowhere]]\n";
    let mut included = vec![
        ("Hub.md", hub.to_owned()),
        ("Hub/Catalog.md", db("one")),
        ("Hub/Catalog/Row.md", "---\nid: row\n---\nRow".to_owned()),
        ("Hub/Area.md", "---\nid: area\n---\n".to_owned()),
        ("Hub/Area/Log.md", db("log")),
    ];
    let hidden: [Vec<(&str, String)>; 5] = [
        vec![],
        vec![("Catalog.md", db("x1"))],
        vec![("Catalog.md", "---\nid: x1\n---\n".to_owned())],
        vec![("Area/Log.md", db("x2")), ("Nowhere.md", db("x3"))],
        vec![("A.md", db("x4").replace("kind:", "title: Catalog\nkind:"))],
    ];
    let ask = |files: &[(&str, String)]| {
        let files: Vec<_> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let (_root, handle) = vault(&files);
        let (config, asked) = model(
            vec![
                json!({"read":["hub"],"rows":{"id":"hub","query":"row"}}),
                json!({"reply":"Done","edits":[{"page":"row","append":"unsafe"}]}),
                json!({"reply":"Done"}),
            ],
            |_| {},
        );
        let reply = handle.assistant_ask(config, provided(), None).unwrap();
        // A candidate is not a page that was read, so nothing of it can be edited.
        assert!(reply.edits.is_empty() && handle.assistant_edits(None).unwrap().is_empty());
        let sent = asked.lock().unwrap();
        (told(&sent[0]), told(&sent[1]))
    };
    let expected = ask(&included);
    let open = &expected.0["open_page"];
    assert!(open.get("embedded_databases").is_none());
    assert_eq!(
        open["embedded_name_candidates"],
        json!([
            {"embed":"Catalog","label":"Records","candidates":[{"id":"one","title":"Catalog"}]},
            {"embed":"Area/Log.md","label":"Log.md","candidates":[{"id":"log","title":"Log"}]},
        ])
    );
    assert_eq!(open["children"].as_array().unwrap().len(), 2);
    for more in hidden {
        let files = [included.clone(), more].concat();
        assert_eq!(ask(&files), expected);
    }

    included.push(("Hub/Area/Catalog.md", db("two")));
    let several = ask(&included).0;
    assert_eq!(
        several["open_page"]["embedded_name_candidates"][0]["candidates"],
        json!([
            {"id":"one","title":"Catalog","under":"Hub"},
            {"id":"two","title":"Catalog","under":"Area"},
        ])
    );
}
