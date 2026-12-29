//! One test per `EP-RS-*` row of `spec/EDIT-PROTOCOL.md` that concerns the FFI
//! `PageSession` (the rows of `apply_write` and `diff_docs` are tested in core). Each test opens a
//! temporary vault; an external writer is a second `Vault` on the same folder and state directory
//! writing with the writer name `cli`, as the command-line door does.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use basa_core::ops::{Change, Outcome, Snapshot, WriteOutcome, WriteRequest, revision_of};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};

use super::{PageSession, faults};
use crate::VaultHandle;

static COUNTER: AtomicU32 = AtomicU32::new(0);

const PAGE: &str = "Page.md";

/// A page file of plain paragraphs with a page id, so that a write never has to add one.
fn page(paragraphs: &[&str]) -> String {
    format!("---\nid: pg1\n---\n\n{}\n", paragraphs.join("\n\n"))
}

struct Env {
    root: PathBuf,
    handle: Arc<VaultHandle>,
}

impl Env {
    fn new(files: &[(&str, String)]) -> Env {
        let unique = format!(
            "basa-edit-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(unique);
        fs::create_dir_all(root.join("vault")).unwrap();
        for (path, text) in files {
            let target = root.join("vault").join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, text).unwrap();
        }
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        Env { root, handle }
    }

    fn with_page(paragraphs: &[&str]) -> Env {
        Env::new(&[(PAGE, page(paragraphs))])
    }

    fn vault_dir(&self) -> PathBuf {
        self.root.join("vault")
    }

    fn session(&self) -> Arc<PageSession> {
        self.session_at(PAGE)
    }

    fn session_at(&self, path: &str) -> Arc<PageSession> {
        let id = self
            .handle
            .page_tree()
            .into_iter()
            .find(|node| node.path == path)
            .expect("the page is indexed")
            .id;
        self.handle.open_page(id).unwrap()
    }

    /// A second handle on the same folder and state directory, as a later launch of the app opens it.
    fn reopen(&self) -> Arc<VaultHandle> {
        VaultHandle::open_with(
            self.vault_dir().to_str().unwrap(),
            OpenOptions {
                state_root: Some(self.root.join("state")),
            },
        )
        .unwrap()
    }

    fn bytes(&self, path: &str) -> Vec<u8> {
        fs::read(self.vault_dir().join(path)).unwrap()
    }

    fn text(&self, path: &str) -> String {
        String::from_utf8(self.bytes(path)).unwrap()
    }

    /// The paragraphs of the page file below the frontmatter, however the blank lines fall.
    fn paragraphs(&self) -> Vec<String> {
        let text = self.text(PAGE);
        let body = text.splitn(3, "---\n").nth(2).unwrap_or_default();
        body.split("\n\n")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn revision(&self) -> String {
        revision_of(&self.bytes(PAGE))
    }

    /// An external whole-page write through the vault's own write path, as the CLI door does.
    fn cli_write(&self, base: &str, text: &str) -> WriteOutcome {
        self.cli_write_at(PAGE, base, text)
    }

    fn cli_write_at(&self, path: &str, base: &str, text: &str) -> WriteOutcome {
        let mut vault = Vault::open(
            &self.vault_dir(),
            OpenOptions {
                state_root: Some(self.root.join("state")),
            },
        )
        .unwrap();
        vault.write(WriteRequest {
            path: path.into(),
            base: Some(base.into()),
            change: Change::Replace {
                bytes: text.as_bytes().to_vec(),
            },
            writer: "cli".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        })
    }

    /// A write that bypasses the write path (a program that edits the file directly).
    fn raw_write(&self, text: &str) {
        fs::write(self.vault_dir().join(PAGE), text).unwrap();
    }

    fn copies(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.vault_dir())
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
            .filter(|name| name.contains("(conflict "))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

fn doc_of(paragraphs: &[&str]) -> Value {
    json!({"type": "doc", "content": paragraphs.iter().map(|p| paragraph(p)).collect::<Vec<_>>()})
}

fn write_message(
    page_id: &str,
    request_id: &str,
    base: &str,
    blocks: &[(&str, Value)],
    order: Option<&[&str]>,
) -> String {
    let mut message = json!({
        "type": "write",
        "requestId": request_id,
        "pageId": page_id,
        "baseRevision": base,
        "blocks": blocks.iter().map(|(id, node)| json!({"id": id, "node": node})).collect::<Vec<_>>(),
    });
    if let Some(order) = order {
        message["order"] = json!(order);
    }
    message.to_string()
}

fn parse_all(messages: Vec<String>) -> Vec<Value> {
    messages
        .into_iter()
        .map(|message| serde_json::from_str(&message).unwrap())
        .collect()
}

/// What `load` returned, with the ids it implies.
struct Loaded {
    page_id: String,
    revision: String,
    generation: u64,
    json: Value,
}

impl Loaded {
    fn of(session: &PageSession) -> Loaded {
        let json: Value = serde_json::from_str(&session.load().unwrap()).unwrap();
        Loaded {
            page_id: json["pageId"].as_str().unwrap().to_owned(),
            revision: json["revision"].as_str().unwrap().to_owned(),
            generation: json["generation"].as_u64().unwrap(),
            json,
        }
    }

    fn id(&self, index: usize) -> String {
        format!("b{}-{index}", self.generation)
    }
}

/// One paragraph edit of block `index`, built on `base`.
fn edit(
    session: &PageSession,
    loaded: &Loaded,
    base: &str,
    index: usize,
    text: &str,
) -> Vec<Value> {
    let id = loaded.id(index);
    parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        base,
        &[(&id, paragraph(text))],
        None,
    )))
}

fn assert_rejected(ack: &Value, code: &str, reason: &str) {
    assert_eq!(ack["type"], "ack");
    assert_eq!(ack["ok"], false);
    assert_eq!(ack["outcome"], "rejected");
    assert_eq!(ack["code"], code, "{ack}");
    assert!(
        ack["error"].as_str().unwrap().contains(reason),
        "{reason} not in {ack}"
    );
    assert!(ack.get("revision").is_none());
}

// ---------------------------------------------------------------- load

#[test]
fn e3_rs_01_load_starts_a_generation_and_the_session_is_the_file() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let first = Loaded::of(&session);
    assert_eq!(first.json["type"], "loadPage");
    assert_eq!(first.page_id, session.page_id);
    assert_eq!(first.revision, env.revision());
    assert_eq!(first.json["readOnly"], false);
    assert!(first.json.get("readOnlyReason").is_none());
    assert_eq!(first.json["conflictCopies"], json!([]));
    assert_eq!(first.json["doc"]["content"].as_array().unwrap().len(), 3);

    let second = Loaded::of(&session);
    assert!(
        second.generation > first.generation,
        "every load has a generation no earlier load had"
    );
    // The ids of the new generation are the positional ones; an id of the old one is unknown.
    let stale = edit(&session, &first, &first.revision, 1, "x");
    assert_rejected(&stale[0], "invalid", "unknown_block");
    let fresh = edit(&session, &second, &second.revision, 1, "x");
    assert_eq!(fresh[0]["outcome"], "applied");
}

