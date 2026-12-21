use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;

use basa_core::envelope::Page;
use basa_core::load::Loaded;
use basa_core::model::{DocNode, PageKind, PageMeta};
use basa_core::report::ReadOnlyReason;
use basa_vault::session::{OpenOptions, PageRead, VaultError as CoreError};
use serde_json::{Value, json};

use super::*;

// ---------------------------------------------------------------- free functions

#[test]
fn version_is_crate_version() {
    assert_eq!(core_version(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn fixture_page_1200_lines_20399_bytes() {
    let page = fixture_page(1200);
    assert_eq!(page.split('\n').count(), 1200);
    assert_eq!(page.len(), 20_399);
}

#[test]
fn fixture_page_rounds_up_to_whole_blocks() {
    assert_eq!(fixture_page(1).split('\n').count(), 12);
    assert_eq!(fixture_page(13).split('\n').count(), 24);
}

// ---------------------------------------------------------------- index fixtures (no vault)

fn page(id: &str, parent: Option<&str>, title: &str, path: &str) -> PageMeta {
    let mut meta = PageMeta::new(id.into(), parent.map(Into::into), path.into());
    meta.title = title.into();
    meta
}

fn doc(paragraphs: Vec<Value>) -> DocNode {
    serde_json::from_value(json!({"type": "doc", "content": paragraphs})).unwrap()
}

fn text(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

fn linking(before: &str, target: &str) -> Value {
    json!({"type": "paragraph", "content": [
        {"type": "text", "text": before},
        {"type": "pageLink", "attrs": {"id": target, "label": target}},
    ]})
}

/// a (top) with children b and c; d (top); e is an orphan; f has a missing parent.
fn loaded() -> Loaded {
    let mut index = Loaded::default();
    let mut a = page("a", None, "Alpha", "Alpha.md");
    a.icon = Some("★".into());
    let b = page("b", Some("a"), "Beta", "Alpha/Beta.md");
    let c = page("c", Some("a"), "  ", "Alpha/Untitled.md");
    let mut d = page("d", None, "Delta", "Delta.md");
    d.kind = PageKind::Journal;
    let e = page("e", None, "Echo", "Echo.md");
    let f = page("f", Some("gone"), "Foxtrot", "Foxtrot.md");
    for meta in [a, b, c, d, e, f] {
        index.state.pages.insert(meta.id.clone(), meta);
    }
    index.folder_only.insert("c".into());
    index
        .state
        .docs
        .insert("a".into(), doc(vec![text("The quasar is far away.")]));
    index
        .state
        .docs
        .insert("b".into(), doc(vec![linking("See ", "a")]));
    index.state.docs.insert(
        "d".into(),
        doc(vec![linking("Back to ", "a"), text("quasar")]),
    );
    index
        .state
        .docs
        .insert("e".into(), doc(vec![text("Alone.")]));
    index
}

#[test]
fn page_tree_is_pre_order_with_depth_and_effective_parent() {
    let nodes = convert::page_tree(&loaded());
    let summary: Vec<_> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.parent_id.as_deref(), n.depth))
        .collect();
    assert_eq!(
        summary,
        [
            ("a", None, 0),
            ("b", Some("a"), 1),
            ("c", Some("a"), 1),
            ("d", None, 0),
            ("e", None, 0),
            ("f", None, 0), // its parent is missing, so it is top level
        ]
    );
    assert_eq!(nodes[0].icon.as_deref(), Some("★"));
    assert_eq!(nodes[1].path, "Alpha/Beta.md");
    assert_eq!(nodes[2].title, "Untitled");
    assert!(nodes[1].has_file);
    assert!(!nodes[2].has_file);
    assert_eq!(nodes[3].kind, FfiPageKind::Journal);
}

#[test]
fn mirror_json_has_the_bridge_fields_with_nulls_in_tree_order() {
    let temp = temp_vault("index-known");
    fs::create_dir(temp.vault().join("FolderOnly")).unwrap();
    let handle = VaultHandle::open_with(temp.vault().to_str().unwrap(), temp.options()).unwrap();
    let nodes = handle.page_tree();
    let parsed: Vec<Value> = serde_json::from_str(&handle.mirror_json()).unwrap();
    assert_eq!(parsed.len(), nodes.len());
    let vault = lock(&handle.shared.vault);
    for (value, node) in parsed.iter().zip(&nodes) {
        let meta = &vault.index().state.pages[&node.id];
        assert_eq!(
            *value,
            json!({
                "id": node.id, "path": node.path, "title": node.title,
                "icon": node.icon, "parent": node.parent_id, "kind": meta.kind,
                "tags": meta.tags, "properties": meta.properties, "extra": meta.extra,
                "database": meta.database, "cover": meta.cover, "dailyDate": meta.daily_date,
                "createdAt": meta.created_at, "updatedAt": meta.updated_at,
                "trashedAt": meta.trashed_at, "archivedAt": meta.archived_at,
                "favorite": meta.favorite, "hideTasks": meta.hide_tasks,
                "revision": if node.has_file {
                    Some(basa_core::ops::revision_of(&fs::read(temp.vault().join(&node.path)).unwrap()))
                } else { None },
            })
        );
    }
    assert!(nodes.iter().any(|node| !node.has_file));
}

#[test]
fn read_only_codes_are_the_core_reasons() {
    let all = [
        ReadOnlyReason::OverLimit,
        ReadOnlyReason::InvalidUtf8,
        ReadOnlyReason::FrontmatterError,
        ReadOnlyReason::DepthLimit,
        ReadOnlyReason::NodeLimit,
        ReadOnlyReason::UnknownType,
    ];
    for reason in all {
        let converted = convert::read_only(reason);
        assert_eq!(json!(converted.code), serde_json::to_value(reason).unwrap());
        assert!(!converted.message.is_empty());
    }
    assert_eq!(
        convert::read_only(ReadOnlyReason::InvalidUtf8).message,
        "Invalid UTF-8"
    );
}

fn page_read(doc: Option<DocNode>, read_only: Option<ReadOnlyReason>) -> PageRead {
    PageRead {
        id: "a".into(),
        path: "Alpha.md".into(),
        title: "Alpha".into(),
        revision: "ab".repeat(32),
        bytes: Vec::new(),
        page: Page {
            spans: Vec::new(),
            doc,
            frontmatter: None,
            read_only,
            groups: Vec::new(),
        },
        read_only,
        conflict_copies: Vec::new(),
    }
}

#[test]
fn page_read_carries_the_tree_the_revision_and_the_reason() {
    let read = convert::page_read(&page_read(
        Some(doc(vec![text("Hello")])),
        Some(ReadOnlyReason::UnknownType),
    ))
    .unwrap();
    assert_eq!(read.page_id, "a");
    assert_eq!(read.revision, "ab".repeat(32));
    let tree: Value = serde_json::from_str(&read.doc_json).unwrap();
    assert_eq!(
        tree,
        json!({"type": "doc", "content": [{"type": "paragraph",
        "content": [{"type": "text", "text": "Hello"}]}]})
    );
    assert_eq!(read.read_only.unwrap().code, "unknown_type");
}

#[test]
fn page_read_preserves_attributes_and_definitions() {
    let tree = json!({
        "type": "doc",
        "attrs": {"definitions": [{"label": "note", "text": "definition"}]},
        "content": [{"type": "paragraph", "attrs": {"blockId": "abc"}, "content": [
            {"type": "htmlInline", "attrs": {"html": "<kbd>x</kbd>"}},
            {"type": "footnoteRef", "attrs": {"label": "note"}},
            {"type": "text", "text": "link", "marks": [
                {"type": "link", "attrs": {"href": "https://example.com", "title": "title"}}
            ]}
        ]}]
    });
    let input: DocNode = serde_json::from_value(tree.clone()).unwrap();
    let converted = convert::page_read(&page_read(Some(input), None)).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&converted.doc_json).unwrap(),
        tree
    );
}

