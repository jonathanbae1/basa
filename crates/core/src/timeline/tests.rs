use super::*;
use crate::model::{RelationDef, RollupDef};
use serde_json::json;

fn day(text: &str) -> Day {
    day_number(text).unwrap()
}
fn span(start: Day, end: Day) -> Span {
    Span { start, end }
}
fn dates(start: &str, end: &str) -> Span {
    span(day(start), day(end))
}
fn read(start: Value, end: Value, separate: bool) -> Option<Span> {
    span_of(&start, &end, separate, &Utc)
}
fn prop(id: &str, kind: PropType) -> PropDef {
    PropDef {
        id: id.into(),
        name: id.into(),
        kind,
        ..Default::default()
    }
}
fn row(id: &str) -> PageMeta {
    PageMeta::new(id.into(), Some("db".into()), format!("DB/{id}.md"))
}

#[test]
fn day_number_refuses_years_under_100() {
    for key in ["0000-12-31", "0001-01-01", "0099-12-31"] {
        assert_eq!(day_number(key), None);
    }
    assert_eq!(day("0100-01-01"), -683_003);
    assert_eq!(day("1970-01-01"), 0);
}

#[test]
fn day_number_accepts_only_ten_ascii_characters() {
    for key in [
        "٢٠٢٦-٠٤-٠٥",
        "２０２６-０４-０５",
        "2026-4-5",
        "20260405",
        "2026-04-05 ",
        "2026-04-05T00:00",
        "2026-13-01",
        "2026-01-00",
        "2026-04-31",
        "1900-02-29",
        "2100-02-29",
        "2023-02-29",
    ] {
        assert_eq!(day_number(key), None, "{key}");
    }
    assert_eq!(day("2000-02-29"), 11016);
    assert_eq!(day("2024-02-29"), 19782);
}

#[test]
fn day_key_pads_years_and_prints_extended_years_as_javascript_did() {
    for (number, key) in [
        (0, "1970-01-01"),
        (-719_163, "0000-12-31"),
        (-719_162, "0001-01-01"),
        (2_932_896, "9999-12-31"),
        (2_932_897, "+010000-01"),
        (-800_000, "-000221-09"),
        (-100_000_000, "-271821-04"),
        (100_000_000, "+275760-09"),
    ] {
        assert_eq!(day_key(number).as_deref(), Ok(key));
    }
    assert!(day_key(100_000_001).is_err());
}

#[test]
fn day_of_millis_uses_the_offset_at_the_instant() {
    struct FallBack;
    impl Calendar for FallBack {
        fn utc_offset_minutes(&self, ms: f64) -> f64 {
            if ms < -1_000.0 { 60.0 } else { 0.0 }
        }
    }
    assert_eq!(day_of_millis(-2_000.0, &FallBack), Some(0));
    assert_eq!(day_of_millis(-1_000.0, &FallBack), Some(-1));
    assert_eq!(day_of_millis(0.0, &Utc), Some(0));
    assert_eq!(day_of_millis(-1.0, &Utc), Some(-1));
    assert_eq!(day_of_millis(-62_135_596_800_000.0, &Utc), Some(-719_162));
    for ms in [f64::NAN, f64::INFINITY, 8.64e15 + 1.0] {
        assert_eq!(day_of_millis(ms, &Utc), None);
    }
}

#[test]
fn day_of_millis_refuses_a_local_day_outside_the_calendar() {
    let earliest = -(DATE_LIMIT as f64 * DAY_MS);
    assert_eq!(day_of_millis(earliest, &FixedOffset(-840.0)), None);
    assert_eq!(
        span_of(&json!(earliest), &Value::Null, false, &FixedOffset(-840.0)),
        None
    );
}

#[test]
fn span_of_is_one_day_for_a_day_and_both_days_of_a_range() {
    assert_eq!(
        read(json!("2026-11-10"), Value::Null, false),
        Some(span(20767, 20767))
    );
    assert_eq!(
        read(json!("2026-11-10/2026-11-14"), Value::Null, false),
        Some(span(20767, 20771))
    );
}

