use std::path::Path;

use basa_core::database::number_format::{format_aggregate, format_number, format_rollup};
use basa_core::database::*;
use basa_core::formula::Formulas;
use basa_core::load::{PathIndex, load};
use basa_core::model::*;
use basa_core::properties::*;
use serde_json::{Value, json};

const TODAY: &str = "2024-03-31";

fn ids() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("id{n}")
    }
}

fn column(id: &str, kind: PropType) -> PropDef {
    PropDef {
        id: id.into(),
        name: id.into(),
        kind,
        ..Default::default()
    }
}

fn choices(id: &str, kind: PropType) -> PropDef {
    PropDef {
        options: vec![
            SelectOption {
                id: "b".into(),
                name: "Blue".into(),
                color: "blue".into(),
            },
            SelectOption {
                id: "a".into(),
                name: "Amber".into(),
                color: "orange".into(),
            },
        ],
        ..column(id, kind)
    }
}

fn schema(properties: Vec<PropDef>) -> DatabaseDef {
    DatabaseDef {
        properties,
        ..Default::default()
    }
}

fn page(id: &str, parent: Option<&str>) -> PageMeta {
    let path = parent.map_or_else(|| format!("{id}.md"), |p| format!("{p}/{id}.md"));
    let mut row = PageMeta::new(id.into(), parent.map(str::to_owned), path);
    row.title = id.into();
    row
}

fn host(id: &str, schema: DatabaseDef) -> PageMeta {
    PageMeta {
        kind: PageKind::Database,
        database: Some(schema),
        ..page(id, None)
    }
}

fn workspace(pages: impl IntoIterator<Item = PageMeta>) -> WorkspaceState {
    WorkspaceState {
        pages: pages.into_iter().map(|p| (p.id.clone(), p)).collect(),
        ..Default::default()
    }
}

fn value(v: Value) -> PropValue {
    serde_json::from_value(v).unwrap()
}

fn row(id: &str, properties: Value) -> PageMeta {
    PageMeta {
        properties: serde_json::from_value(properties).unwrap(),
        ..page(id, Some("db"))
    }
}

fn row_ids<'a>(rows: impl IntoIterator<Item = &'a PageMeta>) -> Vec<&'a str> {
    rows.into_iter().map(|p| p.id.as_str()).collect()
}

fn rule(prop: &str, op: &str, v: Value) -> FilterRule {
    FilterRule {
        prop: prop.into(),
        op: op.into(),
        value: value(v),
        ..Default::default()
    }
}