#[test]
fn page_without_a_tree_reads_as_the_empty_document() {
    let read = convert::page_read(&page_read(None, Some(ReadOnlyReason::OverLimit))).unwrap();
    assert_eq!(
        read.doc_json,
        r#"{"type":"doc","content":[{"type":"paragraph"}]}"#
    );
    assert_eq!(read.read_only.unwrap().code, "over_limit");
}

#[test]
fn folder_only_page_reads_as_empty_document_and_zero_byte_revision() {
    let index = loaded();
    let read = convert::folder_only_read(&index.state.pages["c"]);
    assert_eq!(read.page_id, "c");
    assert_eq!(read.title, "Untitled");
    assert_eq!(
        read.revision,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        read.doc_json,
        r#"{"type":"doc","content":[{"type":"paragraph"}]}"#
    );
    assert!(read.read_only.is_none());
}

#[test]
fn search_maps_hits_and_honours_limit_and_empty_queries() {
    let index = loaded();
    let now = 0.0;
    let hits = convert::search(&index.state, "quasar", 10, now);
    let ids: BTreeSet<_> = hits.iter().map(|h| h.page_id.as_str()).collect();
    assert_eq!(ids, BTreeSet::from(["a", "d"]));
    let hit = &hits[0];
    assert!(!hit.title_match);
    let snippet = hit.snippet.as_ref().unwrap();
    assert_eq!(snippet.matched, "quasar");
    assert_eq!(convert::search(&index.state, "quasar", 1, now).len(), 1);
    let second = &hits[1].page_id;
    let scoped = convert::search_where(&index.state, "quasar", 1, now, |id| id == second);
    assert_eq!(scoped[0].page_id, *second);
    assert!(convert::search(&index.state, "quasar", 0, now).is_empty());
    assert!(convert::search(&index.state, "   ", 10, now).is_empty());
    assert!(convert::search(&index.state, "", 10, now).is_empty());
    let nested = convert::search(&index.state, "beta", 10, now);
    assert_eq!(nested[0].page_id, "b");
    assert!(nested[0].title_match);
    assert_eq!(nested[0].path, ["Alpha"]);
}