#[test]
fn span_of_runs_to_the_end_property_day() {
    assert_eq!(
        read(json!("2026-11-10/2026-11-14"), json!("2026-11-12"), true),
        Some(span(20767, 20769))
    );
    assert_eq!(
        read(json!("2026-11-10/2026-11-14"), Value::Null, true),
        Some(span(20767, 20767))
    );
}

#[test]
fn span_of_reads_an_end_before_the_start_as_one_day() {
    assert_eq!(
        read(json!("2026-11-10/2026-11-02"), Value::Null, false),
        Some(span(20767, 20767))
    );
    assert_eq!(
        read(json!("2026-11-10"), json!("2026-11-02"), true),
        Some(span(20767, 20767))
    );
}

#[test]
fn span_of_has_no_bar_without_a_start_day_and_drops_a_time() {
    for bad in [
        Value::Null,
        json!(false),
        json!("not a date"),
        json!("2026-02-30"),
        json!({"error": "bad"}),
        json!("1700000000000"),
    ] {
        assert_eq!(read(bad, json!("2026-11-12"), true), None);
    }
    assert_eq!(
        read(json!("2026-11-10T09:30"), Value::Null, false),
        Some(span(20767, 20767))
    );
}

#[test]
fn span_of_reads_a_moment_in_the_local_calendar() {
    let calendar = FixedOffset(540.0);
    assert_eq!(
        span_of(
            &json!(1_794_279_600_000_i64),
            &Value::Null,
            false,
            &calendar
        ),
        Some(span(20767, 20767))
    );
    assert_eq!(
        span_of(
            &json!(1_794_353_400_000_i64),
            &Value::Null,
            false,
            &calendar
        ),
        Some(span(20768, 20768))
    );
}

#[test]
fn span_of_reads_the_first_part_trimmed() {
    assert_eq!(
        read(
            json!("\u{feff}2026-04-05 / 2026-04-07xyz"),
            Value::Null,
            false
        ),
        Some(span(20548, 20550))
    );
    assert_eq!(read(json!("\u{85}2026-04-05"), Value::Null, false), None);
}

#[test]
fn span_of_ignores_a_third_part() {
    assert_eq!(
        read(json!("2026-04-05/2026-04-07/x"), Value::Null, false),
        Some(span(20548, 20550))
    );
    assert_eq!(
        read(json!("2026-04-05//2026-04-07"), Value::Null, false),
        Some(span(20548, 20548))
    );
}

#[test]
fn span_of_takes_the_first_element_of_a_list() {
    assert_eq!(
        read(json!(["2026-04-05", "2026-04-07"]), Value::Null, false),
        Some(span(20548, 20548))
    );
    assert_eq!(read(json!([1]), Value::Null, false), Some(span(0, 0)));
    assert_eq!(read(json!([]), Value::Null, false), None);
}

#[test]
fn span_of_reads_an_end_given_as_a_moment() {
    assert_eq!(
        read(json!("2026-11-10"), json!(1_794_744_000_000_i64), true),
        Some(span(20767, 20772))
    );
    assert_eq!(
        read(json!("2026-11-10"), json!("1794744000000"), true),
        Some(span(20767, 20767))
    );
}

#[test]
fn span_of_end_cell_with_a_range_uses_its_first_part() {
    assert_eq!(
        read(json!("2026-11-10"), json!(["2026-11-15/2026-11-20"]), true),
        Some(span(20767, 20772))
    );
    assert_eq!(
        read(json!("2026-11-10"), json!("x/2026-11-15"), true),
        Some(span(20767, 20767))
    );
}