#[test]
fn e3_rs_01_a_read_only_page_loads_read_only_and_refuses_writes() {
    let env = Env::new(&[(PAGE, "---\nid: [\n---\n\nbody\n".into())]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    assert_eq!(loaded.json["readOnly"], true);
    assert_eq!(loaded.json["readOnlyReason"], "frontmatter_error");
    let ack = edit(&session, &loaded, &loaded.revision, 0, "x");
    assert_eq!(ack.len(), 1);
    assert_rejected(&ack[0], "read_only", "frontmatter_error");
    assert_eq!(env.text(PAGE), "---\nid: [\n---\n\nbody\n");
}

#[test]
fn e3_rs_02_load_abandons_a_pending_patch() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let first = Loaded::of(&session);
    let r1 = env
        .cli_write(&first.revision, &page(&["one", "TWO"]))
        .revision
        .unwrap();
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["toRevision"], r1);

    let second = Loaded::of(&session);
    assert_eq!(second.revision, r1);
    // The reply of the abandoned patch is unmatched: the session stays the new load.
    session.patch_result(r1.clone(), true);
    let again = edit(&session, &second, &r1, 0, "ONE");
    assert_eq!(again[0]["outcome"], "applied");
    assert_eq!(env.text(PAGE), page(&["ONE", "TWO"]));
}

#[test]
fn e3_rs_03_load_leaves_conflicted_and_lists_the_copy() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "agent"]));
    let acks = edit(&session, &loaded, &loaded.revision, 1, "mine");
    assert_eq!(acks[0]["outcome"], "conflict");
    let copy = acks[0]["conflict"]["file"].as_str().unwrap().to_owned();

    let reloaded = Loaded::of(&session);
    assert_eq!(reloaded.json["conflictCopies"], json!([copy]));
    assert_eq!(reloaded.revision, env.revision());
    let ack = edit(&session, &reloaded, &reloaded.revision, 0, "after");
    assert_eq!(ack[0]["outcome"], "applied", "{}", ack[0]);
    assert_eq!(env.copies(), vec![copy], "the copy stays on disk");
}

#[test]
fn external_conflict_copy_changes_are_reported_without_reloading_the_page() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    assert!(session.external_change().is_none());
    let copy = "Page (conflict cli 2026-01-02 030405).md";
    fs::write(env.vault_dir().join(copy), page(&["agent"])).unwrap();
    let message: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(message, json!({"type": "conflictCopies", "copies": [copy]}));
    assert!(session.external_change().is_none());
    fs::remove_file(env.vault_dir().join(copy)).unwrap();
    let message: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(message, json!({"type": "conflictCopies", "copies": []}));
    assert_eq!(env.revision(), loaded.revision);
}

// ---------------------------------------------------------------- write

#[test]
fn e3_rs_04_applied_advances_the_session() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let first = edit(&session, &loaded, &loaded.revision, 1, "TWO");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["type"], "ack");
    assert_eq!(first[0]["requestId"], "w1");
    assert_eq!(first[0]["ok"], true);
    assert_eq!(first[0]["outcome"], "applied");
    assert_eq!(first[0]["revision"], env.revision());
    assert_eq!(env.text(PAGE), page(&["one", "TWO", "three"]));

    // The next write is built on the acknowledged revision and on the session's tree.
    let second = edit(
        &session,
        &loaded,
        first[0]["revision"].as_str().unwrap(),
        2,
        "THREE",
    );
    assert_eq!(second[0]["outcome"], "applied");
    assert_eq!(env.text(PAGE), page(&["one", "TWO", "THREE"]));
    assert!(env.copies().is_empty());
}

#[test]
fn e3_rs_04_insert_delete_and_reorder_reach_the_file() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let new_id = format!("b{}-3", loaded.generation);
    let (a, b, c) = (loaded.id(0), loaded.id(1), loaded.id(2));
    // Split "two": a new block after it, and "one" removed.
    let ack = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[(&new_id, paragraph("two b"))],
        Some(&[&b, &new_id, &c]),
    )));
    assert_eq!(ack[0]["outcome"], "applied", "{}", ack[0]);
    assert!(!env.text(PAGE).contains("one"));
    assert_eq!(env.paragraphs(), ["two", "two b", "three"]);
    let _ = a;
}

#[test]
fn e3_rs_06_a_write_that_changes_nothing_is_applied_at_the_same_revision() {
    let env = Env::with_page(&["one"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let before = env.bytes(PAGE);
    let ack = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[],
        None,
    )));
    assert_eq!(ack[0]["outcome"], "applied");
    assert_eq!(ack[0]["revision"], loaded.revision);
    assert_eq!(env.bytes(PAGE), before);
}

#[test]
fn e3_rs_07_merged_acks_the_retained_incoming_then_patches_to_the_file() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["one", "two", "AGENT"]))
        .revision
        .unwrap();

    let messages = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(messages.len(), 2);
    let (ack, patch) = (&messages[0], &messages[1]);
    assert_eq!(ack["ok"], true);
    assert_eq!(ack["outcome"], "merged");
    let incoming = revision_of(page(&["ONE", "two", "three"]).as_bytes());
    assert_eq!(
        ack["revision"], incoming,
        "the ack names the incoming version"
    );
    assert_ne!(ack["revision"], env.revision());
    assert_eq!(env.text(PAGE), page(&["ONE", "two", "AGENT"]));

    assert_eq!(patch["type"], "patch");
    assert_eq!(patch["pageId"], loaded.page_id);
    assert_eq!(patch["fromRevision"], incoming);
    assert_eq!(patch["toRevision"], env.revision());
    assert_ne!(patch["toRevision"], r1);
    assert_eq!(
        patch["ops"],
        json!([{"op": "replace", "id": loaded.id(2), "node": paragraph("AGENT")}])
    );
    assert!(patch.get("docAttrs").is_none());

    // The retained incoming version is a base a later write can use.
    let to = patch["toRevision"].as_str().unwrap().to_owned();
    session.patch_result(to.clone(), true);
    let next = edit(&session, &loaded, &to, 1, "TWO");
    assert_eq!(next[0]["outcome"], "applied");
    assert_eq!(env.text(PAGE), page(&["ONE", "TWO", "AGENT"]));
}

