use basa_core::{
    daily::*,
    graph::*,
    graph_layout,
    layout::*,
    links::*,
    markdown::{self, Limits, Namer, NoResolver},
    migrations::normalize_database,
    model::{DocNode, PageKind, PageMeta, WorkspaceState},
    recurring::*,
    search::*,
    tags::*,
    tasks::*,
    templates::*,
    tree::*,
    vault_paths::*,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn page(id: &str, path: &str, title: &str, parent: Option<&str>) -> PageMeta {
    let mut page = PageMeta::new(id.into(), parent.map(str::to_owned), path.into());
    page.title = title.into();
    page
}

fn state(pages: impl IntoIterator<Item = PageMeta>) -> WorkspaceState {
    WorkspaceState {
        pages: pages.into_iter().map(|p| (p.id.clone(), p)).collect(),
        ..Default::default()
    }
}

fn body(text: &str) -> DocNode {
    markdown::parse(
        text,
        &NoResolver,
        Limits {
            max_input_bytes: 100_000,
        },
    )
    .unwrap()
}

fn ids(pages: Vec<&PageMeta>) -> Vec<&str> {
    pages.into_iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn link_contexts_refresh_and_mention_boundaries() {
    let mut state = state([
        page("target", "Z.md", "Café", None),
        page("marked", "A.md", "Source", None),
        page("mention", "B.md", "Prose", None),
        page("miss", "C.md", "Café title", None),
    ]);
    let doc: DocNode = serde_json::from_value(json!({"type":"doc","content":[
        {"type":"paragraph","content":[{"type":"pageLink","attrs":{"id":"target","label":"Café","alias":"alias","anchor":"Top"}},
            {"type":"text","text":" plus another", "marks":[{"type":"link","attrs":{"href":"#/page/target?x"}}]}]},
        {"type":"paragraph","content":[{"type":"pageLink","attrs":{"id":"target","label":"Café","embed":true}}]},
        {"type":"paragraph","content":[{"type":"pageLink","attrs":{"id":"target","label":"Café"}}]},
    ]})).unwrap();
    state.docs.insert("marked".into(), doc.clone());
    state
        .docs
        .insert("mention".into(), body("cafes and uncafé\n\na_Ca**fé**_b"));
    state.docs.insert("miss".into(), body("CAFE or Cafés"));
    for (href, id) in [
        ("#/page/x-y_z/%2F", Some("x-y_z")),
        ("#/page/?x", None),
        ("page:target", None),
    ] {
        assert_eq!(page_id_from_href(href), id);
    }
    assert_eq!(
        backlinks_to(&state, "target")[0].contexts,
        ["alias plus another", "Café", "Café"]
    );
    let refreshed = refresh_link_labels(&doc, &|_| Some("New title".into()));
    let attrs = refreshed.children()[0].children()[0]
        .attrs
        .as_ref()
        .unwrap();
    assert_eq!(
        (&attrs["label"], &attrs["alias"], &attrs["anchor"]),
        (&json!("New title"), &json!("alias"), &json!("Top"))
    );
    let mentions = unlinked_mentions(&state, "target", 2);
    assert_eq!(
        mentions
            .iter()
            .map(|m| (m.source.id.as_str(), m.snippet.as_str()))
            .collect::<Vec<_>>(),
        [("mention", "a_Café_b")]
    );
}

#[test]
fn inline_tags_preserve_spelling_and_active_scopes() {
    let mut plain = page("p", "A.md", "Active", None);
    plain.tags.push("Café/Oak".into());
    let mut archived = page("h", "C.md", "Archived", None);
    archived.archived_at = Some(1.0);
    let mut child = page("c", "B.md", "Child", Some("h"));
    child.tags.push("café/OAK".into());
    let mut workspace = state([plain, archived, child]);
    let doc = body(
        "(#a) #a #A x#bad #/ #123 #123/ #e\u{301} `#code` [#link](https://example.org)\n\n> #quote",
    );
    assert_eq!(
        inline_tags(Some(&doc)),
        ["a", "A", "/", "123/", "e", "quote"]
    );
    workspace.docs.insert("p".into(), doc);
    let groups = collect_tags(&workspace);
    assert_eq!(groups[1].tag, "123/");
    assert_eq!(groups[2].pages, ["p"]);
    assert_eq!(ids(pages_with_tag(&workspace, "cAfé")), ["p"]);
    assert!(!tag_matches("Café/Oak", "cafe"));
    for (tag, color) in [
        ("", "brown"),
        ("A/a", "orange"),
        ("ba", "red"),
        ("😀", "purple"),
        ("e\u{301}", "blue"),
    ] {
        assert_eq!(tag_color(tag), color);
    }
}

#[test]
fn hierarchy_orders_orphans_and_guards_cycles() {
    let mut archive = page("archive", "B.md", "Archive", None);
    archive.archived_at = Some(9.0);
    let mut trash = page("trash", "G.md", "Trash", None);
    trash.trashed_at = Some(6.0);
    let workspace = state([
        archive,
        trash,
        page("child", "C.md", "Child", Some("archive")),
        page("g", "H.md", "Child", Some("trash")),
        page("lonely", ".trash/F.md", "Orphan", Some("absent")),
        page("two", "E.md", "2 x", Some("child")),
        page("zero", "D.md", "02 x", Some("child")),
        page("x", "X.md", "X", Some("y")),
        page("y", "Y.md", "Y", Some("x")),
    ]);
    let pages = &workspace.pages;
    assert_eq!(ids(ancestors_of(pages, "x")), ["y"]);
    assert_eq!(
        ids(descendants_of(pages, "archive")),
        ["child", "zero", "two"]
    );
    assert!(!is_descendant_of(pages, "x", "x"));
    assert_eq!(ids(children_of(pages, Some("trash"), false)), ["g"]);
    assert!(effective_parent(pages, &pages["lonely"]).is_none());
    assert_eq!(
        ids(live_pages(pages)),
        ["lonely", "archive", "child", "zero", "two", "x", "y"]
    );
    assert_eq!(ids(active_pages(pages)), ["lonely", "x", "y"]);
    assert_eq!(ids(trashed_pages(pages)), ["trash"]);
    assert_eq!(ids(archived_pages(pages)), ["archive"]);
    assert_eq!(
        flatten_tree(pages)
            .into_iter()
            .map(|(p, depth)| (p.id.as_str(), depth))
            .collect::<Vec<_>>(),
        [
            ("archive", 0),
            ("child", 1),
            ("zero", 2),
            ("two", 2),
            ("lonely", 0)
        ]
    );
}

#[test]
fn a_hit_inside_a_display_block_shows_its_summary() {
    let mut workspace = state([page("a", "A.md", "Report", None)]);
    workspace.docs.insert(
        "a".into(),
        body(concat!(
            "Intro mentions notion once.\n\n",
            "```chart\ntype: bar\ntitle: Installed size\n",
            "data: [{label: Linear, value: 66}, {label: Notion, value: 259.1}]\n```\n\n",
            "> [!status|state:done] Launch\n> Owner: notion team\n\n",
            "```chart\ntype: nope\nnotion: broken\n```\n",
        )),
    );
    let hit = &search_workspace(&workspace, "notion", 5, 5, 0.0)[0];
    let found: Vec<_> = hit
        .snippets
        .iter()
        .map(|s| (s.before.as_str(), s.r#match.as_str(), s.after.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("Intro mentions ", "notion", " once."),
            (
                "Bar chart: Installed size, 2 points, highest Notion (259.1)",
                "",
                ""
            ),
            ("Status done: Launch", "", ""),
            ("", "notion", ": broken"),
        ]
    );
    assert_eq!(hit.first_match.as_deref(), Some("notion"));
}

#[test]
fn search_scores_filters_and_folded_multi_snippets() {
    let mut archive = page("a", "A.md", "Cafe", None);
    archive.archived_at = Some(1.0);
    archive.tags.push("Hélp/Docs".into());
    let mut workspace = state([
        archive,
        page("z", "B.md", "Other", None),
        page("b", "C.md", "Research Plan", None),
    ]);
    workspace.docs.insert(
        "a".into(),
        body(&format!(
            "Earlier paragraph.\n\nPrefix CAFE then {} café finish\n\nLater paragraph café again.",
            "x".repeat(80)
        )),
    );
    workspace.docs.insert("z".into(), body("café"));
    workspace.docs.insert("b".into(), body("café"));
    let parsed = parse_query("cat \"naïve CAFE\" -\"held back\" #map/X -#gone");
    assert_eq!(parsed.terms, ["cat", "naive cafe"]);
    assert_eq!(parsed.excluded, ["held back", "#gone"]);
    assert_eq!(parsed.tags, ["map/x"]);
    let hits = search_workspace(&workspace, "cafe #help -unrelated", 10, 3, 0.0);
    assert_eq!(
        (hits[0].page.id.as_str(), hits[0].score, hits[0].title_match),
        ("a", 53.0, true)
    );
    assert_eq!(
        hits[0]
            .snippets
            .iter()
            .map(|s| s.r#match.as_str())
            .collect::<Vec<_>>(),
        ["CAFE", "café"]
    );
    assert_eq!(hits[0].first_match.as_deref(), Some("CAFE"));
    assert!(hits[0].snippets[0].after.ends_with('…'));
    assert_eq!(hits[0].snippets[0].before, "Prefix ");
    assert_eq!(hits[0].snippets[1].after, " finish");
    assert_eq!(search_workspace(&workspace, "rp", 1, 0, 0.0)[0].score, 9.5);
    assert!(find_pages_by_title(&workspace, "rp", 5).is_empty());
    assert_eq!(
        resolve_link_target(&workspace, "Unrelated/Café.CANVAS").as_deref(),
        Some("a")
    );
    workspace.docs.remove("a");
    assert_eq!(
        search_workspace(&workspace, "cafe -missing", 2, 0, 0.0)[1]
            .page
            .id,
        "z"
    );

    workspace.docs.insert(
        "z".into(),
        body(&format!(
            "beta alpha\n\n{} alpha beta\n\n{} beta",
            "한".repeat(10),
            "a".repeat(75)
        )),
    );
    let hits = search_workspace(&workspace, "alpha beta", 1, 3, 0.0);
    assert_eq!(
        hits[0]
            .snippets
            .iter()
            .map(|s| s.r#match.as_str())
            .collect::<Vec<_>>(),
        ["alpha", "alpha beta", "beta"]
    );
}

#[test]
fn body_literal_keeps_a_fuzzy_title_flag_without_fuzzy_points() {
    let mut workspace = state([
        page("other", "A.md", "Other", None),
        page("FuzzyTitleNote001", "B.md", "No Test Evidence", None),
    ]);
    workspace
        .docs
        .insert("other".into(), body("one note in body"));
    workspace
        .docs
        .insert("FuzzyTitleNote001".into(), body("one note in body"));
    let hits = search_workspace(&workspace, "note", 2, 1, 9_000_000_000.0);
    assert_eq!(
        hits.iter()
            .map(|hit| (hit.page.id.as_str(), hit.score, hit.title_match))
            .collect::<Vec<_>>(),
        [("other", 7.0, false), ("FuzzyTitleNote001", 7.0, true)]
    );
}

#[test]
fn graph_uses_first_edge_and_retains_global_degree_on_focus() {
    let mut a = page("a", "A.md", "Root", None);
    let mut c = page("c", "0.md", "Separate", None);
    a.tags.push("Café".into());
    c.tags.push("CAFÉ".into());
    let mut workspace = state([
        a,
        page("b", "B.md", "Child", Some("a")),
        c,
        page("d", "D.md", "Orphan", None),
        page("folder", "A/Folder", "Folder", Some("a")),
        page("leaf", "A/Folder/Leaf.md", "Leaf", Some("folder")),
    ]);
    workspace.docs.insert("a".into(), body("[child](#/page/b)"));
    workspace.docs.insert("b".into(), body("[root](#/page/a)"));
    let mut opts = GraphOptions {
        tags: true,
        hierarchy: true,
        orphans: false,
        focus: Some("a".into()),
        depth: 0,
    };
    let graph = build_graph(&workspace, &opts);
    assert_eq!(
        graph
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.degree, n.group.as_str()))
            .collect::<Vec<_>>(),
        [("a", 2, "a"), ("b", 1, "a"), ("#café", 2, "#café")]
    );
    assert_eq!(
        graph
            .links
            .iter()
            .map(|e| (e.source.as_str(), e.target.as_str(), e.kind))
            .collect::<Vec<_>>(),
        [
            ("a", "b", GraphLinkKind::Link),
            ("a", "#café", GraphLinkKind::Tag)
        ]
    );
    opts.depth = 2;
    let expanded = build_graph(&workspace, &opts);
    assert!(expanded.nodes.iter().any(|node| node.id == "c"));
    assert!(!expanded.nodes.iter().any(|node| node.id == "folder"));
    opts.focus = None;
    let full = build_graph(&workspace, &opts);
    assert!(
        full.links
            .iter()
            .any(|edge| edge.source == "folder" && edge.target == "leaf")
    );
    opts.focus = Some("d".into());
    assert_eq!(build_graph(&workspace, &opts).nodes[0].id, "d");
}

#[test]
fn geometry_preserves_seed_vectors_and_degree_bias() {
    let ids = ["a".into(), "b".into(), "c".into()];
    let options = graph_layout::LayoutOptions {
        iterations: 0,
        ..Default::default()
    };
    let first = graph_layout::layout(&ids[..2], &[], &options)[0];
    assert!(
        (first.0 - 8.050_977_666_208_558).abs() < 1e-12
            && (first.1 + 4.136_516_364_890_118).abs() < 1e-12
    );
    let zero_seed = graph_layout::layout(
        &ids[..2],
        &[],
        &graph_layout::LayoutOptions { seed: 0, ..options },
    )[0];
    assert!((zero_seed.0 - 1.933_208_688_030_814_1).abs() < 1e-12);
    let options = graph_layout::LayoutOptions {
        iterations: 2,
        charge_strength: 0.0,
        center_strength: 0.0,
        ..options
    };
    let points = graph_layout::layout(&ids[..2], &[(0, 1), (1, 1), (0, 4)], &options);
    assert!((points[0].0.hypot(points[0].1) - 19.653_834_874_344_074).abs() < 1e-12);
    let uneven = graph_layout::layout(&ids, &[(0, 1), (1, 2)], &options);
    assert_ne!(
        uneven,
        graph_layout::layout(&ids, &[(0, 1), (1, 2), (0, 1)], &options)
    );
    assert!(uneven.iter().map(|p| p.0).sum::<f64>().abs() < 1e-12);
}

#[test]
fn day_rollover_neighbours_and_utc_creation() {
    let date = Date::new(2024, 2, 29);
    assert_eq!(
        (date.days(), date.weekday(), daily_title(date)),
        (19782, 4, "Thursday, February 29, 2024".into())
    );
    assert_eq!(
        date_key(parse_date_key("0001-02-29").unwrap()),
        "1901-03-01"
    );
    assert_eq!(
        date_key(parse_date_key("2024-00-10").unwrap()),
        "2023-12-10"
    );
    assert!(parse_date_key("2024-2-29").is_none());
    let mut a = page("a", "A.md", "Daily", None);
    let mut b = page("b", "B.md", "Daily", None);
    a.daily_date = Some("2024-02-28".into());
    b.daily_date = Some("2024-03-03".into());
    let mut made = page("c", "C.md", "Made", None);
    made.created_at = date.days() as f64 * 86_400_000.0;
    made.updated_at = 0.0;
    let workspace = state([a, b, made]);
    let neighbours = neighbour_notes(&workspace, "2024-02-29");
    assert_eq!(
        (
            neighbours.previous.unwrap().id.as_str(),
            neighbours.next.unwrap().id.as_str()
        ),
        ("a", "b")
    );
    assert_eq!(ids(pages_made_on(&workspace, "2024-02-29")), ["c"]);
    assert!(pages_made_on(&workspace, "2024-03-01").is_empty());
}

#[test]
fn checkboxes_keep_ordinals_and_preserve_unrelated_bytes() {
    let text = "- [ ] first 📅0001-01-01\n  - [😀] nested\n- [] \n- [x] last";
    let doc = body(text);
    let tasks = tasks_in_doc("p", &doc);
    assert_eq!(
        tasks
            .iter()
            .map(|t| (t.index, t.text.as_str(), t.checked, t.due.as_deref()))
            .collect::<Vec<_>>(),
        [
            (0, "first", false, Some("0001-01-01")),
            (1, "nested", false, None),
            (2, "", false, None),
            (3, "last", true, None)
        ]
    );
    assert_eq!(
        split_due("A📅2024-02-29 B 📅1900-02-29").text,
        "A B 📅1900-02-29"
    );
    assert_eq!(
        set_task_checked_in_bytes(text.as_bytes(), 1, true)
            .unwrap()
            .unwrap(),
        text.replace("[😀]", "[x]").into_bytes()
    );
    assert_eq!(
        set_task_checked_in_bytes(
            b"\xef\xbb\xbf---\r\ninvalid: [\r\n---\r\n- [ ] a\xff\r- [X] b",
            0,
            true
        )
        .unwrap()
        .unwrap(),
        b"\xef\xbb\xbf---\r\ninvalid: [\r\n---\r\n- [x] a\xff\r- [X] b"
    );
    assert_eq!(
        set_task_checked_in_bytes(b"- [&nbsp;] decoded", 0, true),
        Err(ToggleError::NotLocated)
    );
    for fake in [16, 17] {
        let source = format!("<!--\n{}-->\n- [ ] real", "- [ ] fake\n".repeat(fake));
        let result = set_task_checked_in_bytes(source.as_bytes(), 0, true);
        if fake == 16 {
            assert_eq!(
                result.unwrap().unwrap(),
                source.replace("- [ ] real", "- [x] real").into_bytes()
            );
        } else {
            assert_eq!(result, Err(ToggleError::NotLocated));
        }
    }
}

#[test]
fn templates_preserve_file_style_and_do_not_recursively_fill() {
    let date = DateTime {
        date: Date::new(2024, 2, 29),
        hour: 0,
        minute: 7,
        second: 5,
    };
    let values = TemplateValues {
        title: "New {{date}} : #tag".into(),
        date,
    };
    assert_eq!(
        fill_template(
            "{{ TITLE }} {{date:ddd MMM D}} {{time:HH:mm:ss}} {{{date}}} {{date+1}}",
            &values
        ),
        "New {{date}} : #tag Thu Feb 29 00:07:05 {{{date}}} {{date+1}}"
    );
    assert_eq!(
        local_date_time(-1.0, 0),
        DateTime {
            date: Date::new(1969, 12, 31),
            hour: 23,
            minute: 59,
            second: 59
        }
    );
    let bytes = b"\xef\xbb\xbf---\r\na: '{{title}}' # keep\r\n---\r\n`{{date}}`";
    assert_eq!(
        fill_bytes(bytes, &values),
        b"\xef\xbb\xbf---\r\na: 'New {{date}} : #tag' # keep\r\n---\r\n`2024-02-29`"
    );
    assert_eq!(
        fill_bytes(b"---\nbad: [\n---\n{{date}}", &values),
        b"---\nbad: [\n---\n{{date}}"
    );
    assert_eq!(fill_bytes(b"{{date}}\xff", &values), b"{{date}}\xff");
    let node: DocNode = serde_json::from_value(json!({"type":"pageLink","text":"{{time}}","attrs":{"label":"{{title}}","title":"{{date}}"}})).unwrap();
    assert_eq!(
        serde_json::to_value(apply_template(&node, &values)).unwrap(),
        json!({"type":"pageLink","text":"00:07","attrs":{"label":"{{title}}","title":"2024-02-29"}})
    );
}

#[test]
fn repeat_paths_periods_and_existing_markers_are_distinct() {
    let mut root = page("r", "A.md", "Templates", None);
    root.kind = PageKind::Templates;
    root.archived_at = Some(1.0);
    let mut weekly = page("w", "A/W.md", "Daily Note", Some("r"));
    weekly.extra = json!({"Repeat":" Weekly ","repeat-into":"[[Destination/DeSt|label]]"})
        .as_object()
        .unwrap()
        .clone();
    let mut marker = page("m", "M.md", "Created", None);
    marker.extra = json!({"Repeat-Of":"w","Repeat-Period":"2024-02-26"})
        .as_object()
        .unwrap()
        .clone();
    let workspace = state([
        root,
        weekly,
        marker,
        page("d", "D.md", "Destination", None),
        page("i", "D/I.md", "DeSt", Some("d")),
        page("duplicate", "Duplicate.md", "Dest", None),
    ]);
    let saturday = Date::new(2024, 3, 2);
    let due = due_recurrences(&workspace, saturday);
    assert_eq!(
        (due[0].key.as_str(), due[0].recurrence.into.as_deref()),
        ("2024-02-26", Some("i"))
    );
    assert_eq!(period_key(Repeat::Weekdays, saturday), None);
    assert_eq!(
        period_start(Repeat::Monthly, saturday),
        Date::new(2024, 3, 1)
    );
    assert_eq!(daily_template(&workspace).unwrap().id, "w");
    assert_eq!(marked_page(&workspace, "w", &due[0].key).unwrap().id, "m");
    assert_eq!(page_at_path(&workspace, "Unknown/Dest"), None);
    assert!(title_matches("Note {{anything}}", "Note a\nb 01"));
    assert!(!title_matches("Note", "Note 2 3"));
}

#[test]
fn loose_database_records_keep_valid_fields_without_coercion() {
    let definition = normalize_database(&json!({
        "description":"📝".repeat(5001),"defaultTemplate":"x".repeat(65),"subItems":"",
        "properties":[{"id":"x","name":"é".repeat(201),"type":"relation","relation":{"limit":1000,"reverseOf":" with space "}},
            {"id":"x","type":"number","decimals":6,"display":"bar","currency":"EUR"},
            {"id":"y","type":"number","decimals":6.0}, {"id":"unused","type":"Multiselect"}],
        "views":[{"id":"v","type":"table","frozen":1001,"groupBy":"","widths":{"$title":1,"large":2000,"bad":"12"},
            "filters":[{"id":"f","prop":"p","op":"is","value":[0,"bad"]},{"id":"f","prop":"p","op":"is","relative":"today"}],
            "chart":{"kind":"column","x":"p","y":{"function":"sum"},"sort":"none"}}]
    })).unwrap();
    assert_eq!(definition.description.unwrap().chars().count(), 5000);
    assert!(definition.default_template.is_none() && definition.sub_items.is_none());
    assert_eq!(definition.properties.len(), 3);
    assert_eq!(definition.properties[0].name.chars().count(), 200);
    assert_eq!(
        definition.properties[0].relation.as_ref().unwrap().limit,
        Some(1000)
    );
    assert_eq!(definition.properties[1].decimals, Some(6));
    assert_eq!(definition.properties[2].decimals, None);
    let view = &definition.views[0];
    assert_eq!(view.group_by.as_deref(), Some(""));
    assert_eq!(
        view.widths.as_ref().unwrap(),
        &BTreeMap::from([("$title".into(), 80.0), ("large".into(), 1200.0)])
    );
    assert_eq!(view.filters.len(), 1);
    assert_eq!(view.filters[0].relative.as_deref(), Some("today"));
    assert_eq!(view.chart.as_ref().unwrap().sort, "");
    assert!(view.frozen.is_none());
}

#[test]
fn placement_reuses_free_stems_and_rehomes_their_children() {
    let workspace = state([
        page("a", "unused.md", "A", None),
        page("b", "unused.md", "B", Some("a")),
        page("c", "unused.md", "A", None),
    ]);
    let prior = Layout::from([
        (
            "a".into(),
            Placement {
                file: Some("A 7.md".into()),
                folder: "A 7".into(),
            },
        ),
        (
            "b".into(),
            Placement {
                file: Some("A 7/B 3.md".into()),
                folder: "A 7/B 3".into(),
            },
        ),
    ]);
    let stable = place_pages(&workspace, &prior, &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(stable["b"].folder, "A 7/B 3");
    let moved = place_pages(
        &workspace,
        &prior,
        &BTreeSet::from(["c".into()]),
        &BTreeSet::from(["a 7.MD".into()]),
    );
    assert_eq!(moved["b"].folder, "A/B");
    assert_eq!(
        moved["c"],
        Placement {
            file: None,
            folder: "A 2".into()
        }
    );
    let links = link_targets(&Layout::from([
        (
            "one".into(),
            Placement {
                file: None,
                folder: "Root/Foo".into(),
            },
        ),
        (
            "two".into(),
            Placement {
                file: Some("different.md".into()),
                folder: "Other/foo".into(),
            },
        ),
    ]));
    assert_eq!(
        links,
        BTreeMap::from([
            ("one".into(), "Root/Foo".into()),
            ("two".into(), "Other/foo".into())
        ])
    );
}

#[test]
fn path_fixtures_and_portable_boundary_rules() {
    let input: Vec<String> = serde_json::from_str(include_str!(
        "../../../spec/fixtures/safe-filenames/input.json"
    ))
    .unwrap();
    let expected: Vec<String> = serde_json::from_str(include_str!(
        "../../../spec/fixtures/safe-filenames/expected.json"
    ))
    .unwrap();
    assert_eq!(
        input
            .iter()
            .map(|s| safe_file_name(s, 120))
            .collect::<Vec<_>>(),
        expected
    );
    let input: Vec<String> = serde_json::from_str(include_str!(
        "../../../spec/fixtures/conflict-filenames/input.json"
    ))
    .unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "../../../spec/fixtures/conflict-filenames/expected.json"
    ))
    .unwrap();
    assert_eq!(
        json!(
            input
                .iter()
                .map(|path| conflict_original(path)
                    .map(|(original, app)| json!({"original":original,"app":app})))
                .collect::<Vec<_>>()
        ),
        expected
    );
    let attachments: Value = serde_json::from_str(include_str!(
        "../../../spec/fixtures/relative-file-path/input.json"
    ))
    .unwrap();
    let expected: Value = serde_json::from_str(include_str!(
        "../../../spec/fixtures/relative-file-path/expected.json"
    ))
    .unwrap();
    struct Files<'a>(&'a Value);
    impl Namer for Files<'_> {
        fn file_path(&self, id: &str) -> Option<String> {
            Some(relative_path("", self.0[id].as_str()?))
        }
    }
    let doc = serde_json::from_value(attachments["doc"].clone()).unwrap();
    assert_eq!(
        markdown::serialize(&doc, &Files(&attachments["filePath"])),
        expected["markdown"].as_str().unwrap()
    );
    assert_eq!(relative_path("dir/sub", "dir/sub"), "../sub");
    assert_eq!(resolve_relative("dir", "../../x"), None);
    assert_eq!(safe_file_name("📅📖ABC", 3), "📅");
    assert_eq!(safe_file_name("a.b", 2), "a.");
    assert!(is_conflict_copy("A (conflict bob 2026-11-14 101010 2).md"));
    assert!(!is_page_file("A (conflict bob 2026-11-14 101010 2).md"));
    assert!(!is_conflict_copy("A (conflict bob 2026-11-14 101010) 2.md"));
    assert!(is_page_file(".md") && extension(".md").is_empty());
    assert!(is_hidden_path("/.trash/A.md") && !is_hidden_path(".trash/A.md"));
}