#[test]
fn date_value_takes_a_formula_cell_and_ignores_an_error() {
    let row = row("a");
    let property = prop("formula", PropType::Formula);
    let values =
        |value| Computed::from([("a".into(), BTreeMap::from([("formula".into(), value)]))]);
    assert_eq!(
        date_value(&row, &property, Some(&values(json!("2026-11-10")))),
        json!("2026-11-10")
    );
    assert_eq!(
        date_value(&row, &property, Some(&values(json!({"error": "bad"})))),
        Value::Null
    );
}

#[test]
fn date_value_by_property_type() {
    let mut row = row("a");
    row.updated_at = 32.0;
    row.properties
        .insert("relation".into(), PropValue::List(vec!["linked".into()]));
    let values = Computed::from([(
        "a".into(),
        BTreeMap::from([("rollup".into(), json!(false))]),
    )]);
    assert_eq!(
        date_value(&row, &prop("rollup", PropType::Rollup), Some(&values)),
        json!(false)
    );
    let reverse = PropDef {
        relation: Some(RelationDef {
            reverse_of: Some("fwd".into()),
            ..Default::default()
        }),
        ..prop("relation", PropType::Relation)
    };
    assert_eq!(date_value(&row, &reverse, Some(&values)), json!(["linked"]));
    assert_eq!(
        date_value(&row, &prop("edited", PropType::Edited), None),
        json!(32.0)
    );
    assert_eq!(
        date_value(&row, &prop("date", PropType::Date), None),
        Value::Null
    );
}

#[test]
fn date_value_ignores_computed_for_created() {
    let mut row = row("a");
    row.created_at = 45.0;
    let values = Computed::from([(
        "a".into(),
        BTreeMap::from([("created".into(), json!(false))]),
    )]);
    assert_eq!(
        date_value(&row, &prop("created", PropType::Created), Some(&values)),
        json!(45.0)
    );
}

#[test]
fn timeline_props_end_needs_a_start() {
    let db = DatabaseDef {
        properties: vec![prop("a", PropType::Text), prop("b", PropType::Date)],
        ..Default::default()
    };
    let mut view = ViewDef {
        end_prop: Some("b".into()),
        ..Default::default()
    };
    assert_eq!(timeline_props(&db, &view), (None, None));
    view.date_prop = Some("a".into());
    assert_eq!(
        timeline_props(&db, &view),
        (Some(&db.properties[0]), Some(&db.properties[1]))
    );
    view.end_prop = Some("a".into());
    assert_eq!(
        timeline_props(&db, &view),
        (Some(&db.properties[0]), Some(&db.properties[0]))
    );
}

#[test]
fn drag_span_moves_a_bar_with_its_length_kept() {
    assert_eq!(
        drag_span(span(20767, 20771), DragMode::Move, 3),
        span(20770, 20774)
    );
    assert_eq!(
        drag_span(span(20767, 20771), DragMode::Move, -10),
        span(20757, 20761)
    );
}

#[test]
fn drag_span_resizes_one_edge_and_stops_at_the_other() {
    let task = span(20767, 20771);
    for (mode, shift, expected) in [
        (DragMode::Start, -2, span(20765, 20771)),
        (DragMode::End, 5, span(20767, 20776)),
        (DragMode::Start, 30, span(20771, 20771)),
        (DragMode::parse("other"), -30, span(20767, 20767)),
    ] {
        assert_eq!(drag_span(task, mode, shift), expected);
    }
}

#[test]
fn days_for_snaps_the_pointer_to_whole_days_at_the_zoom_width() {
    for (dx, zoom, expected) in [
        (93.0, Zoom::Day, 2),
        (21.0, Zoom::Day, 0),
        (22.0, Zoom::Day, 1),
        (-22.0, Zoom::Day, 0),
        (-66.0, Zoom::Day, -1),
        (-70.4, Zoom::Day, -2),
        (60.0, Zoom::Month, 10),
    ] {
        assert_eq!(days_for(dx, zoom), expected);
    }
}

