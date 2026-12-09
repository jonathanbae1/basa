use basa_core::{
    envelope::{self, GroupConstruct, LIMITS},
    markdown::{self, FileRef, Namer, Resolver},
    model::DocNode,
};
use serde_json::Value;
use std::{
    fs,
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
};

// These fixtures exercise deferred or intentionally unported functionality.
const SKIPPED: &[(&str, &str)] = &[
    ("frontmatter-edit", "deferred"),
    ("frontmatter-comments", "deferred"),
    ("storage-vault-163", "deferred"),
    ("storage-vault-101", "deferred"),
    ("storage-vault-277", "deferred"),
    ("storage-frontmatter-162", "deferred"),
    ("storage-frontmatter-101", "deferred"),
    ("storage-vault-86", "deferred"),
    ("storage-vault-75", "deferred"),
    ("storage-frontmatter-178", "deferred"),
    ("storage-vault-321", "deferred"),
    ("storage-frontmatter-59", "deferred"),
    ("storage-vault-176", "deferred"),
    ("storage-vault-151", "deferred"),
    ("storage-frontmatter-133", "deferred"),
    ("storage-vault-53", "deferred"),
    ("storage-vault-431", "deferred"),
    ("storage-frontmatter-119", "deferred"),
    ("storage-vault-111", "deferred"),
    ("storage-vault-376", "deferred"),
    ("storage-vault-128", "deferred"),
    ("conflict-filenames", "NOT_PORTED: functionality not ported"),
    ("workspace-import", "NOT_PORTED: functionality not ported"),
    ("workspace-export", "NOT_PORTED: functionality not ported"),
    (
        "sample-workspace-roundtrip",
        "NOT_PORTED: functionality not ported",
    ),
    (
        "attachment-export-paths",
        "NOT_PORTED: functionality not ported",
    ),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures")
}