#[test]
fn korean_composition_boundary_only_patches_the_independent_agent_edit() {
    let initial = [
        "Heading",
        "First paragraph",
        "Adjacent paragraph",
        "Fourth",
        "Fifth",
    ];
    let env = Env::with_page(&initial);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let mut agent = initial;
    agent[4] = "Agent's fifth paragraph";
    let halfway = edit(
        &session,
        &loaded,
        &loaded.revision,
        1,
        "First paragraph한국",
    );
    let halfway = halfway[0]["revision"].as_str().unwrap();
    agent[1] = "First paragraph한국";
    assert_eq!(
        env.cli_write(halfway, &page(&agent)).outcome,
        Outcome::Applied
    );
    let refused: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    session.patch_result(refused["toRevision"].as_str().unwrap().into(), false);

    // Space ends the first composition. It is still in the editor's block, but trailing
    // spaces are not in its Markdown representation, so the agent did not delete it.
    let merged = edit(&session, &loaded, halfway, 1, "First paragraph한국어 ");
    assert_eq!(merged[0]["outcome"], "merged");
    let mut retained = initial;
    retained[1] = "First paragraph한국어";
    assert_eq!(
        merged[0]["revision"],
        revision_of(page(&retained).as_bytes())
    );
    let expected = json!([
        {"op": "replace", "id": loaded.id(4), "node": paragraph(agent[4])}
    ]);
    assert_eq!(merged[1]["ops"], expected);

    let to = merged[1]["toRevision"].as_str().unwrap();
    session.patch_result(to.into(), true);
    assert!(session.external_change().is_none());

    // Another external edit before the next keystroke still sees the file as its base:
    // the live space was not mistaken for a change in the first patch's acknowledged tree.
    agent[1] = "First paragraph한국어";
    agent[4] = "Agent's next fifth paragraph";
    assert_eq!(env.cli_write(to, &page(&agent)).outcome, Outcome::Applied);
    let next_patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(next_patch["fromRevision"], to);
    assert_eq!(
        next_patch["ops"],
        json!([
            {"op": "replace", "id": loaded.id(4), "node": paragraph(agent[4])}
        ])
    );
    let to = next_patch["toRevision"].as_str().unwrap();
    session.patch_result(to.into(), true);
    let finished = edit(
        &session,
        &loaded,
        to,
        1,
        "First paragraph한국어 입력을 시험합니다",
    );
    assert_eq!(finished[0]["outcome"], "applied");
    agent[1] = "First paragraph한국어 입력을 시험합니다";
    assert_eq!(env.text(PAGE), page(&agent));
}

#[test]
fn korean_composition_boundary_preserves_real_changes_to_the_active_block() {
    let env = Env::with_page(&["First paragraph", "Adjacent paragraph", "Fifth"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let halfway = edit(
        &session,
        &loaded,
        &loaded.revision,
        0,
        "First paragraph한국어 ",
    );
    assert_eq!(halfway[0]["outcome"], "applied");
    let revision = halfway[0]["revision"].as_str().unwrap();

    // A real metadata change on the active paragraph is not a normalization-only difference.
    let agent = page(&[
        "First paragraph한국어 ^anchor",
        "Adjacent paragraph",
        "Agent's fifth paragraph",
    ]);
    assert_eq!(env.cli_write(revision, &agent).outcome, Outcome::Applied);
    let first = json!({
        "type": "paragraph", "attrs": {"blockId": "anchor"},
        "content": [{"type": "text", "text": "First paragraph한국어"}]
    });
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["fromRevision"], revision);
    assert_eq!(
        patch["ops"],
        json!([
            {"op": "replace", "id": loaded.id(0), "node": first},
            {"op": "replace", "id": loaded.id(2), "node": paragraph("Agent's fifth paragraph")}
        ])
    );
    let to = patch["toRevision"].as_str().unwrap();
    session.patch_result(to.into(), true);
    let continued = edit(&session, &loaded, to, 1, "Adjacent paragraph, edited");
    assert_eq!(continued[0]["outcome"], "applied");
    assert_eq!(
        env.text(PAGE),
        agent.replace("Adjacent paragraph", "Adjacent paragraph, edited")
    );
}

#[test]
fn e3_rs_08_merged_with_nothing_to_patch_sends_an_empty_patch() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    // The agent made the very change the editor makes.
    env.cli_write(&loaded.revision, &page(&["ONE", "two"]));
    let messages = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0]["outcome"], "merged");
    let patch = &messages[1];
    assert_eq!(patch["type"], "patch");
    assert_eq!(patch["ops"], json!([]));
    assert_eq!(patch["fromRevision"], messages[0]["revision"]);
    assert_eq!(patch["toRevision"], env.revision());
}

#[test]
fn e3_rs_09_merged_but_retain_fails_acks_io_and_keeps_the_session() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "two", "AGENT"]));
    faults::RETAIN.with(|flag| flag.set(true));
    let messages = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    faults::RETAIN.with(|flag| flag.set(false));
    assert_eq!(messages.len(), 1);
    assert_rejected(&messages[0], "io", "retained");
    // The file holds the merge; the session is unchanged, so the file is an external change.
    assert_eq!(env.text(PAGE), page(&["ONE", "two", "AGENT"]));
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["fromRevision"], loaded.revision);
    assert_eq!(patch["toRevision"], env.revision());
}

#[test]
fn e3_rs_10_merged_but_the_result_cannot_be_read_asks_for_a_reload() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "two", "AGENT"]));
    faults::READ_MERGED.with(|flag| flag.set(true));
    let messages = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    faults::READ_MERGED.with(|flag| flag.set(false));
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["outcome"], "merged");
    assert_eq!(
        messages[1],
        json!({"type": "reload", "reason": "unreadable"})
    );
    // The session is the incoming version and nothing is pending: the file differs from it.
    let incoming = revision_of(page(&["ONE", "two", "three"]).as_bytes());
    assert_eq!(messages[0]["revision"], incoming);
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["fromRevision"], incoming);
}

#[test]
fn e3_rs_11_conflict_keeps_the_acknowledged_state_and_records_the_copy() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let agent = page(&["one", "AGENT"]);
    env.cli_write(&loaded.revision, &agent);
    let acks = edit(&session, &loaded, &loaded.revision, 1, "mine");
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0]["ok"], false);
    assert_eq!(acks[0]["outcome"], "conflict");
    assert!(acks[0].get("revision").is_none());
    let copy = acks[0]["conflict"]["file"].as_str().unwrap();
    assert_eq!(env.copies(), vec![copy.to_owned()]);
    assert_eq!(env.text(PAGE), agent, "the page file is untouched");
    assert_eq!(env.text(copy), page(&["one", "mine"]));
}

#[test]
fn e3_rs_12_a_vault_rejection_leaves_the_session_unchanged() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    // The page became read-only under the editor: the vault refuses before the commit point.
    let broken = "---\nid: [\n---\n\nbody\n";
    env.raw_write(broken);
    let acks = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(acks.len(), 1);
    assert_rejected(&acks[0], "read_only", "read-only");
    assert_eq!(env.text(PAGE), broken);

    // The file is back: the same session writes on its unchanged revision.
    env.raw_write(&page(&["one", "two"]));
    let again = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(again[0]["outcome"], "applied", "{}", again[0]);
}

#[test]
fn e3_rs_13_the_session_refuses_before_the_vault() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let before = env.bytes(PAGE);
    let (a, b) = (loaded.id(0), loaded.id(1));
    let send = |text: String| parse_all(session.write(text));

    let bad = send("not json".into());
    assert_rejected(&bad[0], "invalid", "bad_message");
    let missing = send(json!({"type": "write", "requestId": "w9"}).to_string());
    assert_rejected(&missing[0], "invalid", "bad_message");
    assert_eq!(missing[0]["requestId"], "w9");

    let wrong_page = send(write_message("other", "w1", &loaded.revision, &[], None));
    assert_rejected(&wrong_page[0], "invalid", "wrong_page");
    let mismatch = send(write_message(
        &loaded.page_id,
        "w1",
        &"0".repeat(64),
        &[],
        None,
    ));
    assert_rejected(&mismatch[0], "invalid", "base_mismatch");
    let unknown = send(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[("b99-9", paragraph("x"))],
        None,
    ));
    assert_rejected(&unknown[0], "invalid", "unknown_block");
    let missing_from_order = send(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[(&a, paragraph("x"))],
        Some(&[&b]),
    ));
    assert_rejected(&missing_from_order[0], "bad_order", "bad_order");
    let duplicate = send(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[],
        Some(&[&a, &a]),
    ));
    assert_rejected(&duplicate[0], "invalid", "duplicate_id");

    assert_eq!(env.bytes(PAGE), before, "no file was touched");
    assert!(env.copies().is_empty());
    let ok = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(ok[0]["outcome"], "applied", "the session is unchanged");
}

