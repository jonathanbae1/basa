use super::*;

const ROOT: &str = "---\nid: hub\n---\nOld summary: scheduled.\n\n![[Tracker]]\n\n![[Elsewhere]]\n";
const TRACKER: &str = "---\nid: db\nkind: database\ndatabase:\n  properties:\n    - {id: stage, name: Stage, type: text}\n  views: []\n---\n";
const ROW: &str = "---\nid: record\nStage: Scheduled\n---\nReview the proposal.\n";

#[test]
fn a_directory_connection_can_reach_a_note_below_another_directory() {
    let (_root, handle) = vault(&[
        (
            "Folder/Inside/Entry.md",
            "---\nid: nested\n---\nVisible via the folder\n",
        ),
        ("Private.md", "---\nid: private\n---\nOther branch\n"),
    ]);
    let folder = handle
        .page_tree()
        .into_iter()
        .find(|node| node.title == "Folder" && !node.has_file)
        .unwrap();
    let mut q = request("Look up the entry");
    q.scope = FfiAssistantScope::Provided;
    q.page_id = None;
    q.added_page_ids.push(folder.id);
    let (config, asked) = model(
        vec![
            read_calls([
                ("read_page", json!({"page":"nested"})),
                ("read_page", json!({"page":"private"})),
            ]),
            found("nested", "[[Entry]]"),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    assert!(reply.pages_read.iter().any(|p| p.id == "nested"));
    let sent = asked.lock().unwrap();
    assert!(sent[0].to_string().contains("Inside"));
    assert!(!sent[0].to_string().contains("Visible via the folder"));
    assert!(sent[1].to_string().contains("Visible via the folder"));
    assert!(!sent[1].to_string().contains("Other branch"));
}

#[test]
fn connecting_the_open_page_allows_a_reviewed_grandchild_update_not_a_proxy_note() {
    let (root, handle) = vault(&[
        ("Hub.md", ROOT),
        ("Hub/Tracker.md", TRACKER),
        ("Hub/Tracker/면접.md", ROW),
        (
            "Elsewhere.md",
            "---\nid: unrelated\n---\nprivate records OUTSIDE-LINK\n",
        ),
        (
            "Hub Archive/Hidden.md",
            "---\nid: sibling\n---\nprivate records OUTSIDE-SIBLING\n",
        ),
    ]);
    let mut q = request("The appointment took place. Update its stage in the tracker.");
    q.scope = FfiAssistantScope::Provided;
    q.page_id = Some("hub".into());
    q.added_page_ids.push("hub".into());
    let (config, asked) = model(
        vec![
            read_calls([
                ("query_rows", json!({"database":"db","query":"scheduled"})),
                ("find_passages", json!({"query":"private records"})),
            ]),
            read_calls([
                ("read_page", json!({"page":"record"})),
                ("read_page", json!({"page":"unrelated"})),
                ("read_page", json!({"page":"sibling"})),
                ("page_properties", json!({"page":"record"})),
            ]),
            json!({"type":"propose","actions":[{"kind":"properties","page_id":"record","values":{"property:stage":"Held"}}]}),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q.clone(), None).unwrap();
    let sent = asked.lock().unwrap();
    let question = sent[0].to_string();
    assert!(!question.contains("Review the proposal"));
    assert!(!question.contains("unrelated"));
    assert!(sent[1].to_string().contains("면접"));
    assert!(sent[2].to_string().contains("property:stage"));
    assert!(
        !sent
            .iter()
            .any(|turn| turn.to_string().contains("OUTSIDE-"))
    );
    assert!(reply.notices.is_empty(), "{:?}", reply.notices);
    assert_eq!(reply.edits.len(), 1);
    let edit = &reply.edits[0];
    assert_eq!(edit.page_id.as_deref(), Some("record"));
    assert_eq!(edit.state, FfiAssistantEditState::Proposed);
    let file = root.path().join("vault/Hub/Tracker/면접.md");
    assert_eq!(fs::read_to_string(&file).unwrap(), ROW);
    handle.assistant_accept(edit.id.clone()).unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains("Stage: Held"));
    assert_eq!(
        fs::read_to_string(root.path().join("vault/Hub.md")).unwrap(),
        ROOT
    );

    // Same vault and same open page, but the explicit connection was removed.
    q.added_page_ids.clear();
    q.prompt = "Check the record again".into();
    q.request_id = "disconnected".into();
    q.conversation_id = "other-server".into();
    let (config, asked) = model(
        vec![
            read_calls([
                ("read_page", json!({"page":"record"})),
                ("page_properties", json!({"page":"record"})),
                ("find_passages", json!({"query":"proposal"})),
            ]),
            found("hub", "No access."),
        ],
        |_| {},
    );
    let reply = handle.assistant_ask(config, q, None).unwrap();
    let sent = asked.lock().unwrap();
    assert!(!sent.iter().any(|turn| {
        let request = turn.to_string();
        request.contains("Review the proposal") || request.contains("property:stage")
    }));
    assert!(!reply.pages_read.iter().any(|page| page.id == "record"));
}