fn read_json(path: &str) -> Value {
    let bytes = fs::read(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn entry(id: &str) -> Value {
    let index = read_json("index.json");
    index["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("missing fixture {id}"))
        .clone()
}

fn string_map(value: &Value, field: &str, key: &str) -> Option<String> {
    value.get(field)?.get(key)?.as_str().map(str::to_owned)
}

struct Lookups(Value);
impl Resolver for Lookups {
    fn resolve_page(&self, target: &str) -> Option<String> {
        string_map(&self.0, "resolvePage", target)
    }
    fn resolve_link(&self, href: &str) -> Option<String> {
        string_map(&self.0, "resolveLink", href)
    }
    fn resolve_file(&self, href: &str) -> Option<FileRef> {
        let v = self.0.get("resolveFile")?.get(href)?;
        Some(FileRef {
            file_id: v.get("fileId")?.as_str()?.into(),
            name: v.get("name")?.as_str()?.into(),
            image: v.get("image")?.as_bool()?,
        })
    }
    fn keep_unresolved(&self) -> bool {
        self.0
            .get("keepUnresolved")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    }
}
impl Namer for Lookups {
    fn title_of(&self, id: &str) -> Option<String> {
        string_map(&self.0, "titleOf", id)
    }
    fn link_target(&self, id: &str) -> Option<String> {
        string_map(&self.0, "linkTarget", id)
    }
    fn file_path(&self, id: &str) -> Option<String> {
        string_map(&self.0, "filePath", id)
    }
}

fn diff(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys()) {
                let p = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => {
                        if let Some(d) = diff(x, y, &p) {
                            return Some(d);
                        }
                    }
                    (x, y) => return Some(format!("{p}: expected {x:?}, got {y:?}")),
                }
            }
            None
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!(
                    "{path}: expected {} elements, got {}",
                    a.len(),
                    b.len()
                ));
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                if let Some(d) = diff(x, y, &format!("{path}/{i}")) {
                    return Some(d);
                }
            }
            None
        }
        _ if expected != actual => Some(format!("{path}: expected {expected}, got {actual}")),
        _ => None,
    }
}
fn assert_tree(id: &str, expected: &Value, doc: &DocNode) {
    let actual = serde_json::to_value(doc).unwrap();
    if let Some(d) = diff(expected, &actual, "$") {
        panic!("{id}: tree differs at {d}");
    }
}
fn markdown_input(path: &str) -> String {
    if path.ends_with(".json") {
        read_json(path)
            .as_str()
            .unwrap_or_else(|| panic!("{path}: expected JSON string"))
            .to_owned()
    } else {
        fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}
/// The fixture resolver uses file paths as file IDs unless `filePath` names another one.
struct Settled(Lookups);
impl Namer for Settled {
    fn title_of(&self, id: &str) -> Option<String> {
        self.0.title_of(id)
    }
    fn link_target(&self, id: &str) -> Option<String> {
        self.0.link_target(id)
    }
    fn file_path(&self, id: &str) -> Option<String> {
        self.0.file_path(id).or_else(|| Some(id.to_owned()))
    }
}

fn options_of(item: &Value) -> Value {
    item.get("options").cloned().unwrap_or(Value::Null)
}

fn doc_of(id: &str, tree: &Value) -> DocNode {
    serde_json::from_value(tree.clone()).unwrap_or_else(|e| panic!("{id}: invalid tree: {e}"))
}

fn assert_markdown(id: &str, actual: &str, expected: &str) {
    assert_eq!(
        actual.as_bytes(),
        expected.as_bytes(),
        "{id}: serialized markdown bytes differ"
    );
}

/// Read the separately indexed expected Markdown, when present.
fn recorded_output(item: &Value) -> Option<String> {
    let path = item.get("recordedOutput")?.as_str()?;
    Some(fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}")))
}

/// Parse to the fixture’s expected tree: the bare tree, `{tree, markdown}`, or `{title, doc}`.
/// If expected Markdown is indexed, serialize the tree and compare those bytes.
fn parse_half(id: &str) {
    let item = entry(id);
    let expected = read_json(item["expected"].as_str().unwrap());
    let lookup = Lookups(options_of(&item));
    let input = markdown_input(item["input"].as_str().unwrap());
    if let (Some(title), Some(tree)) = (expected.get("title"), expected.get("doc")) {
        let (actual, doc) = markdown::parse::markdown_to_page(&input, "fallback", &lookup, LIMITS)
            .unwrap_or_else(|e| panic!("{id}: parse failed: {e:?}"));
        assert_eq!(Some(actual.as_str()), title.as_str(), "{id}: title differs");
        assert_tree(id, tree, &doc);
        return;
    }
    let doc = markdown::parse(&input, &lookup, LIMITS)
        .unwrap_or_else(|e| panic!("{id}: parse failed: {e:?}"));
    let wrapped = expected.get("tree").is_some() && expected.get("markdown").is_some();
    assert_tree(
        id,
        expected
            .get("tree")
            .filter(|_| wrapped)
            .unwrap_or(&expected),
        &doc,
    );
    let output = if wrapped {
        expected["markdown"].as_str().map(str::to_owned)
    } else {
        recorded_output(&item)
    };
    if let Some(md) = output {
        assert_markdown(id, &markdown::serialize(&doc, &Settled(lookup)), &md);
    }
}

/// Check the fixture tree’s serialization against its expected bytes without using the parser.
fn expected_tree_serializes(id: &str) {
    let item = entry(id);
    let doc = doc_of(id, &read_json(item["expected"].as_str().unwrap()));
    let md =
        recorded_output(&item).unwrap_or_else(|| panic!("{id}: no recordedOutput in the index"));
    let namer = Settled(Lookups(options_of(&item)));
    assert_markdown(id, &markdown::serialize(&doc, &namer), &md);
}

/// A serialize fixture's input: a bare tree, or `{doc, titleOf, linkTarget, filePath}`.
fn serialize_input(item: &Value) -> (String, DocNode, Lookups) {
    let id = item["id"].as_str().unwrap();
    let value = read_json(item["input"].as_str().unwrap());
    match value.get("doc") {
        Some(tree) => (id.to_owned(), doc_of(id, tree), Lookups(value.clone())),
        None => (id.to_owned(), doc_of(id, &value), Lookups(options_of(item))),
    }
}

fn serialize_half(id: &str) {
    let item = entry(id);
    let expected = read_json(item["expected"].as_str().unwrap());
    let (id, doc, lookup) = serialize_input(&item);
    let actual = markdown::serialize(&doc, &lookup);
    assert_markdown(
        &id,
        &actual,
        expected["markdown"].as_str().expect("expected markdown"),
    );
}

/// Parse half of a serialize fixture: the Markdown it writes parses back to `roundtrip`, or to
/// `parsed` for a fixture that gives only that.
fn roundtrip_half(id: &str) {
    let item = entry(id);
    let expected = read_json(item["expected"].as_str().unwrap());
    let tree = expected
        .get("roundtrip")
        .or_else(|| expected.get("parsed"))
        .unwrap_or_else(|| panic!("{id}: neither roundtrip nor parsed in expected.json"));
    let (id, doc, lookup) = serialize_input(&item);
    let parsed = markdown::parse(&markdown::serialize(&doc, &lookup), &lookup, LIMITS)
        .unwrap_or_else(|e| panic!("{id}: roundtrip parse failed: {e:?}"));
    assert_tree(&id, tree, &parsed);
}
fn with_summary(id: &str, f: impl FnOnce()) {
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(f)) {
        eprintln!("SUMMARY: fixture {id} failed; skipped fixtures: {SKIPPED:?}");
        panic::resume_unwind(payload);
    }
}
// Shapes: `parse` (tree only), `parse_md` (tree and expected Markdown), `serialize`
// (serialized bytes, then parse back), and `serialize_only`. Two-part fixtures report each test independently.
macro_rules! fixture {
    ($name:ident, $id:literal, parse) => {
        #[test]
        fn $name() {
            with_summary($id, || parse_half($id));
        }
    };
    ($name:ident, $id:literal, parse_md) => {
        mod $name {
            use super::*;
            #[test]
            fn serialize() {
                with_summary($id, || expected_tree_serializes($id));
            }
            #[test]
            fn parse() {
                with_summary($id, || parse_half($id));
            }
        }
    };
    ($name:ident, $id:literal, serialize) => {
        mod $name {
            use super::*;
            #[test]
            fn serialize() {
                with_summary($id, || serialize_half($id));
            }
            #[test]
            fn parse() {
                with_summary($id, || roundtrip_half($id));
            }
        }
    };
    ($name:ident, $id:literal, serialize_only) => {
        #[test]
        fn $name() {
            with_summary($id, || serialize_half($id));
        }
    };
}
macro_rules! fixtures {
    ($( $name:ident => ($id:literal, $shape:ident) ),* $(,)?) => {
        $( fixture!($name, $id, $shape); )*
    };
}
fixtures! {
    wiki_callout_math => ("wiki-callout-math", parse_md),
    callout_fold => ("callout-fold", parse_md),
    callout_icon => ("callout-icon", parse_md),
    table_header_column => ("table-header-column", parse_md),
    table_plain => ("table-plain", parse_md),
    mixed_tasks => ("mixed-tasks", parse_md),
    block_anchor => ("block-anchor", parse_md),
    image_width => ("image-width", parse_md),
    remote_image => ("remote-image", parse_md),
    colour => ("colour", parse_md),
    empty_lines => ("empty-lines", parse_md),
    nested_image => ("nested-image", parse_md),
    nested_break => ("nested-break", parse_md),
    callout_tones => ("callout-tones", parse_md),
    ordinary_quote => ("ordinary-quote", parse_md),
    notion_aside => ("notion-aside", parse_md),
    inline_file => ("inline-file", parse_md),
    unresolved_wiki => ("unresolved-wiki", parse_md),
    escape_formatting => ("escape-formatting", serialize),
    escape_punctuation => ("escape-punctuation", serialize),
    escape_wiki_math => ("escape-wiki-math", serialize),
    marked_whitespace => ("marked-whitespace", serialize),
    code_backticks => ("code-backticks", serialize),
    details_toggle => ("details-toggle", parse),
    notion_icon_one => ("notion-icon-one", parse),
    notion_icon_two => ("notion-icon-two", parse),
    heading_page => ("heading-page", parse),
    empty_document => ("empty-document", parse),
    math_in_code => ("math-in-code", parse),
    color_nearest => ("color-nearest", parse),
    blockquote_tip => ("blockquote-tip", parse),
    anchor_section => ("anchor-section", parse),
    realistic_note_50 => ("realistic-note-50", parse),
    realistic_note_65 => ("realistic-note-65", parse),
    realistic_note_72 => ("realistic-note-72", parse),
    realistic_note_260 => ("realistic-note-260", parse),
    realistic_note_300 => ("realistic-note-300", parse),
    realistic_note_306 => ("realistic-note-306", parse),
    details_heading => ("details-heading", parse),
    details_open => ("details-open", parse),
    details_closed => ("details-closed", parse),
    details_marks => ("details-marks", parse),
    columns_toc => ("columns-toc", parse),
    wiki_resolved => ("wiki-resolved", parse),
    wiki_current_title => ("wiki-current-title", serialize_only),
    table_cell_content => ("table-cell-content", serialize),
}