#[test]
fn e3_rs_13_a_tree_that_does_not_read_back_is_refused_as_block_sequence() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let before = env.bytes(PAGE);
    // Two new checklists side by side are written as one list (a checklist has no other marker),
    // so the text reads back with one block fewer.
    let (a, b) = (loaded.id(0), loaded.id(1));
    let (x, y) = (
        format!("b{}-5", loaded.generation),
        format!("b{}-6", loaded.generation),
    );
    let list = |text: &str| {
        json!({"type": "taskList", "attrs": {"checklist": true}, "content": [{"type": "taskItem",
            "attrs": {"checked": false}, "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": text}]}]}]})
    };
    let acks = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[(&x, list("x")), (&y, list("y"))],
        Some(&[&a, &x, &y, &b]),
    )));
    assert_rejected(&acks[0], "invalid", "block_sequence");
    assert_eq!(env.bytes(PAGE), before);

    // The refused tree was kept aside, so the reader can leave; restoring it is refused the same
    // way and keeps it, and discarding removes it.
    assert_eq!(acks[0]["keptAside"], true, "{}", acks[0]);
    assert_eq!(acks[0]["keptAsideUpdated"], true, "{}", acks[0]);
    // The editor sends its unchanged state again: already kept, so the leave may complete.
    let again = parse_all(session.write(write_message(
        &loaded.page_id,
        "w2",
        &loaded.revision,
        &[(&x, list("x")), (&y, list("y"))],
        Some(&[&a, &x, &y, &b]),
    )));
    assert_eq!(again[0]["keptAsideUpdated"], false, "{}", again[0]);
    let later = env.reopen().open_page(loaded.page_id.clone()).unwrap();
    Loaded::of(&later);
    assert!(later.kept_aside().is_some());
    let restore = later.restore_kept_aside().unwrap_err().to_string();
    assert!(restore.contains("block_sequence"), "{restore}");
    assert!(later.kept_aside().is_some());
    later.discard_kept_aside().unwrap();
    assert_eq!(later.kept_aside(), None);
    assert_eq!(env.bytes(PAGE), before);
}

#[test]
fn a_refused_write_is_kept_aside_and_restored_into_the_page() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    // The vault refuses the write while the page cannot be read.
    env.raw_write("---\nid: [\n---\n\nbody\n");
    let acks = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_rejected(&acks[0], "read_only", "read-only");
    assert_eq!(acks[0]["keptAside"], true, "{}", acks[0]);
    // The file is back and someone else changed the second paragraph since.
    env.raw_write(&page(&["one", "two"]));
    assert_eq!(
        env.cli_write(&loaded.revision, &page(&["one", "TWO"]))
            .outcome,
        Outcome::Applied
    );

    let later = env.reopen().open_page(loaded.page_id.clone()).unwrap();
    Loaded::of(&later);
    assert!(later.kept_aside().is_some());
    let reloaded: Value = serde_json::from_str(&later.restore_kept_aside().unwrap()).unwrap();
    assert_eq!(reloaded["type"], "loadPage");
    assert_eq!(
        env.paragraphs(),
        ["ONE", "TWO"],
        "merged with the later change"
    );
    assert_eq!(later.kept_aside(), None);
}

#[test]
fn kept_aside_restore_and_discard_refuse_a_changed_draft() {
    let env = Env::with_page(&["one", "two"]);
    let first = env.session();
    let loaded_first = Loaded::of(&first);
    env.raw_write("---\nid: [\n---\n\nbody\n");
    let acks = edit(&first, &loaded_first, &loaded_first.revision, 0, "ONE");
    assert_rejected(&acks[0], "read_only", "read-only");
    let t1 = acks[0]["keptAsideAt"]
        .as_i64()
        .expect("the ack names the kept draft");
    let d1 = acks[0]["keptAsideDigest"]
        .as_str()
        .expect("the ack names the draft digest")
        .to_owned();
    assert_eq!(first.kept_aside(), Some(t1));

    env.raw_write(&page(&["one", "two"]));
    let second = env.session();
    let loaded_second = Loaded::of(&second);
    std::thread::sleep(std::time::Duration::from_millis(2));
    env.raw_write("---\nid: [\n---\n\nbody\n");
    let again = edit(&second, &loaded_second, &loaded_second.revision, 0, "TWO");
    assert_rejected(&again[0], "read_only", "read-only");
    let t2 = again[0]["keptAsideAt"]
        .as_i64()
        .expect("the ack names the kept draft");
    let d2 = again[0]["keptAsideDigest"]
        .as_str()
        .expect("the ack names the draft digest")
        .to_owned();
    assert!(t2 > t1, "the second draft has its own identity");

    let err = second
        .restore_kept_aside_at(t1, d1.clone())
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed"), "{err}");
    let err = second
        .discard_kept_aside_at(t1, d1.clone())
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed"), "{err}");
    assert_eq!(
        second.kept_aside(),
        Some(t2),
        "the newer draft is still there"
    );

    env.raw_write(&page(&["one", "two"]));
    let reloaded: Value =
        serde_json::from_str(&second.restore_kept_aside_at(t2, d2).unwrap()).unwrap();
    assert_eq!(reloaded["type"], "loadPage");
    assert_eq!(env.paragraphs(), ["TWO", "two"]);
    assert_eq!(second.kept_aside(), Some(t1), "the older draft stays");

    second.discard_kept_aside_at(t1, d1.clone()).unwrap();
    assert_eq!(second.kept_aside(), None);
    assert!(second.discard_kept_aside_at(t1, d1).is_err());
}

#[test]
fn kept_aside_identity_changes_when_the_session_replaces_its_record() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.raw_write("---\nid: [\n---\n\nbody\n");
    let first = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_rejected(&first[0], "read_only", "read-only");
    let at1 = first[0]["keptAsideAt"]
        .as_i64()
        .expect("the ack names the kept draft");
    let d1 = first[0]["keptAsideDigest"]
        .as_str()
        .expect("the ack names the draft digest")
        .to_owned();

    let second = edit(&session, &loaded, &loaded.revision, 0, "TWO");
    assert_rejected(&second[0], "read_only", "read-only");
    let at2 = second[0]["keptAsideAt"]
        .as_i64()
        .expect("the ack names the kept draft");
    let d2 = second[0]["keptAsideDigest"]
        .as_str()
        .expect("the ack names the draft digest")
        .to_owned();
    assert_eq!(at1, at2, "the session's file keeps its timestamp");
    assert_ne!(d1, d2, "the replaced document has a new digest");
    let draft = session.kept_aside_draft().expect("a draft is kept");
    assert_eq!((draft.saved_at, draft.digest.as_str()), (at2, d2.as_str()));

    let err = session
        .discard_kept_aside_at(at1, d1.clone())
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed"), "{err}");
    let err = session
        .restore_kept_aside_at(at1, d1)
        .unwrap_err()
        .to_string();
    assert!(err.contains("changed"), "{err}");
    assert_eq!(session.kept_aside(), Some(at2));

    env.raw_write(&page(&["one", "two"]));
    let _: Value = serde_json::from_str(&session.restore_kept_aside_at(at2, d2).unwrap()).unwrap();
    assert_eq!(env.paragraphs(), ["TWO", "two"]);
    assert_eq!(session.kept_aside(), None);
}