#[test]
fn span_values_single_day_or_range_without_an_end_property() {
    let start = prop("from", PropType::Date);
    for (to, value) in [
        (20767, "2026-11-10"),
        (20771, "2026-11-10/2026-11-14"),
        (20766, "2026-11-10/2026-11-09"),
    ] {
        assert_eq!(
            span_values(span(20767, to), &start, None)["from"],
            PropValue::Text(value.into())
        );
    }
}

#[test]
fn span_values_writes_both_properties_as_single_days() {
    let a = prop("from", PropType::Date);
    let b = prop("to", PropType::Date);
    assert_eq!(
        json!(span_values(span(20767, 20771), &a, Some(&b))),
        json!({"from": "2026-11-10", "to": "2026-11-14"})
    );
    assert_eq!(
        json!(span_values(span(20767, 20771), &a, Some(&a))),
        json!({"from": "2026-11-14"})
    );
}

#[test]
fn drop_command_is_one_set_properties_for_both_properties() {
    let cmd = drop_command(
        "r",
        span(20767, 20771),
        &prop("from", PropType::Date),
        Some(&prop("to", PropType::Date)),
        42.0,
    );
    assert_eq!(
        json!(cmd),
        json!({"type": "page.setProperties", "id": "r", "values": {"from": "2026-11-10", "to": "2026-11-14"}, "now": 42.0})
    );
}

#[test]
fn can_drag_only_stored_date_properties() {
    let date = prop("date", PropType::Date);
    assert!(can_drag(Some(&date), None));
    assert!(can_drag(Some(&date), Some(&date)));
    assert!(!can_drag(None, None));
    for kind in [
        PropType::Formula,
        PropType::Created,
        PropType::Edited,
        PropType::Rollup,
    ] {
        let p = prop("other", kind);
        assert!(!can_drag(Some(&p), None));
        assert!(!can_drag(Some(&date), Some(&p)));
    }
}

#[test]
fn unit_start_week_on_monday_quarter_on_first_month() {
    let wednesday = day("2026-11-11");
    assert_eq!(unit_start(wednesday, Zoom::Week), day("2026-11-09"));
    assert_eq!(unit_start(wednesday, Zoom::Quarter), day("2026-10-01"));
}

#[test]
fn unit_start_keeps_the_first_centuries_on_their_own_days() {
    let jan1 = -719_162;
    assert_eq!(unit_start(jan1 + 15, Zoom::Month), jan1);
    assert_eq!(unit_start(jan1 + 40, Zoom::Year), jan1);
}

fn assert_range(bars: &[Span], zoom: Zoom, first: &str, last: &str, clamped: bool) {
    assert_eq!(
        axis_range(bars, day("2026-11-16"), zoom),
        AxisRange {
            first: day(first),
            last: day(last),
            clamped
        }
    );
}

#[test]
fn axis_range_covers_every_bar_and_today_in_whole_units() {
    assert_range(
        &[dates("2026-03-05", "2026-04-20")],
        Zoom::Month,
        "2026-02-01",
        "2026-12-31",
        false,
    );
}

#[test]
fn axis_range_cuts_a_wide_range_to_a_window_round_today() {
    let far = dates("9999-01-01", "9999-01-01");
    assert_range(&[far], Zoom::Day, "2024-02-22", "2029-08-10", true);
    assert_range(&[far], Zoom::Month, "1950-05-01", "2103-05-31", true);
}

#[test]
fn axis_range_pads_each_zoom() {
    for (zoom, first, last) in [
        (Zoom::Day, "2026-11-13", "2026-11-19"),
        (Zoom::Week, "2026-11-09", "2026-11-29"),
        (Zoom::Month, "2026-10-01", "2026-12-31"),
        (Zoom::Quarter, "2026-07-01", "2027-03-31"),
        (Zoom::Year, "2026-01-01", "2027-12-31"),
    ] {
        assert_range(&[], zoom, first, last, false);
    }
}