#[test]
fn env_partition_every_parse_fixture() {
    with_summary("env_partition_every_parse_fixture", || {
        let triage = read_json("../../spec/fixtures/triage.json");
        for fixture in triage.as_array().unwrap() {
            if fixture["partition"] != true {
                continue;
            }
            let id = fixture["id"].as_str().unwrap();
            let item = entry(id);
            let input = markdown_input(item["input"].as_str().unwrap());
            let lookup = Lookups(item.get("options").cloned().unwrap_or(Value::Null));
            let page = envelope::parse_page(input.as_bytes(), &lookup, LIMITS);
            envelope::check_spans(
                &page,
                input.len(),
                &[GroupConstruct::List, GroupConstruct::Table],
            )
            .unwrap_or_else(|e| panic!("{id}: ENV-10 partition differs: {e}"));
        }
    });
}

/// Check the plain frontmatter example in file-key order.
#[test]
fn frontmatter_simple() {
    with_summary("frontmatter-simple", || {
        use basa_core::frontmatter::{parse_simple, read_mapping};
        let item = entry("frontmatter-simple");
        let input = markdown_input(item["input"].as_str().unwrap());
        let expected = read_json(item["expected"].as_str().unwrap());
        let expected = expected.as_object().unwrap();
        for (name, read) in [
            ("read_mapping", read_mapping(&input).ok()),
            ("parse_simple", parse_simple(&input)),
        ] {
            let read = read.unwrap_or_else(|| panic!("frontmatter-simple: {name} declined"));
            assert_eq!(&read, expected, "frontmatter-simple: {name} values differ");
            assert!(
                read.keys().eq(expected.keys()),
                "frontmatter-simple: {name} key order differs"
            );
        }
    });
}

