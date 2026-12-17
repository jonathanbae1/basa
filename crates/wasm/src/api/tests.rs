use crate::{call_text, host, host::Kind};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The result of a call: `Ok(value)` or `Err(message)`.
fn call(name: &str, args: Value) -> Result<Value, String> {
    let text = call_text(name, &args.to_string());
    let mut envelope: Value = serde_json::from_str(&text).expect("a result is JSON");
    match envelope.get_mut("ok") {
        Some(value) => Ok(value.take()),
        None => Err(envelope["error"]["message"].as_str().unwrap().to_string()),
    }
}

fn ok(name: &str, args: Value) -> Value {
    call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn set_mirror() {
    ok(
        "setMirror",
        json!([[
            {"id": "garden", "path": "Garden.md", "title": "Garden plans", "icon": null, "parent": null},
            {"id": "beds", "path": "Garden/Beds.md", "title": "Beds", "icon": "🌱", "parent": "garden"},
            {"id": "notes", "path": "Notes.md", "title": "", "icon": null, "parent": null},
        ]]),
    );
}

#[test]
fn every_value_export_of_the_inventory_is_provided() {
    let inventory: Value =
        serde_json::from_str(include_str!("../../tests/exports-inventory.json")).unwrap();
    let wanted: BTreeSet<String> = inventory["modules"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|module| module["exports"].as_object().unwrap().iter())
        .filter(|(_, export)| export["kind"] == "value")
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(wanted.len(), 46);
    let names = ok("exports", json!([]));
    let provided: BTreeSet<String> = ["functions", "constants"]
        .iter()
        .flat_map(|group| names[group].as_array().unwrap())
        .map(|name| name.as_str().unwrap().to_string())
        .collect();
    let missing: Vec<_> = wanted.difference(&provided).collect();
    assert!(missing.is_empty(), "not provided: {missing:?}");
}

#[test]
fn lookups_read_the_mirror_when_given_null() {
    set_mirror();
    assert_eq!(
        ok("findPagesByTitle", json!([null, "bed", 8])),
        json!(["beds"])
    );
    assert_eq!(
        ok("pageIdByTitle", json!([null, "garden PLANS"])),
        json!("garden")
    );
    assert_eq!(
        ok("resolveLinkTarget", json!([null, "Garden plans.md"])),
        json!("garden")
    );
    assert_eq!(ok("ancestorsOf", json!([null, "beds"])), json!(["garden"]));
    assert_eq!(
        ok("isEffectivelyTrashed", json!([null, "beds"])),
        json!(false)
    );
    assert_eq!(
        ok("isEffectivelyTrashed", json!([null, "nope"])),
        json!(true)
    );
    assert_eq!(ok("rowsOf", json!([null, "garden"])), json!(["beds"]));
}

#[test]
fn lookups_read_a_given_record_instead_of_the_mirror() {
    set_mirror();
    let pages = json!({
        "a": {"id": "a", "parentId": null, "title": "Alpha"},
        "b": {"id": "b", "parentId": "a", "title": "Beta", "trashedAt": 5},
    });
    assert_eq!(ok("findPagesByTitle", json!([pages, "a", 8])), json!(["a"]));
    assert_eq!(ok("isEffectivelyTrashed", json!([pages, "b"])), json!(true));
    assert_eq!(ok("findPagesByTitle", json!([null, "alpha", 8])), json!([]));
}

#[test]
fn markdown_links_resolve_through_the_mirror() {
    set_mirror();
    let doc = ok(
        "markdownToDoc",
        json!(["See [[Garden plans]] and [[Missing]]", {}]),
    );
    let text = doc.to_string();
    assert!(text.contains(r#""id":"garden""#), "{text}");
    let unkept = ok(
        "markdownToDoc",
        json!(["[[Missing]]", {"keepUnresolved": false}]),
    );
    assert!(unkept.to_string().contains("[[Missing]]"));
    let by_path = ok("markdownToDoc", json!(["[beds](Garden/Beds.md)", {}]));
    assert!(by_path.to_string().contains("beds"), "{by_path}");
}

#[test]
fn a_callback_the_caller_passed_wins_over_the_mirror() {
    set_mirror();
    host::set_handler(Some(Box::new(|kind, input| match kind {
        Kind::ResolvePage => (input == "Garden plans").then(|| "elsewhere".to_string()),
        Kind::TitleOf => Some(format!("title of {input}")),
        _ => None,
    })));
    let doc = ok(
        "markdownToDoc",
        json!(["[[Garden plans]]", {"host": ["resolvePage"]}]),
    );
    assert!(doc.to_string().contains(r#""id":"elsewhere""#));
    let page_link = json!({"type": "doc", "content": [{"type": "paragraph", "content": [
        {"type": "pageLink", "attrs": {"id": "garden", "label": "stored"}}
    ]}]});
    assert_eq!(
        ok("docToMarkdown", json!([page_link, {}])),
        json!("[[Garden plans]]\n")
    );
    assert_eq!(
        ok("docToMarkdown", json!([page_link, {"host": ["titleOf"]}])),
        json!("[[title of garden]]\n")
    );
    host::set_handler(None);
}

#[test]
fn new_ids_come_from_the_host() {
    host::set_handler(Some(Box::new(|kind, _| {
        (kind == Kind::NewId).then(|| "fresh".to_string())
    })));
    let option = ok("newOption", json!(["Done", 1]));
    assert_eq!(
        option,
        json!({"id": "fresh", "name": "Done", "color": "brown"})
    );
    let view = ok("newView", json!(["table", {"properties": [], "views": []}]));
    assert_eq!(view["id"], "fresh");
    assert_eq!(view["type"], "table");
    host::set_handler(None);
}

#[test]
fn rows_come_back_as_ids() {
    let database = json!({"properties": [
        {"id": "p", "name": "Status", "type": "select", "options": [{"id": "o", "name": "Open", "color": "blue"}]}
    ], "views": []});
    let rows = json!([
        {"id": "r1", "properties": {"p": "o"}},
        {"id": "r2", "properties": {}},
    ]);
    let groups = ok("groupRows", json!([rows, "p", database, "2026-11-15"]));
    assert_eq!(groups[0]["rows"], json!(["r2"]));
    assert_eq!(groups[1]["key"], "o");
    assert_eq!(groups[1]["rows"], json!(["r1"]));
}

#[test]
fn input_over_the_limit_is_refused_with_the_core_finding() {
    let big = "a".repeat(4_000_001);
    let message = call("markdownToDoc", json!([big, {}])).unwrap_err();
    assert!(message.contains("over the limit"), "{message}");
    let text = call_text("markdownToDoc", &json!([big, {}]).to_string());
    assert!(text.contains(r#""kind":"input_too_large""#), "{text}");
}

#[test]
fn bad_calls_are_errors_not_traps() {
    assert!(
        call("nope", json!([]))
            .unwrap_err()
            .contains("unknown function")
    );
    assert!(call_text("foldText", "not json").contains("not JSON"));
    assert!(
        call("foldText", json!([5]))
            .unwrap_err()
            .contains("must be a string")
    );
    assert!(call("setMirror", json!([[{"title": "no id"}]])).is_err());
}

#[test]
fn page_meta_defaults_match_the_editor_model() {
    let page = ok(
        "newPageMeta",
        json!([{"id": "x", "parentId": null, "createdAt": 7}]),
    );
    assert_eq!(page["updatedAt"].as_f64(), Some(7.0));
    assert_eq!(page["kind"], "page");
    assert!(page.get("path").is_none() && page.get("idStored").is_none());
    assert_eq!(page["tags"], json!([]));
}

#[test]
fn order_keys_sort_like_the_numbers() {
    let numbers = [-1e9, -2.5, -1.0, -0.5, 0.0, 0.25, 1.0, 1.5, 2.0, 1e12];
    let keys: Vec<String> = numbers.iter().map(|n| super::order_key_of(*n)).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
}

#[test]
fn rows_follow_the_mirror_order_and_a_records_numeric_order() {
    ok(
        "setMirror",
        json!([[
            {"id": "p", "path": "P.md", "title": "P", "icon": null, "parent": null},
            {"id": "z", "path": "P/Zed.md", "title": "Zed", "icon": null, "parent": "p"},
            {"id": "a", "path": "P/Alpha.md", "title": "Alpha", "icon": null, "parent": "p"},
        ]]),
    );
    assert_eq!(ok("rowsOf", json!([null, "p"])), json!(["z", "a"]));
    let record = json!({
        "p": {"id": "p", "parentId": null},
        "a": {"id": "a", "parentId": "p", "title": "Alpha", "order": 2},
        "z": {"id": "z", "parentId": "p", "title": "Zed", "order": 1.5},
    });
    assert_eq!(ok("rowsOf", json!([record, "p"])), json!(["z", "a"]));
}

#[test]
fn mirror_v2_round_trips_fixture_metadata_and_database_rows() {
    use basa_core::load::{PathIndex, ScannedFile, VaultScan, load};
    let files = [
        (
            "Opportunities.md",
            include_bytes!("../../../../spec/fixtures/vaults/m4-db/input/Opportunities.md")
                .as_slice(),
        ),
        (
            "Opportunities/Fictional Company 01.md",
            include_bytes!(
                "../../../../spec/fixtures/vaults/m4-db/input/Opportunities/Fictional Company 01.md"
            )
            .as_slice(),
        ),
    ]
    .into_iter()
    .map(|(path, bytes)| ScannedFile {
        path: path.into(),
        size: bytes.len() as u64,
        mtime_ms: 1,
        birthtime_ms: 1,
        bytes: Some(bytes.to_vec()),
    })
    .collect();
    let scan = VaultScan {
        files,
        ..Default::default()
    };
    let mut next = 0;
    let loaded = load(&scan, &PathIndex::default(), &mut || {
        next += 1;
        format!("fixture-{next}")
    });
    let mut pages: Vec<_> = loaded.state.pages.values().collect();
    pages.sort_by(|a, b| a.order.total_cmp(&b.order));
    let entries: Vec<Value> = pages
        .iter()
        .map(|page| {
            let mut entry = serde_json::to_value(page).unwrap();
            let fields = entry.as_object_mut().unwrap();
            let parent = fields.remove("parentId").unwrap();
            fields.insert("parent".into(), parent);
            fields.insert("revision".into(), json!("fixture-revision"));
            fields.remove("order");
            fields.remove("orderKey");
            fields.remove("idStored");
            fields.remove("lastOpenedAt");
            fields.remove("encrypted");
            entry
        })
        .collect();
    ok("setMirror", json!([entries]));
    crate::mirror::with(|mirror| {
        for page in &pages {
            let actual = &mirror.state.pages[&page.id];
            assert_eq!(actual.kind, page.kind);
            assert_eq!(actual.properties, page.properties);
            assert_eq!(actual.extra, page.extra);
            assert_eq!(actual.database, page.database);
            assert_eq!(actual.tags, page.tags);
            assert_eq!(mirror.revisions[&page.id], Some("fixture-revision".into()));
        }
    });
    let row = pages.iter().find(|p| p.parent_id.is_some()).unwrap();
    assert_eq!(ok("rowsOf", json!([null, row.parent_id])), json!([row.id]));
}

#[test]
fn apply_commands_propagates_reducer_refusal_for_both_page_sources() {
    set_mirror();
    let rename_missing =
        json!([{"type": "page.rename", "id": "no-such-page", "title": "x", "now": 1}]);
    for pages in [Value::Null, json!({})] {
        let text = crate::call_text("applyCommands", &json!([pages, rename_missing]).to_string());
        let result: Value = serde_json::from_str(&text).unwrap();
        assert!(
            result["error"]["message"].is_string(),
            "a refused command is an error: {result}"
        );
        assert!(result.get("ok").is_none());
    }
}

#[test]
fn apply_commands_returns_changed_pages_from_mirror() {
    set_mirror();
    let changed = ok(
        "applyCommands",
        json!([null, [
            {"type": "page.rename", "id": "beds", "title": "New title", "now": 42}
        ]]),
    );
    assert_eq!(changed["beds"]["title"], "New title");
    assert_eq!(changed["beds"]["updatedAt"].as_f64(), Some(42.0));
    assert_eq!(changed.as_object().unwrap().len(), 1);
}

#[test]
fn editor_table_boundary_errors_are_explicit() {
    for (name, args, message) in [
        ("vaultFileUrl", json!([3]), "argument 0 must be a string"),
        (
            "slashSearch",
            json!(["", [], ["x"]]),
            "slashSearch: titles has 0 entries and keywords has 1; expected 41",
        ),
        ("blockCounts", json!([{}]), "argument 0 must be an array"),
        (
            "blockCounts",
            json!([[null]]),
            "argument 0: invalid type: null, expected a borrowed string",
        ),
        (
            "tableGripMenu",
            json!(["page", 0, 2, 2, false]),
            "argument 0: unknown variant",
        ),
        (
            "tableGripMenu",
            json!(["row", -1, 2, 2, false]),
            "argument 1 must be a non-negative integer",
        ),
        (
            "tableGripMenu",
            json!(["row", 0, 2.5, 2, false]),
            "argument 2 must be a non-negative integer",
        ),
        (
            "tableGripMenu",
            json!(["column", 0, 2, "2", false]),
            "argument 3 must be a non-negative integer",
        ),
        (
            "blockKind",
            json!(["heading", null, "2"]),
            "argument 2 must be an integer",
        ),
        (
            "resolveMediaPath",
            json!(["a.png", null, "other"]),
            "argument 2: unknown variant",
        ),
        (
            "blockMenu",
            json!([{}]),
            "argument 0: missing field `nodeType`",
        ),
        ("notAFunction", json!([]), "unknown function notAFunction"),
    ] {
        let error = call(name, args).unwrap_err();
        assert!(error.starts_with(message), "{name}: {error}");
    }
    for (raw, message) in [
        (r#"["\ud800"]"#, "arguments are not JSON:"),
        (r#"["unfinished"#, "arguments are not JSON:"),
        ("{}", "arguments must be a JSON array"),
    ] {
        let error: Value = serde_json::from_str(&call_text("vaultFileUrl", raw)).unwrap();
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with(message)
        );
    }
}

#[test]
fn editor_target_validator_is_lenient_about_json_number_encoding() {
    assert_eq!(
        serde_json::from_str::<Value>(&call_text("isTurnTarget", r#"["heading",2.0]"#)).unwrap(),
        json!({"ok": {"kind":"heading","level":2}})
    );
    assert_eq!(
        ok("isTurnTarget", json!(["toggle", {"ignored": 3}])),
        json!({"kind":"toggle"})
    );
    for invalid in [
        json!(["heading", "2"]),
        json!(["heading", 5.5]),
        json!([2, 2]),
        json!([]),
    ] {
        assert_eq!(ok("isTurnTarget", invalid), Value::Null);
    }
    assert_eq!(
        ok("blockKind", json!(["paragraph"])),
        json!({"kind":"paragraph","level":null})
    );
}

#[test]
fn quick_due_reads_only_edge_dates_and_checks_calendar_and_clock_bounds() {
    let parse = |text| ok("quickDue", json!([text, "2028-02-28"]));
    for input in [
        "내일 오후 3시 Review",
        "Review TOMORROW 3pm",
        "Review 2028-02-29 15:00",
    ] {
        assert_eq!(
            parse(input),
            json!({"text": "Review", "due": "2028-02-29", "remindAt": "15:00"})
        );
    }
    assert_eq!(
        parse("다음 주 오전 12시 5분"),
        json!({"text": "", "due": "2028-03-06", "remindAt": "00:05"})
    );
    for input in [
        "plan today later",
        "todayish",
        "2028-02-30",
        "today 13pm",
        "내일 24:00",
    ] {
        assert_eq!(parse(input), Value::Null);
    }
}

#[test]
fn when_suggestions_give_date_keys_for_words_in_both_languages() {
    let read = |text| ok("whenSuggestions", json!([text, "2026-12-30"]));
    assert_eq!(read("jan 2"), json!(["2027-01-02"]));
    assert_eq!(read("다음 주 금요일"), json!(["2027-01-08"]));
    assert_eq!(read("next fri"), json!(["2027-01-08", "2027-01-01"]));
    assert_eq!(read("feb 30"), json!([]));
}

#[test]
fn split_due_reports_the_text_date_and_reminder_time_of_a_task_paragraph() {
    assert_eq!(
        ok("splitDue", json!(["Pay rent 📅 2026-12-15 09:00 today"])),
        json!({"text": "Pay rent today", "due": "2026-12-15", "remindAt": "09:00"})
    );
    assert_eq!(
        ok("splitDue", json!(["Pay rent 📅 2026-12-15 9:00"])),
        json!({"text": "Pay rent 9:00", "due": "2026-12-15", "remindAt": null})
    );
    assert_eq!(
        ok("splitDue", json!(["Pay rent"])),
        json!({"text": "Pay rent", "due": null, "remindAt": null})
    );
}