fn chart(x: &str, function: &str, y: Option<&str>) -> ViewDef {
    ViewDef {
        kind: "table".into(),
        chart: Some(ChartDef {
            kind: "column".into(),
            x: x.into(),
            y: ChartY {
                function: function.into(),
                property: y.map(str::to_owned),
            },
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn sort(prop: &str, dir: &str) -> SortRule {
    SortRule {
        prop: prop.into(),
        dir: dir.into(),
    }
}

fn extras(id: &str, data: Value) -> RowFields {
    RowFields {
        id: id.into(),
        properties: std::collections::BTreeMap::default(),
        extra: data.as_object().unwrap().clone(),
    }
}

#[test]
fn row_membership_and_parent_lookup_are_distinct() {
    let mut db = host(
        "db",
        schema(vec![
            column("c", PropType::Created),
            column("title", PropType::Number),
        ]),
    );
    db.trashed_at = Some(1.0);
    let mut canvas = row("a", json!({"title": 4, "c": "wrong", "extra": 2}));
    canvas.kind = PageKind::Canvas;
    canvas.archived_at = Some(1.0);
    canvas.created_at = 0.0;
    canvas.updated_at = -1.0;
    canvas.title = "  ".into();
    let gone = PageMeta {
        trashed_at: Some(2.0),
        ..page("gone", Some("db"))
    };
    let state = workspace([
        db,
        canvas,
        gone,
        page("grandchild", Some("a")),
        page("plain", None),
        page("child", Some("plain")),
    ]);
    let lookup = |id| {
        rows_of(&state, id)
            .into_iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(lookup("db"), ["a"]);
    assert_eq!(lookup("plain"), ["child"]);
    assert_eq!(
        find_database_of(&state, &state.pages["gone"]).unwrap().id,
        "db"
    );
    assert!(find_database_of(&state, &state.pages["grandchild"]).is_none());
    let schema = state.pages["db"].database.as_ref();
    let a = &state.pages["a"];
    for (key, expected) in [
        (TITLE_PROP, json!("Untitled")),
        (CREATED_PROP, json!(0)),
        (UPDATED_PROP, json!(-1)),
        ("c", json!(0)),
        ("extra", json!(2)),
        ("missing", Value::Null),
    ] {
        assert_eq!(value_of(a, key, schema), value(expected), "{key}");
    }
    assert_eq!(value_of(a, "c", None), value(json!("wrong")));
    assert_eq!(prop_type(schema.unwrap(), TITLE_PROP), Some("title"));
}

#[test]
fn new_views_use_the_first_eligible_property() {
    let db = schema(vec![
        column("creation", PropType::Created),
        column("multiple", PropType::MultiSelect),
        column("select", PropType::Select),
        column("date", PropType::Date),
        column("later", PropType::Date),
    ]);
    assert_eq!(
        new_view("board", &db, &mut ids()).group_by.as_deref(),
        Some("select")
    );
    assert_eq!(
        new_view("chart", &db, &mut ids()).chart.unwrap().x,
        "multiple"
    );
    let timeline = new_view("timeline", &db, &mut ids());
    assert_eq!(
        (timeline.date_prop.as_deref(), timeline.zoom.as_deref()),
        (Some("date"), Some("month"))
    );
    assert_eq!(
        new_view(
            "board",
            &schema(vec![column("multiple", PropType::MultiSelect)]),
            &mut ids()
        )
        .group_by,
        None
    );
}

#[test]
fn default_database_keeps_id_order_and_preset_columns() {
    let db = default_database(&mut ids());
    assert_eq!(
        db.properties
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect::<Vec<_>>(),
        [("id1", "Status"), ("id5", "Date")]
    );
    assert_eq!(
        db.properties[0]
            .options
            .iter()
            .map(|o| (o.id.as_str(), o.name.as_str(), o.color.as_str()))
            .collect::<Vec<_>>(),
        [
            ("id2", "To do", "gray"),
            ("id3", "Doing", "blue"),
            ("id4", "Done", "green")
        ]
    );
    assert_eq!(
        db.views
            .iter()
            .map(|v| (
                v.id.as_str(),
                v.kind.as_str(),
                v.group_by.as_deref(),
                v.date_prop.as_deref()
            ))
            .collect::<Vec<_>>(),
        [
            ("id6", "table", None, None),
            ("id7", "board", Some("id1"), None),
            ("id8", "calendar", None, Some("id5"))
        ]
    );
}

#[test]
fn operator_menu_and_raw_rules_are_distinct() {
    assert_eq!(
        filter_ops_for("edited"),
        ["is", "isNot", "gt", "lt", "lte", "gte", "empty", "notEmpty"]
    );
    assert_eq!(
        filter_ops_for("relation"),
        [
            "contains",
            "notContains",
            "is",
            "isNot",
            "empty",
            "notEmpty"
        ]
    );
    assert_eq!(filter_ops_for("checkbox"), ["checked", "unchecked"]);
    assert!(filter_ops_for("button").is_empty());
    assert!(matches_filter(
        &page("x", None),
        &rule("missing", "unknown", Value::Null),
        &schema(vec![]),
        TODAY
    ));
}

#[test]
fn empty_checked_and_contains_match_cell_shapes() {
    let db = schema(vec![
        choices("s", PropType::Select),
        column("t", PropType::Text),
    ]);
    let rows = [
        row("a", json!({"s":"a", "t": false})),
        row("b", json!({"t": 0})),
        row("c", json!({"t": " "})),
        row("d", json!({"t": [""]})),
        row("e", json!({"t": true})),
        row("f", json!({})),
    ];
    for (filter, expected) in [
        (rule("s", "contains", json!("aMbEr")), vec!["a"]),
        (
            rule("s", "contains", Value::Null),
            vec!["a", "b", "c", "d", "e", "f"],
        ),
        (rule("t", "empty", Value::Null), vec!["a", "f"]),
        (rule("t", "checked", Value::Null), vec!["e"]),
        (
            rule("t", "unchecked", Value::Null),
            vec!["a", "b", "c", "d", "f"],
        ),
    ] {
        let view = ViewDef {
            filters: vec![filter],
            ..Default::default()
        };
        assert_eq!(row_ids(&visible_rows(&rows, &view, &db, TODAY)), expected);
    }
}

#[test]
fn exact_filter_operators_and_missing_values() {
    let db = schema(vec![
        column("t", PropType::Text),
        column("n", PropType::Number),
        column("f", PropType::Formula),
        column("r", PropType::Relation),
    ]);
    let a = row("a", json!({"n":100, "t":"a2", "r":["Other"], "f":"stored"}));
    let b = page("b", Some("db"));
    let other = PageMeta {
        title: "Other".into(),
        ..page("other-id", None)
    };
    let state = workspace([host("db", db.clone()), a.clone(), b.clone(), other]);
    for (filter, expected) in [
        (rule("n", "lt", json!("1e3")), true),
        (rule("n", "lt", json!("1,000")), false),
        (rule("n", "is", json!("0100")), true),
        (rule("t", "gt", json!("a10")), true),
        (rule("t", "lt", json!("A9")), false),
        (rule("r", "is", json!("Other")), true),
        (rule("r", "is", json!("other-id")), false),
        (rule("f", "empty", Value::Null), true),
    ] {
        let fx = Formulas::in_workspace(&state, "db", &db, TODAY);
        let view = ViewDef {
            filters: vec![filter.clone()],
            ..Default::default()
        };
        let matched = visible_rows_with(&fx, std::slice::from_ref(&a), &view);
        assert_eq!(!matched.is_empty(), expected, "{filter:?}");
    }
    assert!(!matches_filter(&b, &rule("n", "lte", json!(0)), &db, TODAY));
    assert!(!matches_filter(
        &a,
        &rule("r", "is", json!("other")),
        &db,
        TODAY
    ));
}

#[test]
fn relative_dates_include_month_end_and_unavailable_today() {
    let db = schema(vec![column("d", PropType::Date)]);
    let a = row("a", json!({"d":"2024-02-29T12:00"}));
    let mut filter = rule("d", "is", Value::Null);
    filter.relative = Some("monthAgo".into());
    assert!(matches_filter(&a, &filter, &db, "2024-03-31T23:00"));
    assert!(!matches_filter(&a, &filter, &db, "2026-03-31"));
    filter.op = "isNot".into();
    assert!(!matches_filter(&a, &filter, &db, "tomorrow"));
    filter.relative = Some("unknown".into());
    assert!(!matches_filter(&a, &filter, &db, TODAY));
    filter.op = "contains".into();
    filter.value = value(json!("2024-02-29"));
    assert!(matches_filter(&a, &filter, &db, ""));
}

#[test]
fn filter_day_does_not_require_csv_date_validity() {
    let d = column("d", PropType::Date);
    let db = schema(vec![d.clone()]);
    let rows = [
        row("bad-calendar", json!({"d":"2024-02-30"})),
        row("unshaped", json!({"d":"bad-date---"})),
    ];
    assert_eq!(parse_cell_value(&d, "2024-02-30"), PropValue::Null);
    let filter = rule("d", "gt", json!("2024-02-29T12:00"));
    assert!(matches_filter(&rows[0], &filter, &db, TODAY));
    assert!(!matches_filter(&rows[1], &filter, &db, TODAY));
    assert!(matches_filter(
        &rows[1],
        &rule("d", "gt", json!("bad-date")),
        &db,
        TODAY
    ));
}

#[test]
fn natural_order_handles_punctuation_and_long_digits() {
    let db = schema(vec![column("t", PropType::Text)]);
    let rows = [
        ("outside", "á"),
        ("next", "x100000000000000000000000000000"),
        ("bang", "!"),
        ("middle", "x99999999999999999999999999999"),
        ("dash", "-"),
        ("a-tie", "X0002"),
        ("b-tie", "x2"),
    ]
    .map(|(id, text)| row(id, json!({"t":text})));
    assert_eq!(
        row_ids(&sort_rows(&rows, &[sort("t", "asc")], &db, TODAY)),
        [
            "dash", "bang", "a-tie", "b-tie", "middle", "next", "outside"
        ]
    );
}

#[test]
fn sort_uses_page_order_only_after_effective_keys() {
    let db = schema(vec![
        column("n", PropType::Number),
        column("d", PropType::Date),
    ]);
    let mut rows = [
        row("z-empty", json!({"d":"2000-01-01"})),
        row("c", json!({"n": 1,"d":"2024-02-29T02:00"})),
        row("b", json!({"n": 1,"d":"2024-02-29"})),
        row("a", json!({"n": 1,"d":"2024-02-29/2024-04-01"})),
        row("x", json!({"n":2})),
    ];
    rows[0].order = -90.0;
    rows[1].order = -10.0;
    rows[3].order_key = Some("a".into());
    assert_eq!(
        row_ids(&sort_rows(&rows, &[], &db, TODAY)),
        ["z-empty", "c", "b", "a", "x"]
    );
    assert_eq!(
        row_ids(&sort_rows(
            &rows,
            &[sort("n", "desc"), sort("d", "asc")],
            &db,
            TODAY
        )),
        ["x", "a", "b", "c", "z-empty"]
    );
    assert_eq!(
        row_ids(&sort_rows(&rows, &[sort("absent", "desc")], &db, TODAY)),
        ["z-empty", "c", "a", "b", "x"]
    );
}

#[test]
fn groups_membership_with_stale_ids_and_checkbox_results() {
    let db = schema(vec![
        choices("s", PropType::MultiSelect),
        PropDef {
            result: Some("checkbox".into()),
            formula: Some("1 < 2".into()),
            ..column("f", PropType::Formula)
        },
    ]);
    let rows = [
        row("first", json!({"s":["a","b","a"]})),
        row("stale", json!({"s":["old"]})),
        row("scalar", json!({"s":"a"})),
    ];
    let groups = group_rows(&rows, Some("s"), &db, TODAY, None);
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.key.as_deref(), row_ids(g.rows.iter().copied())))
            .collect::<Vec<_>>(),
        [
            (None, vec!["stale"]),
            (Some("b"), vec!["first"]),
            (Some("a"), vec!["first", "scalar"])
        ]
    );
    let groups = group_rows(&rows, Some("f"), &db, TODAY, None);
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.label.as_str(), g.rows.len()))
            .collect::<Vec<_>>(),
        [("Not checked", 0), ("Checked", 3)]
    );
}