/// For 20,000 generated inputs, compare the expected fast-reader result (`null` when declined).
/// Wherever the fast reader accepts a mapping, it must agree with the full reader.
#[test]
fn frontmatter_random() {
    with_summary("frontmatter-random", || {
        use basa_core::frontmatter::{parse_simple, read_mapping};
        let item = entry("frontmatter-random");
        let inputs = read_json(item["input"].as_str().unwrap());
        let expected = read_json(item["expected"].as_str().unwrap());
        let (inputs, expected) = (inputs.as_array().unwrap(), expected.as_array().unwrap());
        assert_eq!(inputs.len(), expected.len());
        let mut answered = 0;
        for (i, (input, want)) in inputs.iter().zip(expected).enumerate() {
            let text = input.as_str().unwrap();
            let quick = parse_simple(text);
            match want.as_object() {
                None => assert!(
                    quick.is_none(),
                    "frontmatter-random #{i}: quick reader answered {quick:?} for {text:?}"
                ),
                Some(want) => {
                    answered += 1;
                    assert_eq!(quick.as_ref(), Some(want), "#{i}: quick reader, {text:?}");
                    assert!(
                        quick.as_ref().unwrap().keys().eq(want.keys()),
                        "#{i}: quick reader key order, {text:?}"
                    );
                    assert_eq!(
                        read_mapping(text).as_ref(),
                        Ok(want),
                        "#{i}: full reader, {text:?}"
                    );
                }
            }
        }
        assert_eq!(answered, 1510, "S2 measured 1 510 answered inputs");
    });
}

// ---- frontmatter patcher: `frontmatter-edit`, `frontmatter-comments`, `storage-frontmatter-*` ----

/// What `patch_frontmatter` must be given to turn the frontmatter of `text` into `after`: every
/// changed or new key with its value, `null` for every key that goes.
fn patch_set(text: &str, after: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    let before = basa_core::frontmatter::split_frontmatter(text)
        .data
        .unwrap_or_default();
    let mut set = serde_json::Map::new();
    for key in before.keys().filter(|k| !after.contains_key(*k)) {
        set.insert(key.clone(), Value::Null);
    }
    for (key, value) in after {
        if before.get(key) != Some(value) {
            set.insert(key.clone(), value.clone());
        }
    }
    set
}

/// The file text after `patch_frontmatter` makes its frontmatter read as `after`.
fn patched_text(text: &str, after: &serde_json::Map<String, Value>) -> (String, bool) {
    let patched = basa_core::frontmatter_patch::patch_frontmatter(text, &patch_set(text, after));
    let text = String::from_utf8(patched.bytes).expect("patched file is UTF-8");
    (text, patched.rewritten_whole)
}