#[test]
fn backlinks_map_sources_and_reject_unknown_pages() {
    let index = loaded();
    let links = convert::backlinks(&index.state, "a").unwrap();
    let sources: BTreeSet<_> = links.iter().map(|l| l.source_id.as_str()).collect();
    assert_eq!(sources, BTreeSet::from(["b", "d"]));
    let from_d = links.iter().find(|l| l.source_id == "d").unwrap();
    assert_eq!(from_d.title, "Delta");
    assert_eq!(from_d.contexts, ["Back to a"]);
    assert!(convert::backlinks(&index.state, "e").unwrap().is_empty());
    match convert::backlinks(&index.state, "nope") {
        Err(VaultError::PageNotFound { page_id }) => assert_eq!(page_id, "nope"),
        other => panic!("expected PageNotFound, got {other:?}"),
    }
}

fn graph_options(orphans: bool) -> FfiGraphOptions {
    FfiGraphOptions {
        orphans,
        tags: false,
        hierarchy: false,
        focus: None,
        depth: 1,
    }
}

#[test]
fn graph_has_positions_degrees_and_keeps_links_without_orphans() {
    let index = loaded();
    let with = convert::graph(&index.state, &graph_options(true));
    assert_eq!(with.nodes.len(), 6);
    assert_eq!(with.links.len(), 2); // b-a and d-a
    assert!(with.links.iter().all(|l| l.kind == FfiGraphLinkKind::Link));
    let a = with.nodes.iter().find(|n| n.id == "a").unwrap();
    assert_eq!(a.degree, 2);
    assert_eq!(a.page_id.as_deref(), Some("a"));
    assert_eq!(a.kind, FfiGraphNodeKind::Page);
    let b = with.nodes.iter().find(|n| n.id == "b").unwrap();
    assert_eq!(b.group, "a");

    let n = with.nodes.len() as f64;
    let (cx, cy) = with
        .nodes
        .iter()
        .fold((0.0, 0.0), |(x, y), node| (x + node.x, y + node.y));
    assert!(
        (cx / n).abs() < 1e-6 && (cy / n).abs() < 1e-6,
        "centroid at the origin"
    );
    assert!(
        with.nodes
            .iter()
            .all(|n| n.x.is_finite() && n.y.is_finite())
    );
    assert!(
        with.nodes
            .windows(2)
            .any(|w| (w[0].x, w[0].y) != (w[1].x, w[1].y))
    );

    let again = convert::graph(&index.state, &graph_options(true));
    assert_eq!(with, again, "the layout is deterministic");

    let without = convert::graph(&index.state, &graph_options(false));
    let ids: BTreeSet<_> = without.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, BTreeSet::from(["a", "b", "d"]));
    assert_eq!(without.links.len(), 2);
}