#[test]
fn a_saved_write_removes_what_its_session_kept_aside() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.raw_write("---\nid: [\n---\n\nbody\n");
    assert_eq!(
        edit(&session, &loaded, &loaded.revision, 0, "ONE")[0]["keptAside"],
        true
    );
    env.raw_write(&page(&["one", "two"]));
    assert_eq!(
        edit(&session, &loaded, &loaded.revision, 0, "ONE")[0]["outcome"],
        "applied"
    );
    assert_eq!(session.kept_aside(), None);
}

#[test]
fn e3_rs_14_a_conflicted_session_refuses_every_write() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "AGENT"]));
    let conflicted = edit(&session, &loaded, &loaded.revision, 1, "mine");
    assert_eq!(conflicted[0]["outcome"], "conflict");
    let file = env.text(PAGE);
    let copies = env.copies();

    let late = edit(&session, &loaded, &loaded.revision, 0, "late");
    assert_rejected(&late[0], "invalid", "conflicted");
    assert_eq!(env.text(PAGE), file);
    assert_eq!(env.copies(), copies, "the vault was not called");
}

#[test]
fn e3_rs_16_a_write_on_the_pending_revision_confirms_the_patch() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "AGENT", "three"]));
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    let to = patch["toRevision"].as_str().unwrap().to_owned();
    // The editor applied the patch and its next write overtook the reply.
    let acks = edit(&session, &loaded, &to, 2, "THREE");
    assert_eq!(acks[0]["outcome"], "applied", "{}", acks[0]);
    assert_eq!(env.text(PAGE), page(&["one", "AGENT", "THREE"]));
    // The late reply is unmatched.
    session.patch_result(to, true);
    assert!(session.external_change().is_none());
}

#[test]
fn e3_rs_wr_01_calls_on_one_session_are_serialised() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let results: Vec<Vec<Value>> = std::thread::scope(|scope| {
        let handles: Vec<_> = [1usize, 2]
            .into_iter()
            .map(|index| {
                let (session, loaded) = (&session, &loaded);
                scope.spawn(move || edit(session, loaded, &loaded.revision, index, "X"))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let applied = results
        .iter()
        .filter(|r| r[0]["outcome"] == "applied")
        .count();
    assert_eq!(applied, 1, "{results:?}");
    let other = results
        .iter()
        .find(|r| r[0]["outcome"] != "applied")
        .unwrap();
    assert_rejected(&other[0], "invalid", "base_mismatch");
}

// ---------------------------------------------------------------- external_change

#[test]
fn e3_rs_18_an_own_change_is_ignored() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    assert!(
        session.external_change().is_none(),
        "nothing changed since the load"
    );
    let acks = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(acks[0]["outcome"], "applied");
    assert!(
        session.external_change().is_none(),
        "the write is the session's own"
    );
    // A conflict copy changes the copy list, but does not trigger a page patch.
    fs::write(
        env.vault_dir()
            .join("Page (conflict cli 2026-01-01 000000).md"),
        "x",
    )
    .unwrap();
    let notification: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(notification["type"], "conflictCopies");
    assert_eq!(
        notification["copies"],
        json!(["Page (conflict cli 2026-01-01 000000).md"])
    );
    assert!(session.external_change().is_none());
}

#[test]
fn e3_rs_19_a_conflicted_session_computes_nothing() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "AGENT"]));
    let conflicted = edit(&session, &loaded, &loaded.revision, 1, "mine");
    assert_eq!(conflicted[0]["outcome"], "conflict");
    // Own (nothing moved since) and external (the file moves again) are both None.
    assert!(session.external_change().is_none());
    env.cli_write(&env.revision(), &page(&["one", "AGENT 2"]));
    assert!(session.external_change().is_none());
}

#[test]
fn e3_rs_21_the_event_of_a_merged_write_is_ignored() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "two", "AGENT"]));
    let messages = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(messages[1]["type"], "patch");
    assert!(
        session.external_change().is_none(),
        "the file is at the pending patch's toRevision"
    );
}

#[test]
fn e3_rs_22_an_external_change_becomes_a_pending_patch() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["one", "TWO", "three", "four"]))
        .revision
        .unwrap();
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["type"], "patch");
    assert_eq!(patch["pageId"], loaded.page_id);
    assert_eq!(patch["fromRevision"], loaded.revision);
    assert_eq!(patch["toRevision"], r1);
    assert_eq!(
        patch["ops"],
        json!([
            {"op": "replace", "id": loaded.id(1), "node": paragraph("TWO")},
            {"op": "insert", "id": format!("h{}-0", loaded.generation), "after": loaded.id(2), "node": paragraph("four")},
        ])
    );
    assert!(patch.get("docAttrs").is_none());
}

#[test]
fn e3_rs_22_a_change_outside_the_blocks_still_sends_a_revision_only_patch() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(
            &loaded.revision,
            "---\nid: pg1\nicon: \"x\"\n---\n\none\n\ntwo\n",
        )
        .revision
        .unwrap();
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["ops"], json!([]));
    assert_eq!(patch["fromRevision"], loaded.revision);
    assert_eq!(patch["toRevision"], r1);
}

#[test]
fn e3_rs_22_changed_definitions_travel_as_the_complete_doc_attributes() {
    let before = "---\nid: pg1\n---\n\nSee here.\n\n[a]: https://one.example\n";
    let after = "---\nid: pg1\n---\n\nSee here.\n\n[a]: https://two.example\n";
    let env = Env::new(&[(PAGE, before.into())]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let old_attrs = loaded.json["doc"]["attrs"].clone();
    assert!(old_attrs.get("definitions").is_some(), "{old_attrs}");
    env.cli_write(&loaded.revision, after);
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(patch["ops"], json!([]));
    let attrs = &patch["docAttrs"];
    assert_ne!(attrs, &old_attrs);
    assert!(attrs.to_string().contains("two.example"), "{attrs}");
}

#[test]
fn e3_rs_23_a_second_change_waits_for_the_first_patch_to_be_answered() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["ONE", "two"]))
        .revision
        .unwrap();
    assert!(session.external_change().is_some());
    let r2 = env.cli_write(&r1, &page(&["ONE", "TWO"])).revision.unwrap();
    assert!(
        session.external_change().is_none(),
        "a patch is already out"
    );
    session.patch_result(r1.clone(), true);
    let second: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(second["fromRevision"], r1);
    assert_eq!(second["toRevision"], r2);
    assert_eq!(second["ops"][0]["id"], loaded.id(1));
}

#[test]
fn e3_rs_25_an_unreadable_change_asks_for_a_reload_and_changes_nothing() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.raw_write("---\nid: [\n---\n\nbody\n");
    let message: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(message["type"], "reload");
    assert_eq!(message["reason"], "read_only_changed");
    // The session did not change: the same message comes again, and a load starts over.
    let again: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(again, message);
    let reloaded = Loaded::of(&session);
    assert_eq!(reloaded.json["readOnly"], true);
    assert!(reloaded.generation > loaded.generation);
}