fn read_text(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// `frontmatter-edit` and `frontmatter-comments`: `edit.json` is the mapping the page ends with;
/// the file comes out as `expected.md`, byte for byte, patched in place.
fn edit_fixture(id: &str) {
    with_summary(id, || {
        let item = entry(id);
        let input = read_text(item["input"].as_str().unwrap());
        let expected = read_text(item["expected"].as_str().unwrap());
        let edit = read_json(item["edit"].as_str().unwrap());
        let (text, rewritten_whole) = patched_text(&input, edit.as_object().unwrap());
        assert_eq!(text, expected, "{id}");
        assert!(!rewritten_whole, "{id}: the patcher declined");
    });
}

#[test]
fn frontmatter_edit() {
    edit_fixture("frontmatter-edit");
}

#[test]
fn frontmatter_comments() {
    edit_fixture("frontmatter-comments");
}

/// The frontmatter bytes of every markdown file a `storage-frontmatter-*` operation writes: the
/// expected file is paired with the input file it came from (`None`: a new page), the mapping it
/// ends with is read from it, and patching the input must give the expected file byte for byte.
/// The page tree and older-layout metadata are not compared.
fn storage_frontmatter(id: &str, files: &[(&str, Option<&str>)]) {
    with_summary(id, || {
        for (expected_rel, input_rel) in files {
            let want = read_text(&format!("{id}/expected/{expected_rel}"));
            let split = basa_core::frontmatter::split_frontmatter(&want);
            let after = split
                .data
                .unwrap_or_else(|| panic!("{id}/{expected_rel}: unreadable frontmatter"));
            // a new page is written over its own body
            let mut text = match input_rel {
                Some(rel) => read_text(&format!("{id}/input/{rel}")),
                None => split.body,
            };
            // the page edited twice before its final state: replay both `page.setFields`
            if id == "storage-frontmatter-162" && *expected_rel == "Books/Note.md" {
                let op = read_json(&format!("{id}/operation.json"));
                for command in op["commands"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|c| c["type"] == "page.setFields")
                    .take(2)
                {
                    text = patched_text(&text, command["extra"].as_object().unwrap()).0;
                }
            }
            let (got, rewritten_whole) = patched_text(&text, &after);
            assert_eq!(got, want, "{id}/{expected_rel}");
            if input_rel.is_some() {
                assert!(
                    !rewritten_whole,
                    "{id}/{expected_rel}: the patcher declined"
                );
            }
        }
    });
}

#[test]
fn storage_frontmatter_59() {
    storage_frontmatter("storage-frontmatter-59", &[("Note.md", Some("Note.md"))]);
}

#[test]
fn storage_frontmatter_101() {
    storage_frontmatter(
        "storage-frontmatter-101",
        &[
            ("Reading/Renamed.md", Some("Reading/Note.md")),
            ("Reading.md", Some("Reading.md")),
        ],
    );
}

#[test]
fn storage_frontmatter_119() {
    storage_frontmatter(
        "storage-frontmatter-119",
        &[
            ("Tasks/Call mum.md", Some("Tasks/Call.md")),
            ("Tasks.md", Some("Tasks.md")),
        ],
    );
}

#[test]
fn storage_frontmatter_133() {
    storage_frontmatter(
        "storage-frontmatter-133",
        &[("Note.md", Some("Note.md")), ("Books.md", None)],
    );
}

#[test]
fn storage_frontmatter_162() {
    storage_frontmatter(
        "storage-frontmatter-162",
        &[("Books/Note.md", Some("Note.md")), ("Books.md", None)],
    );
}

#[test]
fn storage_frontmatter_178() {
    storage_frontmatter(
        "storage-frontmatter-178",
        &[
            ("Books/Dune.md", Some("Books/Dune.md")),
            ("Books/Emma.md", Some("Books/Emma.md")),
            ("Books/Kindred.md", Some("Books/Kindred.md")),
            ("Books.md", None),
        ],
    );
}

/// `relation-properties`: relations are written as wiki links and read back, aliases stripped
/// (`writeProperty` and `readProperty` of `pageFile.ts`).
#[test]
fn relation_properties() {
    with_summary("relation-properties", || {
        use basa_core::model::{PropDef, PropValue};
        use basa_core::page_file::{read_property, write_property};
        let item = entry("relation-properties");
        let input = read_json(item["input"].as_str().unwrap());
        let expected = read_json(item["expected"].as_str().unwrap());
        let prop: PropDef = serde_json::from_value(input["prop"].clone()).unwrap();
        let values: Vec<String> = serde_json::from_value(input["values"].clone()).unwrap();

        let written = write_property(&prop, Some(&PropValue::List(values))).unwrap();
        assert_eq!(written, expected["written"], "relation-properties: written");
        let summary = |value: Value| {
            let read = read_property(&prop, &value, &mut || "x".to_string());
            serde_json::json!({"value": read.value, "added": read.added})
        };
        assert_eq!(
            summary(written),
            expected["read"],
            "relation-properties: read back"
        );
        let alias = Value::String(input["alias"].as_str().unwrap().to_owned());
        assert_eq!(
            summary(alias),
            expected["alias"],
            "relation-properties: aliases"
        );
    });
}

/// `import-frontmatter` and `import-heading` record the expected archive plan, including IDs.
/// Compare the title, icon, tags, `extra`, database and block tree decided by each input file.
mod import_file {
    use super::*;
    use basa_core::{importer::notion_md::read_imported_file, page_file::read_page_text};

    /// The one page and its tree out of an import fixture's `expected.json`.
    fn expected_page(id: &str) -> (Value, Value) {
        let item = entry(id);
        let expected = read_json(item["expected"].as_str().unwrap());
        let pages = expected["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 1, "{id}: one page");
        let docs = expected["docs"].as_object().unwrap();
        assert_eq!(docs.len(), 1, "{id}: one tree");
        (pages[0].clone(), docs.values().next().unwrap().clone())
    }

    fn nullable(text: Option<&str>) -> Value {
        text.map_or(Value::Null, |t| Value::String(t.to_owned()))
    }

    /// The fields half: frontmatter read as page fields. Needs no parser.
    fn fields_half(id: &str, title_from_frontmatter: bool) {
        let item = entry(id);
        let (page, _) = expected_page(id);
        let read = read_page_text(&markdown_input(item["input"].as_str().unwrap()));
        assert_eq!(read.error, None, "{id}");
        if title_from_frontmatter {
            assert_eq!(
                nullable(read.title.as_deref()),
                page["title"],
                "{id}: title"
            );
        }
        assert_eq!(nullable(read.icon.as_deref()), page["icon"], "{id}: icon");
        assert_eq!(serde_json::json!(read.tags), page["tags"], "{id}: tags");
        assert_eq!(Value::Object(read.extra), page["extra"], "{id}: extra");
        assert_eq!(
            serde_json::to_value(&read.database).unwrap(),
            page["database"],
            "{id}: database"
        );
        // `cover` in this input is not imported as page metadata.
        assert_eq!(page["cover"], Value::Null, "{id}: cover");
    }

    /// The whole of `readImportedFile`: title, fields and tree.
    fn file_half(id: &str) {
        let item = entry(id);
        let (page, tree) = expected_page(id);
        let file = read_imported_file(
            &markdown_input(item["input"].as_str().unwrap()),
            "note",
            &markdown::NoResolver,
        )
        .unwrap_or_else(|e| panic!("{id}: {e:?}"));
        assert_eq!(
            Value::String(file.title.clone()),
            page["title"],
            "{id}: title"
        );
        assert_eq!(
            nullable(file.fields.icon.as_deref()),
            page["icon"],
            "{id}: icon"
        );
        assert_eq!(
            serde_json::json!(file.fields.tags.clone().unwrap_or_default()),
            page["tags"],
            "{id}: tags"
        );
        assert_eq!(
            Value::Object(file.fields.extra.clone().unwrap_or_default()),
            page["extra"],
            "{id}: extra"
        );
        assert_eq!(
            serde_json::to_value(&file.fields.database).unwrap(),
            page["database"],
            "{id}: database"
        );
        assert_tree(id, &tree, &file.doc);
    }

    mod import_frontmatter {
        use super::*;
        #[test]
        fn fields() {
            with_summary("import-frontmatter", || {
                fields_half("import-frontmatter", true);
            });
        }
        #[test]
        fn file() {
            with_summary("import-frontmatter", || file_half("import-frontmatter"));
        }
    }

    mod import_heading {
        use super::*;
        // the title is `Short` from the frontmatter; the longer heading stays in the text
        #[test]
        fn fields() {
            with_summary("import-heading", || fields_half("import-heading", true));
        }
        #[test]
        fn file() {
            with_summary("import-heading", || file_half("import-heading"));
        }
    }
}
