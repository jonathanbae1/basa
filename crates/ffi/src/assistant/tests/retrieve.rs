use super::*;

const HUB: &str = "---\nid: hub\n---\nHub\n";
const VISITS: &str = "---\nid: visits\nkind: database\ndatabase:\n  properties:\n    - {id: state, name: State, type: select, options: [{id: s1, name: Planned, color: green}]}\n  views: []\n---\n";
const PLAN: &str = "---\nid: plan\n---\n# Budget\n\nThe harbour budget is 40.\n";

/// Fourteen visits with a state the column does not declare, and one with a field that is no column.
fn files() -> Vec<(String, String)> {
    let mut files = vec![
        ("Hub.md".to_owned(), HUB.to_owned()),
        ("Hub/Plan.md".to_owned(), PLAN.to_owned()),
        ("Hub/Visits.md".to_owned(), VISITS.to_owned()),
        (
            "Hub/Visits/Parcel.md".to_owned(),
            "---\nid: parcel\nState: Planned\nCourier: pigeon\n---\n".to_owned(),
        ),
    ];
    files.extend((0..14).map(|n| {
        (
            format!("Hub/Visits/V{n:02}.md"),
            format!("---\nid: v{n:02}\nState: Walk-in\n---\n"),
        )
    }));
    files
}

fn hidden() -> Vec<(String, String)> {
    [
        ("Private.md", "---\nid: private\n---\nharbour\n"),
        ("Private/Visits.md", &VISITS.replace("visits", "visits2")),
        (
            "Private/Visits/Secret.md",
            "---\nid: secret\nState: WALK-IN\nCourier: pigeon\n---\nThe harbour budget is 99. [[Plan]]\n",
        ),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .to_vec()
}

fn open(files: &[(String, String)]) -> (tempfile::TempDir, Arc<VaultHandle>) {
    let files: Vec<_> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    vault(&files)
}

fn question(scope: FfiAssistantScope) -> FfiAssistantRequest {
    let mut q = request("Look.");
    q.scope = scope;
    q.page_id = Some("hub".into());
    q.added_page_ids = vec!["hub".into()];
    q
}

/// What the model was told by its lookups before `turn`.
fn results(turn: &Value) -> Vec<Value> {
    let text = turn["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    let told: Value = serde_json::from_str(text).unwrap();
    told["results"].as_array().unwrap().clone()
}

/// A file's time is that of the test run.
fn without_times(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.remove("updated_ms");
            object.values_mut().for_each(without_times);
        }
        Value::Array(items) => items.iter_mut().for_each(without_times),
        _ => {}
    }
}