#[test]
fn group_order_keeps_unmentioned_none_and_ignores_duplicates() {
    let db = schema(vec![choices("s", PropType::Select)]);
    let mut view = ViewDef {
        group_order: Some(vec!["a".into(), "missing".into(), "a".into()]),
        group_hidden: vec![String::new(), "a".into()],
        ..Default::default()
    };
    let rows = [row("a", json!({"s":"a"})), row("none", json!({}))];
    let groups = |view: &ViewDef| {
        group_rows(&rows, Some("s"), &db, TODAY, Some(view))
            .into_iter()
            .map(|g| (g.key, g.hidden, g.rows.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        groups(&view),
        [
            (None, true, 1),
            (Some("a".into()), true, 1),
            (Some("b".into()), false, 0)
        ]
    );
    view.group_order.as_mut().unwrap().push(String::new());
    assert_eq!(
        groups(&view),
        [
            (Some("a".into()), true, 1),
            (None, true, 1),
            (Some("b".into()), false, 0)
        ]
    );
}

#[test]
fn format_cells_uses_option_names_and_preserves_plain_values() {
    let p = choices("s", PropType::MultiSelect);
    let v = value(json!(["a", "b", "unknown", "a", ""]));
    assert_eq!(format_value(Some(&p), &v), "Amber, Blue, Amber");
    assert_eq!(format_value(None, &v), "a, b, unknown, a, ");
    assert_eq!(format_value(Some(&p), &value(json!("a"))), "");
    assert_eq!(
        format_value(
            Some(&column("c", PropType::Checkbox)),
            &value(json!("true"))
        ),
        "No"
    );
    assert_eq!(
        format_value(Some(&column("u", PropType::Url)), &value(json!(" x "))),
        " x "
    );
}

#[test]
fn date_display_range_utc_and_moment_tokens() {
    let p = PropDef {
        date_format: Some("yyyy MMM dd ddd [at] HH:mm:ss".into()),
        ..column("d", PropType::Date)
    };
    assert_eq!(
        format_value(Some(&p), &value(json!("2026-04-08/2026-04-12T11:17"))),
        "2026 Apr 08 Wed at 00:00:00 → 2026 Apr 12 Sun at 11:17:00"
    );
    assert_eq!(
        format_value(Some(&p), &value(json!("2026-04-08junk"))),
        "2026-04-08junk"
    );
    assert_eq!(
        format_value(
            Some(&column("updated", PropType::Edited)),
            &value(json!(-1))
        ),
        "1969-12-31 23:59"
    );
}

#[test]
fn numeric_styles_use_fixed_precision_and_binary_rounding() {
    let usd = PropDef {
        number_format: Some("currency".into()),
        ..column("n", PropType::Number)
    };
    for (n, want) in [
        (1.125, "$1.13"),
        (-1.005, "-$1.00"),
        (-0.001, "$0.00"),
        (12345.5, "$12,345.50"),
        (f64::INFINITY, "inf"),
    ] {
        assert_eq!(format_number(n, &usd), want);
    }
    let percent = PropDef {
        number_format: Some("percent".into()),
        ..usd.clone()
    };
    let currency = PropDef {
        currency: Some("krw".into()),
        decimals: Some(3),
        ..usd
    };
    assert_eq!(format_number(123.45678, &percent), "12,345.678%");
    assert_eq!(format_number(-5.0, &currency), "-krw 5.000");
}

#[test]
fn aggregate_display_keeps_counts_percentages_and_dates_distinct() {
    let p = PropDef {
        number_format: Some("currency".into()),
        date_format: Some("MMM d".into()),
        ..column("n", PropType::Number)
    };
    for (op, v, expected) in [
        ("countAll", json!(1.5), "1.5"),
        ("percentChecked", json!(-0.5), "-1%"),
        ("dateRange", json!(1), "1 days"),
        ("earliest", json!("2024-02-29"), "Feb 29"),
        ("showOriginal", json!(["one", "two"]), "one, two"),
        ("sum", Value::Null, ""),
    ] {
        assert_eq!(format_aggregate(op, Some(&p), &value(v)), expected);
    }
    let rollup = PropDef {
        rollup: Some(RollupDef {
            function: "sum".into(),
            ..Default::default()
        }),
        ..column("r", PropType::Rollup)
    };
    assert_eq!(format_rollup(&rollup, &PropValue::Bool(false)), "No");
}

#[test]
fn conversions_use_shown_text_but_preserve_numeric_and_boolean_cells() {
    let t = column("t", PropType::Text);
    let n = column("n", PropType::Number);
    let c = column("c", PropType::Checkbox);
    let s = choices("s", PropType::Select);
    let d = column("d", PropType::Date);
    for (from, to, raw, want) in [
        (&s, &t, json!("b"), json!("Blue")),
        (&s, &n, json!(42), json!(42)),
        (&s, &c, json!(true), json!(true)),
        (&t, &n, json!("USD -1,234.50 dollars"), json!(-1234.5)),
        (&t, &n, json!("-.5"), json!(5)),
        (&t, &n, json!("1e3"), json!(1)),
        (&t, &c, json!(" 1 "), json!(true)),
        (&t, &d, json!("2026-04-08/2026-04-12"), json!("2026-04-08")),
    ] {
        assert_eq!(convert_value(from, to, &value(raw)), value(want));
    }
}

#[test]
fn option_conversion_uses_names_and_destination_order() {
    let s = choices("s", PropType::Select);
    let m = choices("m", PropType::MultiSelect);
    let t = column("t", PropType::Text);
    let v = value(json!("Amber, BLUE, amber"));
    assert_eq!(convert_value(&t, &m, &v), value(json!(["b", "a"])));
    assert_eq!(convert_value(&t, &s, &v), value(json!("a")));
    assert_eq!(
        convert_value(&t, &s, &value(json!("unknown, Amber"))),
        PropValue::Null
    );
    let generated = options_from_values(&t, &[v, value(json!("blue, Coral"))], &mut ids());
    assert_eq!(
        generated
            .iter()
            .map(|o| (o.name.as_str(), o.color.as_str()))
            .collect::<Vec<_>>(),
        [("Amber", "gray"), ("BLUE", "brown"), ("Coral", "orange")]
    );
}

#[test]
fn relation_conversion_is_not_file_decoding() {
    let t = column("t", PropType::Text);
    let r = PropDef {
        relation: Some(RelationDef {
            reverse_of: Some("p".into()),
            ..Default::default()
        }),
        ..column("r", PropType::Relation)
    };
    let v = value(json!("[[X|Alias]], Y, Y;Z"));
    assert_eq!(
        convert_value(&t, &r, &v),
        value(json!(["[[X|Alias]]", "Y", "Y;Z"]))
    );
    assert_eq!(convert_value(&t, &r, &value(json!("  "))), value(json!([])));
}

#[test]
fn csv_cell_decoding_is_distinct_from_conversion_and_frontmatter() {
    let specs = [
        (column("n", PropType::Number), "-1,234.50", json!(-1234.5)),
        (column("n", PropType::Number), "1e3", json!(1000)),
        (column("n", PropType::Number), "$2", Value::Null),
        (column("n", PropType::Number), "Infinity", Value::Null),
        (column("c", PropType::Checkbox), "x", json!(false)),
        (column("c", PropType::Checkbox), " yEs ", json!(true)),
        (column("c", PropType::Checkbox), " ", Value::Null),
        (
            column("r", PropType::Relation),
            " [[X|Alias]] ",
            json!("[[X|Alias]]"),
        ),
        (
            choices("m", PropType::MultiSelect),
            " Amber, Blue, amber ",
            json!(["b", "a"]),
        ),
        (choices("s", PropType::Select), "b", Value::Null),
    ];
    for (prop, raw, want) in specs {
        assert_eq!(parse_cell_value(&prop, raw), value(want), "{raw}");
    }
}

#[test]
fn csv_date_parsing_has_a_valid_iso_prefix_or_an_english_month() {
    let p = column("d", PropType::Date);
    for (raw, want) in [
        ("0000-04-08suffix", json!("0000-04-08")),
        ("Apr 8, 0000", json!("2000-04-08")),
        ("8, APRIL 50", json!("1950-04-08")),
        ("Sept 1 49", json!("2049-09-01")),
        ("Apr 8 -1", json!("1999-04-08")),
        ("2024-02-29T24:00", json!("2024-02-29")),
        ("2026-02-29", Value::Null),
        ("2024-2-29", Value::Null),
        ("29/02/2024", Value::Null),
        ("Apr. 8 2026", Value::Null),
    ] {
        assert_eq!(parse_cell_value(&p, raw), value(want), "{raw}");
    }
}

#[test]
fn table_schema_keeps_header_and_option_id_order_and_reserved_spelling() {
    let header = ["Title", " ", " Name ", "Name", "name", "id", "ID", "Due"].map(str::to_owned);
    let rows = [["sky", "Blue", "", "", "", "", "", "2024-02-29"]
        .map(str::to_owned)
        .to_vec()];
    let db = database_from_table(&header, &rows, &mut ids());
    assert_eq!(
        db.properties
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect::<Vec<_>>(),
        [
            ("id1", "Column 2"),
            ("id3", "Name"),
            ("id4", "Name 2"),
            ("id5", "name 3"),
            ("id6", "id 2"),
            ("id7", "ID"),
            ("id8", "Due")
        ]
    );
    assert_eq!(
        (
            db.properties[0].options[0].id.as_str(),
            db.properties[0].options[0].name.as_str()
        ),
        ("id2", "Blue")
    );
    assert_eq!(
        db.views
            .iter()
            .map(|v| (v.kind.as_str(), v.id.as_str()))
            .collect::<Vec<_>>(),
        [("table", "id9"), ("board", "id10"), ("calendar", "id11")]
    );
}

#[test]
fn csv_inference_classifies_columns_without_borrowing_frontmatter_rules() {
    let header = ["Title".into(), "Imported".into()];
    let infer = |xs: &[&str]| {
        let rows = xs
            .iter()
            .map(|s| vec!["r".into(), (*s).into()])
            .collect::<Vec<_>>();
        database_from_table(&header, &rows, &mut ids())
            .properties
            .remove(0)
            .kind
    };
    for (input, want) in [
        (&["yes", "no"][..], PropType::Checkbox),
        (&["0", "1"], PropType::Number),
        (&["yes", "false", "ok"], PropType::Text),
        (&["a,b", "a,c"], PropType::Select),
        (&["a, b", "a, c"], PropType::MultiSelect),
        (&["a, b", "b, c", "c, d", "d, a"], PropType::Text),
        (&["a, b, c, d"; 4], PropType::MultiSelect),
        (&["[[a]]", "[[b]]", "[[a]]"], PropType::Select),
    ] {
        assert_eq!(infer(input), want, "{input:?}");
    }
    assert_eq!(infer(&[&"🗿".repeat(40)]), PropType::Select);
    assert_eq!(infer(&[&"🗿".repeat(41)]), PropType::Text);
}

#[test]
fn calcs_report_errors_per_cell_and_count_filtered_rows() {
    let db = schema(vec![
        column("t", PropType::Text),
        column("f", PropType::Formula),
    ]);
    let rows = [
        row("z", json!({"t":"U3"})),
        row("y", json!({"t":"U1"})),
        row("x", json!({"t":"U2"})),
    ];
    let view = ViewDef {
        calcs: Some(
            [
                ("title", "countAll"),
                ("t", "showOriginal"),
                ("f", "countEmpty"),
                ("missing", "bad"),
            ]
            .map(|(id, f)| (id.into(), f.into()))
            .into(),
        ),
        filters: vec![rule("t", "isNot", json!("U2"))],
        sorts: vec![sort("t", "asc")],
        ..Default::default()
    };
    let calc = calc_values(&view, &db, &rows, TODAY);
    assert_eq!(calc["title"].value, value(json!(2)));
    assert_eq!(calc["f"].value, value(json!(2)));
    assert_eq!(calc["t"].value, value(json!(["U1", "U3"])));
    assert_eq!(
        serde_json::to_value(&calc["missing"]).unwrap(),
        json!({"function":"bad","value":null,"text":"","error":"There is no property missing"})
    );
    assert_eq!(
        serde_json::to_value(&calc["title"]).unwrap(),
        json!({"function":"countAll","value":2.0,"text":"2"})
    );
}

#[test]
fn chart_groups_options_checkboxes_dates_and_per_item_text() {
    let db = schema(vec![
        choices("s", PropType::MultiSelect),
        column("c", PropType::Checkbox),
        column("d", PropType::Date),
        column("t", PropType::Text),
    ]);
    let rows = [
        row(
            "first",
            json!({"s":["a","a","b"],"c":true,"d":"2024-02-29/2024-04-01","t":["Z2","Z2","Z10"]}),
        ),
        row(
            "second",
            json!({"s":"stale","c":"true","d":"2024-02-30","t":"z2"}),
        ),
        row("third", json!({"s":"b","d":"2024-01-31T12:00","t":0})),
    ];
    let cases = [
        ("s", vec![("No s", 1), ("Blue", 2), ("Amber", 1)]),
        ("c", vec![("Not checked", 2), ("Checked", 1)]),
        ("d", vec![("No d", 1), ("2024-01", 1), ("2024-02", 1)]),
        ("t", vec![("0", 1), ("Z2", 1), ("z2", 1), ("Z10", 1)]),
    ];
    for (x, want) in cases {
        let series = chart_series(&chart(x, "countAll", None), &db, &rows, TODAY).unwrap();
        assert_eq!(
            series
                .points
                .iter()
                .map(|p| (p.label.as_str(), p.count))
                .collect::<Vec<_>>(),
            want
        );
    }
}

#[test]
fn chart_distinguishes_empty_groups_from_zero_values() {
    let db = schema(vec![
        choices("s", PropType::Select),
        column("n", PropType::Number),
    ]);
    let rows = [
        row("one", json!({"s":"a","n":1})),
        row("two", json!({"s":"a","n":-1})),
    ];
    let mut view = chart("s", "sum", Some("n"));
    view.chart.as_mut().unwrap().sort = "value".into();
    let points = chart_series(&view, &db, &rows, TODAY).unwrap().points;
    assert_eq!(
        points
            .iter()
            .map(|p| (p.key.as_deref(), p.value.clone(), p.count))
            .collect::<Vec<_>>(),
        [
            (Some("a"), value(json!(0)), 2),
            (Some("b"), PropValue::Null, 0)
        ]
    );
    view.chart.as_mut().unwrap().hide_empty = true;
    let points = chart_series(&view, &db, &rows, TODAY).unwrap().points;
    assert_eq!(
        points.iter().map(|p| p.key.as_deref()).collect::<Vec<_>>(),
        [Some("a")]
    );
}

#[test]
fn chart_preserves_errors_and_point_order() {
    let db = schema(vec![
        choices("s", PropType::Select),
        column("t", PropType::Text),
    ]);
    let rows = [
        row("z", json!({"s":"a","t":"U3"})),
        row("y", json!({"s":"a","t":"U1"})),
        row("x", json!({"s":"a","t":"U2"})),
    ];
    for (x, f, y, expected) in [
        ("missing", "bad", Some("s"), "There is no property missing"),
        ("s", "bad", Some("missing"), "bad is not a calculation"),
        ("s", "sum", None, "sum needs a property to calculate over"),
        (
            "s",
            "sum",
            Some("t"),
            "sum is not available for a text property",
        ),
    ] {
        assert_eq!(
            chart_series(&chart(x, f, y), &db, &rows, TODAY).unwrap_err(),
            expected
        );
    }
    assert!(
        chart_series(&chart("t", "sum", Some("t")), &db, &[], TODAY)
            .unwrap()
            .points
            .is_empty()
    );
    let mut view = chart("s", "showOriginal", Some("t"));
    view.chart.as_mut().unwrap().sort = "value".into();
    view.filters = vec![rule("t", "isNot", json!("U2"))];
    view.sorts = vec![sort("t", "asc")];
    let points = chart_series(&view, &db, &rows, TODAY).unwrap().points;
    assert_eq!(points[0].label, "Blue");
    assert_eq!(points[1].rows, ["y", "z"]);
    assert_eq!(points[1].value, value(json!(["U1", "U3"])));
}

fn sub_schema(target: Option<&str>) -> DatabaseDef {
    DatabaseDef {
        sub_items: Some("parent".into()),
        ..schema(vec![PropDef {
            relation: Some(RelationDef {
                database: target.map(str::to_owned),
                limit: Some(1),
                reverse_of: None,
            }),
            ..column("parent", PropType::Relation)
        }])
    }
}

#[test]
fn sub_item_parent_resolution_is_scoped_to_the_database() {
    let local = sub_schema(None);
    let mut outside = page("ext", Some("elsewhere"));
    outside.title = "External".into();
    let state = workspace([
        host("db", local.clone()),
        host("elsewhere", schema(vec![])),
        outside,
        row(
            "Child",
            json!({"parent":["not found", "[[Parent|Alias]]", "External"]}),
        ),
        row("Parent", json!({})),
        row("ForeignOnly", json!({"parent":["External"]})),
    ]);
    assert_eq!(
        sub_item_parents(&state, "db", &local),
        [("Child".into(), "Parent".into())].into()
    );
    assert!(sub_item_parents(&state, "db", &sub_schema(Some("elsewhere"))).is_empty());
}

#[test]
fn sub_item_tree_promotes_hidden_parents_and_cycle_members() {
    let def = sub_schema(Some("db"));
    let state = workspace([
        host("db", def.clone()),
        row("a", json!({"parent":["b"]})),
        row("b", json!({"parent":["a"]})),
        row("c", json!({"parent":["a"]})),
        row("d", json!({"parent":["c"]})),
        row("e", json!({"parent":["e"]})),
    ]);
    let visible = ["d", "e", "a", "c", "alien", "a"].map(str::to_owned);
    let tree = sub_item_tree(&state, "db", &def, Some(&visible));
    assert_eq!(
        tree.iter()
            .map(|n| (
                n.id.as_str(),
                n.parent.as_deref(),
                n.depth,
                n.children,
                n.cyclic
            ))
            .collect::<Vec<_>>(),
        [
            ("e", None, 0, 0, true),
            ("a", None, 0, 1, true),
            ("c", Some("a"), 1, 1, false),
            ("d", Some("c"), 2, 0, false),
            ("alien", None, 0, 0, false)
        ]
    );
    let bridge_node: sub_items::SubItemNode = serde_json::from_value(
        json!({"id":"c","parent":"a","depth":1,"children":1,"cyclic":false}),
    )
    .unwrap();
    assert_eq!(tree[2], bridge_node);
    let tree = sub_item_tree(&state, "db", &def, Some(&["d".into(), "a".into()]));
    assert_eq!(
        (tree[0].id.as_str(), tree[0].parent.as_deref()),
        ("d", None)
    );
}

#[test]
fn cycle_guard_does_not_confuse_an_existing_cycle_with_a_new_one() {
    let parents = [
        ("a".into(), "b".into()),
        ("b".into(), "a".into()),
        ("c".into(), "a".into()),
    ]
    .into();
    assert!(would_cycle_in(&parents, "a", "c"));
    assert!(would_cycle_in(&parents, "missing", "missing"));
    assert!(!would_cycle_in(&parents, "c", "a"));
    assert!(!would_cycle_in(&parents, "missing", "b"));
}

#[test]
fn unclaimed_keys_keep_first_spelling_and_order_and_skip_noncolumns() {
    let rows = [
        extras(
            "a",
            json!({"title":"managed","Title":"custom"," id ":3,"cssclasses":["wide"],"early":{},"zero":0,"FoRmUlA":"skip","note":"a","empty":null}),
        ),
        extras("b", json!({"Note":"b","early":true,"last":false})),
    ];
    assert_eq!(
        unclaimed_keys(&schema(vec![column("formula", PropType::Formula)]), &rows),
        ["Title", "zero", "note", "empty", "last"]
    );
}

#[test]
fn frontmatter_inference_checks_json_shape_before_cardinality() {
    for (v, want) in [
        (json!([[], ["[[p]]"], "[[q]]"]), Some(PropType::Relation)),
        (json!([[1], false]), Some(PropType::MultiSelect)),
        (json!([[{"n":1}],["a"]]), None),
        (json!([true, null, false]), Some(PropType::Checkbox)),
        (json!(["2024-02-30T25:99"]), Some(PropType::Date)),
        (json!(["2024-02-29T12:00junk"]), Some(PropType::Text)),
        (json!(["\t"]), Some(PropType::Date)),
        (json!(["HTTPS:///a"]), Some(PropType::Url)),
        (json!(["A", "a", "b", "B"]), Some(PropType::Select)),
        (json!(["A", "b"]), Some(PropType::Text)),
        (json!(vec!["🗿".repeat(21); 4]), Some(PropType::Text)),
    ] {
        assert_eq!(
            infer_frontmatter_type(&v.as_array().unwrap().iter().collect::<Vec<_>>()),
            want,
            "{v}"
        );
    }
}

#[test]
fn adoption_claims_only_exact_or_first_folded_key_and_preserves_incompatible_data() {
    let db = schema(vec![
        column("Num", PropType::Number),
        column("Text", PropType::Text),
        column("Date", PropType::Date),
        column("keep", PropType::Formula),
    ]);
    let row = extras(
        "a",
        json!({"num":9,"Num":7,"NUM":10,"text":null,"DAtE":"April 30", "Date":"April 30","keep":"uncalc"}),
    );
    let row = RowFields {
        properties: [("Text".into(), value(json!("existing")))].into(),
        ..row
    };
    let changed = adopt_rows(&db, &[row], &mut ids(), &[]).rows.remove(0);
    assert_eq!(
        serde_json::to_value(&changed.properties).unwrap(),
        json!({"Num":7.0,"Text":"existing"})
    );
    assert_eq!(
        Value::Object(changed.extra),
        json!({"num":9,"NUM":10,"DAtE":"April 30","Date":"April 30","keep":"uncalc"})
    );
}

#[test]
fn adoption_appends_columns_then_options_and_returns_changed_rows_only() {
    let mut db = schema(vec![choices("s", PropType::Select)]);
    db.views.push(ViewDef {
        properties: Some(vec!["s".into()]),
        ..Default::default()
    });
    let rows = [
        extras(
            "changed",
            json!({"s":"b","Many":["one","two","one"],"X":null}),
        ),
        extras("ignore", json!({"nested":{}})),
    ];
    let result = adopt_rows(
        &db,
        &rows,
        &mut ids(),
        &["Many".into(), "X".into(), "nested".into()],
    );
    assert_eq!(result.database.views[0].properties, db.views[0].properties);
    assert_eq!(
        result
            .database
            .properties
            .iter()
            .map(|p| (p.id.as_str(), p.options.last().map(|o| o.id.as_str())))
            .collect::<Vec<_>>(),
        [("s", Some("id3")), ("id1", Some("id5")), ("id2", None)]
    );
    assert_eq!(
        result
            .rows
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["changed"]
    );
    assert_eq!(
        serde_json::to_value(&result.rows[0].properties).unwrap(),
        json!({"s":"id3","id1":["id4","id5"]})
    );
}

#[test]
fn release_uses_vault_values_and_preserves_extra() {
    let db = schema(vec![
        choices("s", PropType::MultiSelect),
        column("note", PropType::Number),
        column("flag", PropType::Checkbox),
        column("links", PropType::Relation),
        column("computed", PropType::Formula),
    ]);
    let fields = row(
        "a",
        json!({"s":["b","stale"],"note":9,"flag":false,"links":["X","[[Y]]"],"computed":"discard"}),
    );
    let out = release_row(
        &fields.properties,
        json!({"Note":1}).as_object().unwrap(),
        &db,
    );
    assert_eq!(
        Value::Object(out),
        json!({"Note":1,"s":["Blue"],"links":["[[X]]","[[[[Y]]]]"]})
    );
}

#[test]
fn move_projects_by_property_name_not_source_id() {
    let make = |prop_id: &str| {
        let mut p = choices(prop_id, PropType::Select);
        p.name = "Status".into();
        p.options[0].id = format!("blue-{prop_id}");
        schema(vec![p])
    };
    let member = row(
        "row",
        json!({"from":"blue-from","orphan":"not transferred"}),
    );
    let state = workspace([host("db", make("from")), host("dest", make("to")), member]);
    let result = fields_for_move(&state.pages, "row", Some("dest"), &mut ids()).unwrap();
    assert!(result.database.is_none());
    assert_eq!(
        serde_json::to_value(result.fields.properties).unwrap(),
        json!({"to":"blue-to"})
    );
    assert!(result.fields.extra.is_empty());
    assert!(fields_for_move(&state.pages, "row", Some("db"), &mut ids()).is_none());
}

#[test]
fn database_from_subpages_uses_child_order_and_remints_fallback_views() {
    let sub = |id: &str, order: &str, extra: Value| PageMeta {
        order_key: Some(order.into()),
        extra: extra.as_object().unwrap().clone(),
        ..page(id, Some("root"))
    };
    let state = workspace([
        page("root", None),
        sub("b", "c", json!({"Later":1})),
        sub("a", "a", json!({"First":true})),
        PageMeta {
            trashed_at: Some(1.0),
            ..sub("gone", "b", json!({"Omitted":true}))
        },
    ]);
    let result = database_from_subpages(&state.pages, "root", &mut ids(), default_database);
    assert_eq!(
        result
            .database
            .properties
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["First", "Later"]
    );
    assert_eq!(
        result
            .rows
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    let fallback = database_from_subpages(&state.pages, "a", &mut ids(), default_database);
    assert!(fallback.rows.is_empty());
    assert_eq!(
        fallback
            .database
            .views
            .iter()
            .map(|v| v.id.as_str())
            .collect::<Vec<_>>(),
        ["id9", "id10", "id11"]
    );
}

#[test]
fn synthetic_tracker_keeps_both_views_and_board_counts() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/vaults/tracker/input");
    let scan = basa_vault::scan::scan(&root).unwrap();
    let state = load(&scan, &PathIndex::default(), &mut ids()).state;
    let page = state
        .pages
        .values()
        .find(|p| p.path == "Opportunities.md")
        .unwrap();
    let db = page.database.as_ref().unwrap();
    let rows: Vec<_> = rows_of(&state, &page.id).into_iter().cloned().collect();
    assert_eq!(
        (db.properties.len(), rows.len(), db.views.len()),
        (34, 12, 2)
    );
    let fx = Formulas::in_workspace(&state, &page.id, db, "2026-11-15");
    let mut counts = Vec::new();
    for view in &db.views {
        let shown = visible_rows_with(&fx, &rows, view);
        counts.push((view.kind.as_str(), view.name.as_str(), shown.len()));
        if view.kind == "board" {
            let groups = group_rows_with(&fx, &shown, view.group_by.as_deref(), Some(view));
            assert_eq!(
                groups
                    .iter()
                    .map(|g| (g.label.as_str(), g.rows.len()))
                    .collect::<Vec<_>>(),
                [
                    ("No status", 0),
                    ("Researching", 3),
                    ("Applied", 3),
                    ("Interview", 2),
                    ("Offer", 2),
                    ("Closed", 2)
                ]
            );
        }
    }
    assert_eq!(
        counts,
        [
            ("table", "All opportunities", 12),
            ("board", "By status", 12)
        ]
    );
}