#[test]
fn e3_rs_26_a_reload_is_held_while_a_patch_is_pending_or_the_page_is_conflicted() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["ONE", "two"]));
    assert!(session.external_change().is_some());
    env.raw_write("---\nid: [\n---\n\nbody\n");
    assert!(session.external_change().is_none(), "patch-pending");

    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "AGENT"]));
    assert_eq!(
        edit(&session, &loaded, &loaded.revision, 1, "mine")[0]["outcome"],
        "conflict"
    );
    env.raw_write("---\nid: [\n---\n\nbody\n");
    assert!(session.external_change().is_none(), "conflicted");
}

#[test]
fn e3_rs_27_an_absent_page_file_changes_nothing() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    fs::remove_file(env.vault_dir().join(PAGE)).unwrap();
    assert!(session.external_change().is_none());
    // The next write conflicts as deleted and keeps the editor's version in a copy.
    let acks = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(acks[0]["outcome"], "conflict", "{}", acks[0]);
    assert_eq!(env.copies().len(), 1);
}

// ---------------------------------------------------------------- patch_result

#[test]
fn e3_rs_28_a_late_patch_reply_is_ignored() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    session.patch_result("nothing".into(), true);
    session.patch_result("nothing".into(), false);
    assert!(session.external_change().is_none());
    let acks = edit(&session, &loaded, &loaded.revision, 0, "ONE");
    assert_eq!(acks[0]["outcome"], "applied");
}

#[test]
fn e3_rs_29_an_applied_patch_becomes_the_session() {
    let env = Env::with_page(&["one", "two", "three"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["one", "two", "three", "four"]))
        .revision
        .unwrap();
    let patch: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    let inserted = patch["ops"][0]["id"].as_str().unwrap().to_owned();
    session.patch_result(r1.clone(), true);
    assert!(
        session.external_change().is_none(),
        "idle at the file's revision"
    );
    // The session knows the minted id: a write may move the inserted block.
    let (a, b, c) = (loaded.id(0), loaded.id(1), loaded.id(2));
    let acks = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &r1,
        &[],
        Some(&[&inserted, &a, &b, &c]),
    )));
    assert_eq!(acks[0]["outcome"], "applied", "{}", acks[0]);
    assert_eq!(env.paragraphs(), ["four", "one", "two", "three"]);
}

#[test]
fn e3_rs_30_a_refused_patch_is_dropped() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["ONE", "two"]))
        .revision
        .unwrap();
    let first: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    session.patch_result(r1.clone(), false);
    // The session is unchanged: the same change is offered again from the same base.
    let second: Value = serde_json::from_str(&session.external_change().unwrap()).unwrap();
    assert_eq!(second["fromRevision"], loaded.revision);
    assert_eq!(second["toRevision"], first["toRevision"]);
    assert_eq!(second["ops"], first["ops"]);
}

#[test]
fn e3_rs_31_a_reply_for_another_patch_is_ignored() {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let r1 = env
        .cli_write(&loaded.revision, &page(&["ONE", "two"]))
        .revision
        .unwrap();
    assert!(session.external_change().is_some());
    session.patch_result("another".into(), true);
    assert!(
        session.external_change().is_none(),
        "the patch is still pending"
    );
    session.patch_result(r1, true);
    assert!(session.external_change().is_none());
}

// ---------------------------------------------------------------- conflict copy

/// A conflicted session: the agent changed paragraph 2 under the editor's edit of the same one.
fn conflicted() -> (Env, Arc<PageSession>, Loaded, String) {
    let env = Env::with_page(&["one", "two"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    env.cli_write(&loaded.revision, &page(&["one", "AGENT"]));
    let acks = edit(&session, &loaded, &loaded.revision, 1, "mine");
    assert_eq!(acks[0]["outcome"], "conflict");
    let copy = acks[0]["conflict"]["file"].as_str().unwrap().to_owned();
    (env, session, loaded, copy)
}

#[test]
fn e3_rs_32_refresh_and_35_keep_mine_refuse_without_a_conflict() {
    let env = Env::with_page(&["one"]);
    let session = env.session();
    let _ = Loaded::of(&session);
    let doc = doc_of(&["one"]).to_string();
    let refresh =
        session.refresh_conflict_copy("Page (conflict cli 2026-01-01 000000).md".into(), doc);
    assert!(
        matches!(&refresh, Err(crate::VaultError::WriteRefused { message }) if message.starts_with("not conflicted")),
        "{refresh:?}"
    );
    let keep = session.keep_mine("Page (conflict cli 2026-01-01 000000).md".into());
    assert!(
        matches!(&keep, Err(crate::VaultError::WriteRefused { message }) if message.starts_with("not conflicted")),
        "{keep:?}"
    );
}

#[test]
fn e3_rs_33_refresh_rewrites_the_copy_from_the_whole_current_doc() {
    let (env, session, _loaded, copy) = conflicted();
    assert_eq!(env.text(&copy), page(&["one", "mine"]));
    // The editor typed more after the conflicted write: the whole doc has three paragraphs.
    session
        .refresh_conflict_copy(
            copy.clone(),
            doc_of(&["one", "mine", "and later"]).to_string(),
        )
        .unwrap();
    assert_eq!(env.text(&copy), page(&["one", "mine", "and later"]));
    assert_eq!(env.copies(), vec![copy]);
    assert_eq!(
        env.text(PAGE),
        page(&["one", "AGENT"]),
        "the page is not touched"
    );
}

#[test]
fn e3_rs_34_a_failed_copy_rewrite_leaves_the_copy_as_written() {
    let (env, session, loaded, copy) = conflicted();
    let written = env.text(&copy);
    let doc = doc_of(&["one", "mine"]).to_string();
    assert!(
        session
            .refresh_conflict_copy(
                "Other (conflict cli 2026-01-01 000000).md".into(),
                doc.clone()
            )
            .is_err()
    );
    assert!(
        session
            .refresh_conflict_copy(copy.clone(), "not json".into())
            .is_err()
    );
    assert!(
        session
            .refresh_conflict_copy(copy.clone(), json!({"type": "paragraph"}).to_string())
            .is_err()
    );
    assert_eq!(env.text(&copy), written);
    // Still conflicted: writes are refused, and a later refresh works.
    let late = edit(&session, &loaded, &loaded.revision, 0, "x");
    assert_rejected(&late[0], "invalid", "conflicted");
    session.refresh_conflict_copy(copy.clone(), doc).unwrap();
}

#[test]
fn e3_rs_36_keep_mine_writes_the_copy_and_reloads() {
    let (env, session, loaded, copy) = conflicted();
    session
        .refresh_conflict_copy(
            copy.clone(),
            doc_of(&["one", "mine", "and later"]).to_string(),
        )
        .unwrap();
    let message: Value = serde_json::from_str(&session.keep_mine(copy.clone()).unwrap()).unwrap();
    assert_eq!(message["type"], "loadPage");
    assert_eq!(message["revision"], env.revision());
    assert_eq!(message["doc"]["content"].as_array().unwrap().len(), 3);
    assert_eq!(message["conflictCopies"], json!([]));
    assert!(message["generation"].as_u64().unwrap() > loaded.generation);
    assert_eq!(env.text(PAGE), page(&["one", "mine", "and later"]));
    assert!(env.copies().is_empty(), "the copy is cleared");

    // Idle again, on the new generation.
    let next = Loaded {
        page_id: loaded.page_id.clone(),
        revision: env.revision(),
        generation: message["generation"].as_u64().unwrap(),
        json: message,
    };
    let acks = edit(&session, &next, &next.revision, 0, "ONE");
    assert_eq!(acks[0]["outcome"], "applied", "{}", acks[0]);
}

#[test]
fn e3_rs_37_keep_mine_that_conflicts_again_stays_conflicted() {
    let (env, session, loaded, copy) = conflicted();
    session
        .refresh_conflict_copy(copy.clone(), doc_of(&["one", "mine"]).to_string())
        .unwrap();
    // The file moves between the read of its revision and the write.
    let root = env.vault_dir();
    let state = env.root.join("state");
    let current = env.revision();
    faults::BEFORE_KEEP_MINE_WRITE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let mut vault = Vault::open(
                &root,
                OpenOptions {
                    state_root: Some(state),
                },
            )
            .unwrap();
            let outcome = vault.write(WriteRequest {
                path: PAGE.into(),
                base: Some(current),
                change: Change::Replace {
                    bytes: page(&["one", "AGENT AGAIN"]).into_bytes(),
                },
                writer: "cli".into(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            assert_eq!(outcome.outcome, Outcome::Applied);
        }));
    });
    let error = session.keep_mine(copy.clone()).unwrap_err();
    let crate::VaultError::WriteRefused { message } = &error else {
        panic!("{error:?}");
    };
    assert!(message.starts_with("conflict: "), "{message}");
    let new_copy = message.trim_start_matches("conflict: ").to_owned();
    assert_ne!(new_copy, copy);
    assert_eq!(
        env.copies().len(),
        2,
        "the old copy stays beside the new one"
    );
    assert_eq!(env.text(PAGE), page(&["one", "AGENT AGAIN"]));
    // Stays conflicted on the new copy; a second keep mine on it succeeds.
    let late = edit(&session, &loaded, &loaded.revision, 0, "x");
    assert_rejected(&late[0], "invalid", "conflicted");
    assert!(
        session.keep_mine(copy).is_err(),
        "the old copy is no longer the session's"
    );
    let message: Value = serde_json::from_str(&session.keep_mine(new_copy).unwrap()).unwrap();
    assert_eq!(message["type"], "loadPage");
    assert_eq!(env.text(PAGE), page(&["one", "mine"]));
}