#[test]
fn axis_range_clamps_at_the_threshold_and_not_before() {
    for (zoom, threshold) in Zoom::ALL
        .into_iter()
        .zip([1990, 13958, 55846, 177_524, 728_180])
    {
        assert!(
            !axis_range(&[span(1 - threshold, 0)], 0, zoom).clamped,
            "{zoom:?}"
        );
        assert!(
            axis_range(&[span(-threshold, 0)], 0, zoom).clamped,
            "{zoom:?}"
        );
    }
}

#[test]
fn axis_of_has_a_tick_per_unit_as_wide_as_the_unit() {
    let axis = axis_of(day("2026-11-01"), day("2027-01-31"), Zoom::Month);
    assert_eq!(
        axis.ticks
            .iter()
            .map(|t| (t.date.year, t.date.month, t.date.day, t.days))
            .collect::<Vec<_>>(),
        [(2026, 11, 1, 30), (2026, 12, 1, 31), (2027, 1, 1, 31),]
    );
    assert_eq!(
        axis.groups
            .iter()
            .filter_map(|t| t.label.as_deref())
            .collect::<Vec<_>>(),
        ["2026", "2027"]
    );
}

#[test]
fn axis_of_gives_no_ticks_over_the_cap_at_every_zoom() {
    let start = std::time::Instant::now();
    for zoom in Zoom::ALL {
        let axis = axis_of(-719_162, 2_932_896, zoom);
        assert!(axis.truncated && axis.ticks.is_empty() && axis.groups.is_empty());
    }
    assert!(start.elapsed() < std::time::Duration::from_millis(200));
}

#[test]
fn axis_of_stops_at_the_cap_and_draws_a_range_just_inside_it_whole() {
    let first = day("2026-01-01");
    assert_eq!(axis_of(first, first + 1999, Zoom::Day).ticks.len(), 2000);
    assert!(axis_of(first, first + 2000, Zoom::Day).truncated);
}

#[test]
fn axis_styles_and_plain_texts_per_zoom() {
    let date = day("2026-11-11");
    for (zoom, style, label, group_style) in [
        (
            Zoom::Day,
            LabelStyle::Plain,
            Some("11"),
            Some(LabelStyle::MonthYearLong),
        ),
        (
            Zoom::Week,
            LabelStyle::MonthDayShort,
            None,
            Some(LabelStyle::MonthYearLong),
        ),
        (
            Zoom::Month,
            LabelStyle::MonthShort,
            None,
            Some(LabelStyle::Plain),
        ),
        (
            Zoom::Quarter,
            LabelStyle::Plain,
            Some("Q4"),
            Some(LabelStyle::Plain),
        ),
        (Zoom::Year, LabelStyle::Plain, Some("2026"), None),
    ] {
        let axis = axis_of(date, date, zoom);
        assert_eq!(axis.ticks[0].style, style);
        assert_eq!(axis.ticks[0].label.as_deref(), label);
        assert_eq!(axis.groups.first().map(|g| g.style), group_style);
    }
}

#[test]
fn axis_groups_start_at_the_month_of_first() {
    let axis = axis_of(day("2026-04-01"), day("2026-04-12"), Zoom::Week);
    assert_eq!(axis.ticks[0].day, day("2026-03-30"));
    assert_eq!(axis.groups.len(), 1);
    assert_eq!(axis.groups[0].day, day("2026-04-01"));
    let reversed = axis_of(day("2026-11-20"), day("2026-11-10"), Zoom::Day);
    assert!(reversed.ticks.is_empty());
    assert_eq!(reversed.groups[0].day, day("2026-11-01"));
    let aligned = axis_of(day("2026-12-04"), day("2026-12-01"), Zoom::Week);
    assert_eq!(aligned.ticks[0].day, day("2026-11-30"));
    assert_eq!(aligned.groups[0].day, day("2026-12-01"));
}

#[test]
fn axis_truncates_by_raw_days() {
    let sunday = day("2026-11-08");
    let last = sunday + 13_999;
    let edge = axis_of(sunday, last, Zoom::Week);
    assert!(!edge.truncated);
    assert_eq!(edge.ticks.len(), 2000);
    assert_eq!(
        edge.ticks.last().unwrap().day,
        unit_start(last, Zoom::Week) - 7
    );
    assert!(axis_of(sunday, sunday + 14_000, Zoom::Week).truncated);
    assert!(axis_of(0, 56_000, Zoom::Month).truncated);
}