#[test]
fn local_date_must_be_a_calendar_date() {
    for good in ["2026-11-12", "2024-02-29", "1999-12-31", "2000-01-01"] {
        assert!(convert::validate_local_date(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "today",
        "2026-11-1",
        "2026-1-12",
        "26-11-12",
        "2026/11/12",
        "2026-13-01",
        "2026-00-10",
        "2026-02-29",
        "2026-02-30",
        "2026-04-31",
        "2026-11-00",
        "2026-11-12 ",
        "+026-11-12",
        "２０２６-11-12",
    ] {
        match convert::validate_local_date(bad) {
            Err(VaultError::InvalidArgument { name, .. }) => assert_eq!(name, "local_date"),
            other => panic!("{bad:?}: expected InvalidArgument, got {other:?}"),
        }
    }
}

#[test]
fn core_errors_map_to_ffi_errors() {
    let io = || CoreError::Io {
        path: PathBuf::from("/v/x.md"),
        source: std::io::Error::other("boom"),
    };
    match convert::open_error(CoreError::NotADirectory(PathBuf::from("/v/f")), "/v/f") {
        VaultError::NotADirectory { path } => assert_eq!(path, "/v/f"),
        other => panic!("{other:?}"),
    }
    match convert::open_error(io(), "/v") {
        VaultError::Io { path, message } => {
            assert_eq!((path.as_str(), message.as_str()), ("/v/x.md", "boom"));
        }
        other => panic!("{other:?}"),
    }
    match convert::open_error(CoreError::NotFound("gone".into()), "/missing") {
        VaultError::Io { path, .. } => assert_eq!(path, "/missing"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        convert::open_error(CoreError::StateInsideVault(PathBuf::from("/v/s")), "/v"),
        VaultError::Io { .. }
    ));
    match convert::page_error(CoreError::NotFound("whatever".into()), "id-1") {
        VaultError::PageNotFound { page_id } => assert_eq!(page_id, "id-1"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        convert::page_error(io(), "id-1"),
        VaultError::Io { .. }
    ));
    assert!(matches!(
        convert::write_error(io()),
        VaultError::WriteRefused { .. }
    ));
}

// ---------------------------------------------------------------- subscribers (no vault)

struct Recorder {
    seen: Mutex<Vec<(ThreadId, FfiChangeEvent)>>,
    wake: Mutex<mpsc::Sender<()>>,
}

impl Recorder {
    fn new() -> (Arc<Recorder>, Receiver<()>) {
        let (send, receive) = mpsc::channel();
        let recorder = Arc::new(Recorder {
            seen: Mutex::new(Vec::new()),
            wake: Mutex::new(send),
        });
        (recorder, receive)
    }
}

impl VaultSubscriber for Recorder {
    fn on_event(&self, event: FfiChangeEvent) {
        self.seen
            .lock()
            .unwrap()
            .push((thread::current().id(), event));
        let _ = self.wake.lock().unwrap().send(());
    }
}

fn event(generation: u64) -> FfiChangeEvent {
    FfiChangeEvent {
        generation,
        changed: vec![format!("p{generation}")],
        removed: Vec::new(),
        files: Vec::new(),
        origin: FfiChangeOrigin::Direct,
    }
}

const WAIT: Duration = Duration::from_secs(5);

#[test]
fn registry_tokens_are_unique_and_unknown_removal_does_nothing() {
    let registry = Registry::default();
    let (a, _) = Recorder::new();
    let (b, _) = Recorder::new();
    let first = registry.add(a);
    let second = registry.add(b);
    assert_ne!(first, second);
    registry.remove(999);
    registry.remove(first);
    registry.remove(first);
    registry.remove(0);
    registry.remove(second);
    registry.remove(second);
    let (c, _) = Recorder::new();
    assert!(registry.add(c) > second, "tokens are not reused");
}

#[test]
fn dispatcher_calls_subscribers_in_order_on_its_own_thread_until_unsubscribed() {
    let registry = Arc::new(Registry::default());
    let events = events::spawn_dispatcher(Arc::clone(&registry)).unwrap();
    let (kept, kept_wake) = Recorder::new();
    let (dropped, dropped_wake) = Recorder::new();
    registry.add(kept.clone());
    let token = registry.add(dropped.clone());

    events.send(event(1)).unwrap();
    events.send(event(2)).unwrap();
    for _ in 0..2 {
        kept_wake.recv_timeout(WAIT).unwrap();
        dropped_wake.recv_timeout(WAIT).unwrap();
    }
    registry.remove(token);
    events.send(event(3)).unwrap();
    kept_wake.recv_timeout(WAIT).unwrap();

    let seen = kept.seen.lock().unwrap();
    let generations: Vec<_> = seen.iter().map(|(_, e)| e.generation).collect();
    assert_eq!(generations, [1, 2, 3]);
    assert!(seen.iter().all(|(id, _)| *id != thread::current().id()));
    assert_eq!(dropped.seen.lock().unwrap().len(), 2);
}

#[test]
fn dispatcher_stops_when_the_last_sender_is_dropped() {
    let registry = Arc::new(Registry::default());
    let (recorder, _wake) = Recorder::new();
    registry.add(recorder.clone());
    let events = events::spawn_dispatcher(Arc::clone(&registry)).unwrap();
    drop(events);
    // The thread held a clone of the registry; it ends and releases it.
    for _ in 0..100 {
        if Arc::strong_count(&registry) == 1 {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the delivery thread did not end");
}

// ---------------------------------------------------------------- VaultHandle over index-known

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary directory with a copy of a fixture vault and a state directory beside it.
struct TempVault {
    root: PathBuf,
}

impl TempVault {
    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }
    fn options(&self) -> OpenOptions {
        OpenOptions {
            state_root: Some(self.root.join("state")),
        }
    }
}

impl Drop for TempVault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn temp_vault(fixture: &str) -> TempVault {
    let unique = format!(
        "basa-ffi-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let root = std::env::temp_dir().join(unique);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/fixtures/vaults")
        .join(fixture)
        .join("input");
    copy_dir(&source, &root.join("vault"));
    TempVault { root }
}

fn open_known() -> (TempVault, Arc<VaultHandle>) {
    let temp = temp_vault("index-known");
    let handle = VaultHandle::open_with(temp.vault().to_str().unwrap(), temp.options()).unwrap();
    (temp, handle)
}

fn id_of(handle: &VaultHandle, path: &str) -> String {
    handle
        .page_tree()
        .into_iter()
        .find(|node| node.path == path)
        .unwrap_or_else(|| panic!("no page at {path}"))
        .id
}

/// Vault-relative paths of every file below `root` (directories are not listed).
fn files_under(root: &Path) -> BTreeSet<String> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

#[test]
#[ignore = "needs V4"]
fn open_rejects_a_file() {
    let temp = temp_vault("index-known");
    let file = temp.vault().join("Atlas.md");
    match VaultHandle::open_with(file.to_str().unwrap(), temp.options()) {
        Err(VaultError::NotADirectory { path }) => assert!(path.ends_with("Atlas.md"), "{path}"),
        Err(other) => panic!("expected NotADirectory, got {other:?}"),
        Ok(_) => panic!("a file opened as a vault"),
    }
}

#[test]
#[ignore = "needs V4"]
fn open_writes_nothing_into_the_vault() {
    let temp = temp_vault("index-known");
    let before = files_under(&temp.vault());
    let handle = VaultHandle::open_with(temp.vault().to_str().unwrap(), temp.options()).unwrap();
    assert_eq!(handle.index_generation(), 0);
    assert_eq!(files_under(&temp.vault()), before);
}

#[test]
#[ignore = "needs V4"]
fn page_tree_lists_the_fifteen_pages_children_after_parents() {
    let (_temp, handle) = open_known();
    let tree = handle.page_tree();
    assert_eq!(tree.len(), 15);
    let paths: BTreeSet<_> = tree.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains("Atlas.md") && paths.contains("Atlas/Field.md"));
    let atlas = tree.iter().position(|n| n.path == "Atlas.md").unwrap();
    let field = tree
        .iter()
        .position(|n| n.path == "Atlas/Field.md")
        .unwrap();
    let map = tree.iter().position(|n| n.path == "Atlas/Map.md").unwrap();
    assert!(atlas < field && atlas < map);
    assert_eq!(
        tree[field].parent_id.as_deref(),
        Some(tree[atlas].id.as_str())
    );
    assert_eq!(tree[field].depth, 1);
    assert!(tree.iter().all(|n| !n.id.is_empty() && n.has_file));
}

#[test]
#[ignore = "needs V4"]
fn mirror_json_equals_the_tree() {
    let (_temp, handle) = open_known();
    let tree = handle.page_tree();
    let mirror: Vec<Value> = serde_json::from_str(&handle.mirror_json()).unwrap();
    assert_eq!(mirror.len(), tree.len());
    for (value, node) in mirror.iter().zip(&tree) {
        assert_eq!(value["id"], node.id);
        assert_eq!(value["path"], node.path);
        assert_eq!(value["title"], node.title);
        assert_eq!(value["parent"], json!(node.parent_id));
        assert_eq!(value["icon"], json!(node.icon));
    }
}

#[test]
#[ignore = "needs V4"]
fn read_page_returns_tree_and_the_revision_of_the_file_bytes() {
    let (temp, handle) = open_known();
    let id = id_of(&handle, "Atlas.md");
    let read = handle.read_page(id.clone()).unwrap();
    assert_eq!(read.page_id, id);
    assert_eq!(read.path, "Atlas.md");
    assert_eq!(read.title, "Atlas");
    let bytes = fs::read(temp.vault().join("Atlas.md")).unwrap();
    assert_eq!(read.revision, basa_vault::read::sha256_hex(&bytes));
    let tree: Value = serde_json::from_str(&read.doc_json).unwrap();
    assert_eq!(tree["type"], "doc");
    assert!(read.read_only.is_none());
}

#[test]
#[ignore = "needs V4"]
fn read_page_of_an_unknown_id_is_page_not_found() {
    let (_temp, handle) = open_known();
    match handle.read_page("no-such-id".into()) {
        Err(VaultError::PageNotFound { page_id }) => assert_eq!(page_id, "no-such-id"),
        other => panic!("expected PageNotFound, got {other:?}"),
    }
}

#[test]
#[ignore = "needs V4"]
fn search_finds_the_known_pages() {
    let (_temp, handle) = open_known();
    let notebook = id_of(&handle, "Notebook.md");
    let hits = handle.search("quasar".into(), 10);
    assert_eq!(
        hits.iter().map(|h| h.page_id.as_str()).collect::<Vec<_>>(),
        [notebook.as_str()]
    );
    assert!(hits[0].snippet.is_some());
    assert!(handle.search("absentxyz".into(), 10).is_empty());
    assert!(handle.search("quasar".into(), 0).is_empty());
    assert!(handle.search("   ".into(), 10).is_empty());
    let atlas = handle.search("Atlas".into(), 10);
    assert_eq!(atlas.len(), 4);
}

#[test]
#[ignore = "needs V4"]
fn backlinks_of_atlas_are_field_beacon_and_journal() {
    let (_temp, handle) = open_known();
    let atlas = id_of(&handle, "Atlas.md");
    let sources: BTreeSet<_> = handle
        .backlinks(atlas)
        .unwrap()
        .into_iter()
        .map(|b| b.source_id)
        .collect();
    let expected: BTreeSet<_> = ["Atlas/Field.md", "Beacon.md", "Journal.md"]
        .iter()
        .map(|p| id_of(&handle, p))
        .collect();
    assert_eq!(sources, expected);
    assert!(matches!(
        handle.backlinks("no-such-id".into()),
        Err(VaultError::PageNotFound { .. })
    ));
}

#[test]
#[ignore = "needs V4"]
fn graph_of_the_known_vault_matches_the_fixture_counts() {
    let (_temp, handle) = open_known();
    let with = handle.graph(graph_options(true));
    assert_eq!((with.nodes.len(), with.links.len()), (15, 17));
    let without = handle.graph(graph_options(false));
    assert_eq!((without.nodes.len(), without.links.len()), (14, 17));
    let quiet = id_of(&handle, "Quiet.md");
    assert!(without.nodes.iter().all(|n| n.id != quiet));
    assert_eq!(with, handle.graph(graph_options(true)));
}

#[test]
#[ignore = "needs V4"]
fn today_creates_the_note_once() {
    let (temp, handle) = open_known();
    let before = files_under(&temp.vault());
    let first = handle.today("2026-11-12".into()).unwrap();
    assert!(first.created);
    assert!(temp.vault().join(&first.path).is_file());
    let after_first = files_under(&temp.vault());
    assert_eq!(after_first.len(), before.len() + 1);
    let second = handle.today("2026-11-12".into()).unwrap();
    assert!(!second.created);
    assert_eq!(
        (&second.page_id, &second.path),
        (&first.page_id, &first.path)
    );
    assert_eq!(files_under(&temp.vault()), after_first);
    assert!(handle.index_generation() >= 1);
}

#[test]
#[ignore = "needs V4"]
fn today_rejects_a_date_that_is_not_a_date() {
    let (_temp, handle) = open_known();
    match handle.today("2026-02-30".into()) {
        Err(VaultError::InvalidArgument { name, .. }) => assert_eq!(name, "local_date"),
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
#[ignore = "needs V4"]
fn subscribe_reports_a_new_file_and_unsubscribe_stops_it() {
    let (temp, handle) = open_known();
    let (recorder, wake) = Recorder::new();
    let token = handle.subscribe(recorder.clone());
    assert!(recorder.seen.lock().unwrap().is_empty(), "no initial event");
    // FSEvents delivers what happens after the stream has started; give it a moment.
    thread::sleep(Duration::from_millis(300));

    fs::write(temp.vault().join("Newcomer.md"), "# Newcomer\n\nHello.\n").unwrap();
    wake.recv_timeout(WAIT).expect("an event for the new file");
    let newcomer = id_of(&handle, "Newcomer.md");
    {
        let seen = recorder.seen.lock().unwrap();
        let (thread_id, first) = &seen[0];
        assert_ne!(*thread_id, thread::current().id());
        assert!(first.changed.contains(&newcomer));
        assert_eq!(first.origin, FfiChangeOrigin::Direct);
        assert!(first.generation >= 1);
    }
    assert_eq!(
        handle.index_generation(),
        recorder.seen.lock().unwrap().last().unwrap().1.generation
    );

    handle.unsubscribe(token);
    handle.unsubscribe(token);
    handle.unsubscribe(u64::MAX);
    let seen = recorder.seen.lock().unwrap().len();
    fs::write(temp.vault().join("Second.md"), "# Second\n").unwrap();
    assert!(wake.recv_timeout(Duration::from_secs(2)).is_err());
    assert_eq!(recorder.seen.lock().unwrap().len(), seen);
}

#[test]
#[ignore = "needs V4"]
fn dropping_the_handle_stops_the_watcher_and_releases_subscribers() {
    let (temp, handle) = open_known();
    let (recorder, wake) = Recorder::new();
    handle.subscribe(recorder.clone());
    drop(handle);
    assert_eq!(
        Arc::strong_count(&recorder),
        1,
        "the handle released the subscriber"
    );
    fs::write(temp.vault().join("After.md"), "# After\n").unwrap();
    assert!(wake.recv_timeout(Duration::from_secs(1)).is_err());
}

// ---------------------------------------------------------------- open_in

#[test]
fn open_in_keeps_the_index_state_under_the_given_root_and_leaves_the_vault_untouched() {
    let temp = temp_vault("index-known");
    let before = tree_listing(&temp.vault());
    let state = temp.root.join("preview-state");
    let handle = VaultHandle::open_in(
        temp.vault().to_str().unwrap().into(),
        state.to_str().unwrap().into(),
    )
    .unwrap();
    assert!(!handle.page_tree().is_empty());
    // a read creates the base store entry, which must land in the given root
    let first = handle.page_tree()[0].id.clone();
    let _ = handle.read_page(first);
    assert!(state.join("vaults").is_dir(), "the state went elsewhere");
    assert_eq!(
        tree_listing(&temp.vault()),
        before,
        "opening and reading wrote into the vault"
    );
}

/// Every path under `root` with its size, sorted.
fn tree_listing(root: &Path) -> Vec<(String, u64)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, u64)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                out.push((
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    entry.metadata().unwrap().len(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}