#[test]
fn e3_rs_37_keep_mine_that_is_rejected_stays_conflicted() {
    let (env, session, _loaded, copy) = conflicted();
    session
        .refresh_conflict_copy(copy.clone(), doc_of(&["one", "mine"]).to_string())
        .unwrap();
    let broken = "---\nid: [\n---\n\nbody\n";
    env.raw_write(broken);
    let error = session.keep_mine(copy.clone()).unwrap_err();
    let crate::VaultError::WriteRefused { message } = &error else {
        panic!("{error:?}");
    };
    assert!(message.starts_with("rejected read_only"), "{message}");
    assert_eq!(env.text(PAGE), broken);
    assert_eq!(env.copies(), vec![copy.clone()]);
    env.raw_write(&page(&["one", "AGENT"]));
    session.keep_mine(copy).unwrap();
    assert_eq!(env.text(PAGE), page(&["one", "mine"]));
}

// ---------------------------------------------------------------- folder-only pages

const AREA_ONE: &str = "Area/One.md";

/// A vault with the subpage `Area/One` and no `Area.md`: `Area` is a folder-only page.
fn area_env() -> Env {
    Env::new(&[(AREA_ONE, page(&["one"]))])
}

fn block_count(loaded: &Loaded) -> usize {
    loaded.json["doc"]["content"].as_array().map_or(0, Vec::len)
}

/// Replaces the whole content of the loaded page with `texts`, whatever the empty page held.
fn fill(session: &PageSession, loaded: &Loaded, base: &str, texts: &[&str]) -> Vec<Value> {
    let existing = block_count(loaded);
    let ids: Vec<String> = (0..texts.len())
        .map(|i| format!("b{}-{}", loaded.generation, existing + i))
        .collect();
    let blocks: Vec<(&str, Value)> = ids
        .iter()
        .zip(texts)
        .map(|(id, text)| (id.as_str(), paragraph(text)))
        .collect();
    let order: Vec<&str> = ids.iter().map(String::as_str).collect();
    parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        base,
        &blocks,
        Some(&order),
    )))
}

fn root_titles(handle: &VaultHandle) -> Vec<String> {
    handle
        .page_tree()
        .into_iter()
        .filter(|node| node.parent_id.is_none())
        .map(|node| node.title)
        .collect()
}

#[test]
fn a_folder_page_opens_empty_and_its_first_write_creates_the_file() {
    let env = area_env();
    let session = env.session_at("Area");
    let loaded = Loaded::of(&session);
    assert_eq!(loaded.json["readOnly"], false);
    assert_eq!(loaded.revision, revision_of(&[]));
    assert!(block_count(&loaded) <= 1, "{}", loaded.json["doc"]);
    assert!(
        !env.vault_dir().join("Area.md").exists(),
        "opening writes nothing"
    );

    let acks = fill(&session, &loaded, &loaded.revision, &["typed"]);
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0]["outcome"], "applied", "{}", acks[0]);
    let text = env.text("Area.md");
    assert!(
        text.contains(&format!("id: \"{}\"", loaded.page_id)),
        "{text}"
    );
    assert!(text.contains("typed"), "{text}");
    assert_eq!(acks[0]["revision"], revision_of(text.as_bytes()));
    assert_eq!(
        env.text(AREA_ONE),
        page(&["one"]),
        "the subpage is untouched"
    );

    // The same handle and a later launch both see one file page with the folder page's id.
    for handle in [Arc::clone(&env.handle), env.reopen()] {
        let tree = handle.page_tree();
        assert_eq!(tree.len(), 2, "{tree:?}");
        let area = tree.iter().find(|node| node.title == "Area").unwrap();
        assert_eq!(area.id, loaded.page_id);
        assert!(area.has_file);
        assert_eq!(area.path, "Area.md");
        let one = tree.iter().find(|node| node.path == AREA_ONE).unwrap();
        assert_eq!(one.parent_id.as_deref(), Some(loaded.page_id.as_str()));
    }
}

#[test]
fn after_its_first_write_a_folder_page_is_an_ordinary_page() {
    let env = area_env();
    let session = env.session_at("Area");
    let loaded = Loaded::of(&session);
    let first = fill(&session, &loaded, &loaded.revision, &["first", "second"]);
    let r1 = first[0]["revision"].as_str().unwrap().to_owned();
    let top = block_count(&loaded);

    let plain = edit(&session, &loaded, &r1, top, "FIRST");
    assert_eq!(plain[0]["outcome"], "applied", "{}", plain[0]);
    let r2 = plain[0]["revision"].as_str().unwrap().to_owned();

    // Another writer changes the second block; a write built on r2 merges with it.
    let agent = env.text("Area.md").replace("second", "agent");
    let external = env.cli_write_at("Area.md", &r2, &agent);
    assert_eq!(external.outcome, Outcome::Applied, "{external:?}");
    let merged = edit(&session, &loaded, &r2, top, "FIRST AGAIN");
    assert_eq!(merged.len(), 2, "{merged:?}");
    assert_eq!(merged[0]["outcome"], "merged", "{}", merged[0]);
    let text = env.text("Area.md");
    assert!(
        text.contains("FIRST AGAIN") && text.contains("agent"),
        "{text}"
    );
    assert!(
        text.contains(&format!("id: \"{}\"", loaded.page_id)),
        "{text}"
    );
}