#[test]
fn axis_ticks_carry_the_civil_date_of_their_unit() {
    let first = day("2026-11-10");
    assert_eq!(
        axis_of(first, first, Zoom::Week).ticks[0].date,
        Civil {
            year: 2026,
            month: 11,
            day: 9
        }
    );
    assert_eq!(
        axis_of(first, first, Zoom::Month).ticks[0].date,
        Civil {
            year: 2026,
            month: 11,
            day: 1
        }
    );
    let axis = axis_of(-719_165, -719_155, Zoom::Month);
    assert_eq!(
        axis.ticks[0].date,
        Civil {
            year: 0,
            month: 12,
            day: 1
        }
    );
    assert_eq!(
        axis.ticks[1].date,
        Civil {
            year: 1,
            month: 1,
            day: 1
        }
    );
}

#[test]
fn axis_year_labels_before_year_one() {
    let labels: Vec<_> = axis_of(-720_000, -719_155, Zoom::Year)
        .ticks
        .into_iter()
        .filter_map(|t| t.label)
        .collect();
    assert_eq!(&labels[labels.len() - 3..], ["-1", "0", "1"]);
}

fn install_database(state: &mut WorkspaceState, database: &DatabaseDef) {
    let mut page = PageMeta::new("db".into(), None, "DB.md".into());
    page.kind = crate::model::PageKind::Database;
    page.database = Some(database.clone());
    state.pages.insert(page.id.clone(), page);
}

#[test]
fn clamp_span_cuts_to_the_window() {
    for (before, after) in [
        (span(5, 50), span(10, 40)),
        (span(100, 120), span(40, 40)),
        (span(-9, -3), span(10, 10)),
        (span(12, 20), span(12, 20)),
        (span(50, 5), span(40, 10)),
    ] {
        assert_eq!(clamp_span(before, 10, 40), after);
    }
    assert_eq!(clamp_span(span(5, 50), 40, 10), span(10, 10));
}

fn graph(links: &[(&str, PropValue)]) -> (WorkspaceState, DatabaseDef) {
    let p = PropDef {
        relation: Some(RelationDef {
            database: Some("db".into()),
            ..Default::default()
        }),
        ..prop("blocks", PropType::Relation)
    };
    let db = DatabaseDef {
        properties: vec![p],
        dependencies: Some("blocks".into()),
        ..Default::default()
    };
    let mut state = WorkspaceState::default();
    install_database(&mut state, &db);
    for (id, value) in links {
        let mut row = row(id);
        row.title = id.to_uppercase();
        row.properties.insert("blocks".into(), value.clone());
        state.pages.insert(row.id.clone(), row);
    }
    (state, db)
}

fn edges(state: &WorkspaceState, db: &DatabaseDef, rows: &[&str]) -> Vec<(String, String)> {
    dependency_edges(
        state,
        db,
        &rows.iter().map(|id| &state.pages[*id]).collect::<Vec<_>>(),
    )
    .into_iter()
    .map(|edge| (edge.from, edge.to))
    .collect()
}

fn link_list(links: &[&str]) -> PropValue {
    PropValue::List(links.iter().map(|s| (*s).into()).collect())
}

#[test]
fn dependency_edges_run_from_each_blocker_to_the_row_it_blocks() {
    let (state, db) = graph(&[
        ("a", PropValue::Null),
        ("b", link_list(&["[[A]]"])),
        ("c", link_list(&["B", "missing", "A"])),
    ]);
    assert_eq!(
        edges(&state, &db, &["a", "b", "c"]),
        [
            ("a".into(), "b".into()),
            ("b".into(), "c".into()),
            ("a".into(), "c".into())
        ]
    );
    assert!(edges(&state, &db, &["b"]).is_empty());
}