#[test]
fn rows_find_by_words_and_only_a_query_counts() {
    for scope in [FfiAssistantScope::Workspace, FfiAssistantScope::Provided] {
        let (_root, handle) = open(&files());
        let (config, asked) = model(
            vec![
                json!({"rows":{"id":"visits","query":"walk-in"},"retrieve":[
                    {"tool":"query_database","arguments":{"database":"Visits","filter":{"property":"State","op":"is","value":"Walk-in"}}},
                    {"tool":"query_database","arguments":{"database":"visits","group_by":"State"}},
                    {"tool":"query_database","arguments":{"database":"visits","filter":{"property":"Courier","op":"is","value":"pigeon"}}}]}),
                json!({"rows":{"id":"visits","query":"pigeon"}}),
                json!({"reply":"Fourteen."}),
            ],
            |_| {},
        );
        let reply = handle.assistant_ask(config, question(scope), None).unwrap();
        let sent = asked.lock().unwrap();
        let told = results(&sent[1]);
        assert_eq!(told[0]["rows"].as_array().unwrap().len(), 12);
        assert_eq!(told[0]["cut"], true);
        assert!(told[0]["note"].as_str().unwrap().contains("no total"));

        assert_eq!(told[1]["result"]["total"], 14, "{}", told[1]);
        assert_eq!(told[1]["result"]["counts_complete"], true);
        let groups: Vec<_> = told[2]["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| (group["key"].as_str().unwrap(), group["count"].as_u64()))
            .collect();
        assert_eq!(groups, [("Planned", Some(1)), ("Walk-in", Some(14))]);

        // A field that is no column is found by words, and has no total.
        assert_eq!(told[3]["error"]["reason"], "unknown_property");
        assert!(told[3].get("result").is_none());
        let found = results(&sent[2]);
        assert_eq!(found[0]["rows"].as_array().unwrap().len(), 1);
        assert_eq!(found[0]["rows"][0]["id"], "parcel");
        assert_eq!(found[0]["cut"], false);
        assert!(found[0].get("note").is_none());

        let read: Vec<_> = reply
            .pages_read
            .iter()
            .map(|page| page.id.as_str())
            .collect();
        assert!(
            read.contains(&"visits") && read.contains(&"parcel"),
            "{read:?}"
        );
    }
}

/// The column shows "Jul 1". Words find the shown and the stored day, both are told as stored, and only the query
/// gives a total.
#[test]
fn a_year_is_counted_from_the_stored_day() {
    const TRIPS: &str = "---\nid: trips\nkind: database\ndatabase:\n  properties:\n    - {id: day, name: Day, type: date, dateFormat: MMM D}\n  views: []\n---\n";
    let mut files = vec![
        ("Hub.md".to_owned(), HUB.to_owned()),
        ("Hub/Trips.md".to_owned(), TRIPS.to_owned()),
    ];
    for (name, year, trips) in [("Early", 2024, 3), ("Middle", 2025, 15), ("Late", 2026, 2)] {
        files.extend((0..trips).map(|n| {
            (
                format!("Hub/Trips/{name} {n:02}.md"),
                format!(
                    "---\nid: t{year}-{n:02}\nDay: {year}-07-{:02}\n---\n",
                    n + 1
                ),
            )
        }));
    }
    let (_root, handle) = open(&files);
    let year = json!({"all":[{"property":"Day","op":"gte","value":"2025-01-01"},
        {"property":"Day","op":"lte","value":"2025-12-31"}]});
    let (config, asked) = model(
        vec![
            json!({"rows":{"id":"trips","query":"2025"},"retrieve":[
                {"tool":"query_database","arguments":{"database":"trips","filter":year,"select":["Day"]}},
                {"tool":"query_database","arguments":{"database":"trips","group_by":"Day","date_unit":"year"}}]}),
            json!({"rows":{"id":"trips","query":"jul 15"}}),
            json!({"rows":{"id":"trips","query":"albatross"}}),
            json!({"reply":"Fifteen."}),
        ],
        |_| {},
    );
    handle
        .assistant_ask(config, question(FfiAssistantScope::Provided), None)
        .unwrap();
    let sent = asked.lock().unwrap();
    let told = results(&sent[1]);
    let found = told[0]["rows"].as_array().unwrap();
    assert_eq!(found.len(), 12);
    assert!(
        found.iter().all(|row| row["fields"]["Day"]
            .as_str()
            .unwrap()
            .starts_with("2025-07-")),
        "{}",
        told[0]
    );
    assert_eq!(told[0]["cut"], true);
    let by_shown_day = &results(&sent[2])[0];
    assert_eq!(
        by_shown_day["rows"],
        json!([{"id":"t2025-14","title":"Middle 14","fields":{"Day":"2025-07-15"}}])
    );
    // Words that no record holds prove nothing, and the answer says so.
    let missed = &results(&sent[3])[0];
    assert_eq!(missed["rows"], json!([]));
    assert!(missed["note"].as_str().unwrap().contains("query_database"));

    assert_eq!(told[1]["result"]["total"], 15, "{}", told[1]);
    assert_eq!(told[1]["result"]["counts_complete"], true);
    let day = &told[1]["result"]["items"][0]["values"]["Day"];
    assert!(day.as_str().unwrap().starts_with("2025-07-"), "{day}");
    let counts: Vec<_> = told[2]["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["count"].as_u64().unwrap())
        .collect();
    assert_eq!(counts, [3, 15, 2], "{}", told[2]);
}

#[test]
fn passages_are_limited_to_the_days_a_page_was_changed() {
    let (_root, handle) = open(&files());
    let find = |limit: Value| {
        let mut arguments = json!({"query":"harbour"});
        arguments
            .as_object_mut()
            .unwrap()
            .extend(limit.as_object().unwrap().clone());
        json!({"tool":"find_passages","arguments":arguments})
    };
    let (config, asked) = model(
        vec![
            json!({"retrieve":[
                find(json!({"modified_after":"2001-01-01"})),
                find(json!({"modified_before":"2001-01-01"})),
                find(json!({"modified_after":"2026-02-30"}))]}),
            json!({"reply":"Done"}),
        ],
        |_| {},
    );
    handle
        .assistant_ask(config, question(FfiAssistantScope::Provided), None)
        .unwrap();
    let told = results(&asked.lock().unwrap()[1]);
    assert_eq!(told[0]["result"]["total"], 1, "{}", told[0]);
    assert_eq!(told[1]["result"]["total"], 0, "{}", told[1]);
    assert_eq!(told[2]["error"]["reason"], "bad_argument");
}

#[test]
fn a_batch_can_be_complete_and_hold_an_error() {
    let (_root, handle) = open(&files());
    let (config, asked) = model(
        vec![
            json!({"retrieve":[{"tool":"read_parts","arguments":{"parts":[{"page":"plan"},{"page":"gone"}]}}]}),
            json!({"reply":"One was not found."}),
        ],
        |_| {},
    );
    handle
        .assistant_ask(config, question(FfiAssistantScope::Provided), None)
        .unwrap();
    let told = results(&asked.lock().unwrap()[1]);
    let batch = &told[0]["result"];
    assert_eq!(batch["complete"], true, "{batch}");
    assert!(batch["items"][0]["text"].as_str().unwrap().contains("40"));
    assert_eq!(batch["items"][1]["error"]["code"], "not_found");
}

#[test]
fn what_included_pages_are_told_does_not_depend_on_hidden_ones() {
    let everything: Vec<_> = files().into_iter().chain(hidden()).collect();
    let mut answers = Vec::new();
    for files in [files(), everything] {
        let (_root, handle) = open(&files);
        let (config, asked) = model(
            vec![
                json!({"rows":{"id":"visits","query":"pigeon"},"retrieve":[
                    {"tool":"query_database","arguments":{"database":"Visits","group_by":"State"}},
                    {"tool":"query_database","arguments":{"database":"visits2"}},
                    {"tool":"find_passages","arguments":{"query":"harbour"}},
                    {"tool":"find_passages","arguments":{"query":"harbour","within":["private"]}},
                    {"tool":"outline_page","arguments":{"page":"secret"}},
                    {"tool":"read_parts","arguments":{"parts":[{"page":"plan"},{"page":"secret"},{"page":"Private/Visits/Secret.md"}]}},
                    {"tool":"workspace_map","arguments":{"part":"databases"}},
                    {"tool":"workspace_map","arguments":{"part":"backlinks","page":"plan"}},
                    {"tool":"workspace_map","arguments":{"page":"private"}}]}),
                json!({"reply":"Done"}),
            ],
            |_| {},
        );
        handle
            .assistant_ask(config, question(FfiAssistantScope::Provided), None)
            .unwrap();
        let mut told = Value::Array(results(&asked.lock().unwrap()[1]));
        without_times(&mut told);
        answers.push(told);
    }
    assert_eq!(answers[0], answers[1]);
    // The questions were answered, so equal does not mean empty.
    let told = answers[1].as_array().unwrap();
    assert_eq!(told.len(), 10);
    assert_eq!(told[1]["result"]["records"], 15, "{}", told[1]);
    assert!(told[3].to_string().contains("budget is 40"));
}

#[test]
fn a_retrieved_page_is_no_page_to_edit() {
    let (root, handle) = open(&files());
    let edit = json!({"reply":"Done","edits":[{"page":"plan","append":"unsafe"}]});
    let (config, _) = model(
        vec![
            json!({"retrieve":[{"tool":"read_parts","arguments":{"parts":[{"page":"plan"}]}},
                {"tool":"workspace_map","arguments":{"page":"hub"}}]}),
            edit.clone(),
            edit,
        ],
        |_| {},
    );
    let reply = handle
        .assistant_ask(config, question(FfiAssistantScope::Workspace), None)
        .unwrap();
    assert!(reply.edits.is_empty());
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Hub/Plan.md")).unwrap(),
        PLAN
    );
}