#[test]
fn a_folder_page_keeps_its_place_among_keyed_siblings() {
    let env = Env::new(&[
        ("B.md", "---\nid: b1\norder: \"i\"\n---\n\nb\n".into()),
        ("C.md", "---\nid: c1\norder: \"r\"\n---\n\nc\n".into()),
        (AREA_ONE, page(&["one"])),
    ]);
    let before = root_titles(&env.handle);
    assert_eq!(before, ["B", "C", "Area"]);
    let session = env.session_at("Area");
    let loaded = Loaded::of(&session);
    let acks = fill(&session, &loaded, &loaded.revision, &["typed"]);
    assert_eq!(acks[0]["outcome"], "applied", "{}", acks[0]);
    assert!(
        !env.text("Area.md").contains("order:"),
        "no key is invented for the page"
    );
    assert_eq!(root_titles(&env.reopen()), before);
}

#[test]
fn a_folder_page_whose_file_appeared_meanwhile_refuses_the_write() {
    let env = area_env();
    let session = env.session_at("Area");
    let loaded = Loaded::of(&session);
    fs::write(env.vault_dir().join("Area.md"), "not a page of ours\n").unwrap();
    let acks = fill(&session, &loaded, &loaded.revision, &["typed"]);
    assert_eq!(acks.len(), 1);
    assert_rejected(&acks[0], "exists", "already exists");
    assert_eq!(env.text("Area.md"), "not a page of ours\n");
}

#[cfg(unix)]
#[test]
fn a_folder_page_in_a_read_only_vault_refuses_the_write_and_creates_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let env = area_env();
    let session = env.session_at("Area");
    let loaded = Loaded::of(&session);
    let dir = env.vault_dir();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let refused = fill(&session, &loaded, &loaded.revision, &["typed"]);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["ok"], false, "{}", refused[0]);
    assert_eq!(refused[0]["outcome"], "rejected", "{}", refused[0]);
    assert!(!dir.join("Area.md").exists());

    // The session is unchanged: the same write succeeds once the folder is writable.
    let retry = fill(&session, &loaded, &loaded.revision, &["typed"]);
    assert_eq!(retry[0]["outcome"], "applied", "{}", retry[0]);
}

// ---------------------------------------------------------------- page links (FORMAT LINK-3)

/// The written `[[...]]` texts of a file, in order.
fn wiki_links(text: &str) -> Vec<String> {
    text.split("[[")
        .skip(1)
        .filter_map(|rest| rest.split("]]").next())
        .map(str::to_owned)
        .collect()
}

/// The page a written link text reaches, read back through the vault's own index.
fn reaches(env: &Env, text: &str) -> Option<String> {
    use basa_core::markdown::Resolver;
    let vault = Vault::open(
        &env.vault_dir(),
        OpenOptions {
            state_root: Some(env.root.join("state")),
        },
    )
    .unwrap();
    let target = text.split('|').next().unwrap();
    basa_core::load::IndexResolver::new(vault.index(), "").resolve_page(target)
}

fn create_database(env: &Env, id: &str, parent: &str) {
    let request = json!({"type": "execute", "commandId": id, "bases": {}, "commands": [
        {"type": "page.create", "id": id, "parentId": parent, "now": 1, "kind": "database"}]});
    let result: Value = serde_json::from_str(&env.handle.execute(request.to_string())).unwrap();
    assert_eq!(result["ok"], true, "{result}");
}

#[test]
fn an_edited_paragraph_keeps_its_links_reaching_the_same_pages() {
    // two pages are titled Page, so the link to the one in Folder needs its path; "shown" is an alias. The editor holds a
    // link as its id and the label it shows (the alias), which the app's write named the page by before (LINK-3)
    let env = Env::new(&[
        (
            PAGE,
            page(&["See [[Folder/Page|shown]] and [[Other]] here.", "two"]),
        ),
        ("Folder/Page.md", "---\nid: inFolder00000001\n---\n".into()),
        ("Page2/Page.md", "---\nid: otherPage0000001\n---\n".into()),
        ("Other.md", "---\nid: other00000000001\n---\n".into()),
    ]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    let first = json!({"type": "paragraph", "content": [
        {"type": "text", "text": "See "},
        {"type": "pageLink", "attrs": {"id": "inFolder00000001", "label": "shown", "alias": "shown"}},
        {"type": "text", "text": " and "},
        {"type": "pageLink", "attrs": {"id": "other00000000001", "label": "Other"}},
        {"type": "text", "text": " here, edited."}]});
    let id = loaded.id(0);
    let ack = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[(&id, first)],
        None,
    )));
    assert_eq!(ack[0]["outcome"], "applied", "{}", ack[0]);
    let text = env.text(PAGE);
    assert!(text.contains("here, edited."), "{text}");
    let links = wiki_links(&text);
    assert_eq!(links.len(), 2, "{text}");
    assert!(links[0].ends_with("|shown"), "the alias stays: {text}");
    assert_eq!(
        reaches(&env, &links[0]).as_deref(),
        Some("inFolder00000001"),
        "{text}"
    );
    assert_eq!(
        reaches(&env, &links[1]).as_deref(),
        Some("other00000000001"),
        "{text}"
    );
}

#[test]
fn database_links_made_by_the_slash_command_name_the_databases_they_were_made_for() {
    // `/database` makes a subpage and inserts a link labelled "Database" (SlashCommand.ts): written as `[[Database]]`
    // it reached no page, and a click made a top-level page called Database that both links then opened
    let env = Env::with_page(&["intro"]);
    let session = env.session();
    let loaded = Loaded::of(&session);
    create_database(&env, "dbFirst000000001", &loaded.page_id);
    create_database(&env, "dbSecond00000002", &loaded.page_id);
    let link = |id: &str| json!({"type": "pageLink", "attrs": {"id": id, "label": "Database"}});
    let body = json!({"type": "paragraph", "content": [link("dbFirst000000001"), {"type": "text", "text": " "}, link("dbSecond00000002")]});
    let id = loaded.id(0);
    let ack = parse_all(session.write(write_message(
        &loaded.page_id,
        "w1",
        &loaded.revision,
        &[(&id, body)],
        None,
    )));
    assert_eq!(ack[0]["outcome"], "applied", "{}", ack[0]);
    let text = env.text(PAGE);
    let links = wiki_links(&text);
    assert_eq!(links.len(), 2, "{text}");
    assert!(links.iter().all(|l| l != "Database"), "{text}");
    assert_eq!(
        reaches(&env, &links[0]).as_deref(),
        Some("dbFirst000000001"),
        "{text}"
    );
    assert_eq!(
        reaches(&env, &links[1]).as_deref(),
        Some("dbSecond00000002"),
        "{text}"
    );
}