#[test]
fn dependency_edges_none_without_dependencies() {
    let (state, mut db) = graph(&[("a", link_list(&["A"]))]);
    db.dependencies = None;
    assert!(edges(&state, &db, &["a"]).is_empty());
}

#[test]
fn dependency_edges_keep_duplicates_and_self_links() {
    let (state, db) = graph(&[("a", link_list(&["A", "A"]))]);
    assert_eq!(
        edges(&state, &db, &["a"]),
        [("a".into(), "a".into()), ("a".into(), "a".into())]
    );
}

#[test]
fn dependency_edges_skip_ambiguous_and_text_values() {
    let (mut state, mut db) = graph(&[
        ("a", PropValue::Null),
        ("b", PropValue::Text("A".into())),
        ("c", link_list(&["A"])),
        ("d", PropValue::Null),
    ]);
    state.pages.get_mut("d").unwrap().title = "A".into();
    assert!(edges(&state, &db, &["a", "b", "c", "d"]).is_empty());
    state.pages.get_mut("d").unwrap().title = "D".into();
    assert_eq!(
        edges(&state, &db, &["a", "b", "c", "d"]),
        [("a".into(), "c".into())]
    );
    db.properties[0].kind = PropType::Date;
    assert!(edges(&state, &db, &["a", "b", "c"]).is_empty());
}

#[test]
fn arrow_path_bends_once_or_goes_round() {
    assert_eq!(
        arrow_path(100., 18., 200., 54., 36.),
        "M 100 18 H 108 V 54 H 200"
    );
    assert_eq!(
        arrow_path(100., 18., 90., 54., 36.),
        "M 100 18 H 108 V 36 H 82 V 54 H 90"
    );
}

#[test]
fn arrow_path_threshold_is_16_px() {
    assert_eq!(
        arrow_path(100., 18., 115.5, 54., 36.),
        "M 100 18 H 108 V 36 H 107.5 V 54 H 115.5"
    );
    assert_eq!(
        arrow_path(100., 18., 116., 54., 36.),
        "M 100 18 H 108 V 54 H 116"
    );
}

#[test]
fn arrow_path_same_row_goes_round() {
    assert_eq!(
        arrow_path(100., 18., 200., 18., 36.),
        "M 100 18 H 108 V 0 H 192 V 18 H 200"
    );
}

#[test]
fn arrow_path_prints_numbers_as_javascript() {
    assert_eq!(
        arrow_path(-0., 1.2e-7, 1.0e21, 1.25, 36.),
        "M 0 1.2e-7 H 8 V 1.25 H 1e+21"
    );
}

#[test]
fn opening_scroll_at_the_earliest_bar_when_today_is_in_view() {
    let bars = [
        dates("2026-11-14", "2026-12-18"),
        dates("2026-11-03", "2026-11-27"),
    ];
    assert_eq!(
        opening_scroll(
            &bars,
            day("2026-12-02"),
            day("2026-11-01"),
            Zoom::Month,
            546.0
        ),
        0.0
    );
    assert_eq!(
        opening_scroll(
            &bars,
            day("2026-12-02"),
            day("2026-10-01"),
            Zoom::Month,
            546.0
        ),
        174.0
    );
}

#[test]
fn opening_scroll_on_today_when_the_earliest_bar_is_too_far_before_it() {
    let bars = [dates("2026-11-03", "2026-11-27")];
    assert_eq!(
        opening_scroll(
            &bars,
            day("2026-12-02"),
            day("2026-11-01"),
            Zoom::Month,
            120.0
        ),
        90.0
    );
}

#[test]
fn opening_scroll_on_today_without_bars_or_when_all_start_after() {
    for bars in [&[][..], &[dates("2026-12-10", "2026-12-11")][..]] {
        assert_eq!(
            opening_scroll(
                bars,
                day("2026-12-02"),
                day("2026-11-01"),
                Zoom::Month,
                546.0
            ),
            90.0
        );
    }
}

#[test]
fn timeline_bars_splits_dated_and_undated() {
    let db = DatabaseDef {
        properties: vec![prop("d", PropType::Date)],
        ..Default::default()
    };
    let mut view = ViewDef {
        date_prop: Some("d".into()),
        ..Default::default()
    };
    let mut rows = [row("first"), row("empty"), row("last")];
    rows[0]
        .properties
        .insert("d".into(), PropValue::Text("2026-11-11".into()));
    rows[2]
        .properties
        .insert("d".into(), PropValue::Text("2026-11-10/2026-11-15".into()));
    let bars = timeline_bars(None, &db, &view, &rows, &Utc);
    assert_eq!(
        bars.bars,
        [
            (&rows[0], span(20768, 20768)),
            (&rows[2], span(20767, 20772))
        ]
    );
    assert_eq!(bars.undated, [&rows[1]]);
    view.date_prop = None;
    assert_eq!(
        timeline_bars(None, &db, &view, &rows, &Utc).undated.len(),
        3
    );
}

#[test]
fn timeline_bars_reads_formula_and_rollup_starts() {
    let mut a = row("a");
    let mut b = row("b");
    b.title = "Bee".into();
    a.properties.insert("links".into(), link_list(&["Bee"]));
    b.properties
        .insert("d".into(), PropValue::Text("2026-11-09".into()));
    let rows = [a.clone(), b.clone()];
    let mut state = WorkspaceState {
        pages: BTreeMap::from([(a.id.clone(), a), (b.id.clone(), b)]),
        ..Default::default()
    };
    let db = DatabaseDef {
        properties: vec![
            prop("d", PropType::Date),
            PropDef {
                formula: Some("today()".into()),
                result: Some("date".into()),
                ..prop("formula", PropType::Formula)
            },
            PropDef {
                relation: Some(RelationDef {
                    database: Some("db".into()),
                    ..Default::default()
                }),
                ..prop("links", PropType::Relation)
            },
            PropDef {
                rollup: Some(RollupDef {
                    relation: "links".into(),
                    property: "d".into(),
                    function: "earliest".into(),
                }),
                ..prop("rollup", PropType::Rollup)
            },
        ],
        ..Default::default()
    };
    install_database(&mut state, &db);
    let fx = Formulas::in_workspace(&state, "db", &db, "2026-11-10");
    let mut view = ViewDef {
        date_prop: Some("formula".into()),
        ..Default::default()
    };
    assert_eq!(
        timeline_bars(Some(&fx), &db, &view, &rows, &Utc).bars[0].1,
        span(20767, 20767)
    );
    view.date_prop = Some("rollup".into());
    let result = timeline_bars(Some(&fx), &db, &view, &rows, &Utc);
    assert_eq!(result.bars, [(&rows[0], span(20766, 20766))]);
    assert_eq!(result.undated, [&rows[1]]);
}

#[test]
#[ignore = "requires recorded timeline data; set TIMELINE_PROBES_DIR"]
fn recorded_raw_span_cells() {
    let dir = std::env::var_os("TIMELINE_PROBES_DIR")
        .expect("TIMELINE_PROBES_DIR must point to the observed probes");
    let path = std::path::Path::new(&dir).join("p_timeline_rand.json.gz");
    let data = std::process::Command::new("gzip")
        .arg("-dc")
        .arg(path)
        .output()
        .unwrap();
    assert!(data.status.success(), "{:?}", data.stderr);
    let cases: Value = serde_json::from_slice(&data.stdout).unwrap();
    let spans = cases["spanOf"].as_array().unwrap();
    assert_eq!(spans.len(), 6000);
    for (i, case) in spans.iter().enumerate() {
        let has_end = case["has"].as_bool().unwrap();
        assert_eq!(
            json!(span_of(&case["sv"], &case["ev"], has_end, &Utc)),
            case["r"],
            "recorded spanOf {i}"
        );
    }
}
