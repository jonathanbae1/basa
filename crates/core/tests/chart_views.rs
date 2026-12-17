//! The chart view's optional keys (read, written, dropped when invalid) and the series the kinds
//! after `column` get from `chart_series`.

use basa_core::database::chart_series;
use basa_core::migrations::normalize_database;
use basa_core::model::*;
use basa_core::page_file::managed_frontmatter;
use serde_json::{Value, json};

const TODAY: &str = "2024-03-31";

fn column(id: &str, kind: PropType) -> PropDef {
    PropDef {
        id: id.into(),
        name: id.into(),
        kind,
        ..Default::default()
    }
}

fn choices(id: &str) -> PropDef {
    let option = |id: &str, name: &str, color: &str| SelectOption {
        id: id.into(),
        name: name.into(),
        color: color.into(),
    };
    PropDef {
        options: vec![option("a", "Amber", "orange"), option("b", "Blue", "blue")],
        ..column(id, PropType::Select)
    }
}

fn schema() -> DatabaseDef {
    DatabaseDef {
        properties: vec![
            choices("s"),
            choices("t"),
            column("d", PropType::Date),
            column("n", PropType::Number),
            column("m", PropType::Number),
            column("w", PropType::Number),
            column("txt", PropType::Text),
        ],
        ..Default::default()
    }
}

fn row(id: &str, properties: Value) -> PageMeta {
    let mut row = PageMeta::new(id.into(), Some("db".into()), format!("db/{id}.md"));
    row.title = id.into();
    row.properties = serde_json::from_value(properties).unwrap();
    row
}

fn rows() -> Vec<PageMeta> {
    vec![
        row(
            "r1",
            json!({"s":"a","t":"a","d":"2024-03-04","n":1,"m":10,"w":5}),
        ),
        row(
            "r2",
            json!({"s":"a","t":"b","d":"2024-03-10","n":2,"m":20,"w":7}),
        ),
        row(
            "r3",
            json!({"s":"b","t":"b","d":"2024-03-10","n":3,"m":30,"w":9}),
        ),
        row("r4", json!({"s":"b","d":"2025-01-02","n":"bad","m":40})),
    ]
}

fn view(kind: &str, x: &str, edit: impl FnOnce(&mut ChartDef)) -> ViewDef {
    let mut chart = ChartDef {
        kind: kind.into(),
        x: x.into(),
        y: ChartY {
            function: "countAll".into(),
            property: None,
        },
        ..Default::default()
    };
    edit(&mut chart);
    ViewDef {
        kind: "chart".into(),
        chart: Some(chart),
        ..Default::default()
    }
}

fn series(view: &ViewDef) -> Result<basa_core::database::ChartSeries, String> {
    chart_series(view, &schema(), &rows(), TODAY)
}

fn pairs(points: &[basa_core::database::ChartPoint]) -> Vec<(&str, usize)> {
    points
        .iter()
        .map(|point| (point.label.as_str(), point.count))
        .collect()
}

fn database_of(chart: Value) -> Value {
    json!({"properties": [], "views": [{
        "id": "v", "name": "V", "type": "chart", "filters": [], "sorts": [],
        "groupBy": null, "dateProp": null, "hidden": [], "chart": chart,
    }]})
}

fn written(definition: &DatabaseDef) -> Value {
    let mut page = PageMeta::new("pid".into(), None, "DB.md".into());
    page.kind = PageKind::Database;
    page.database = Some(definition.clone());
    managed_frontmatter(&page, "DB", None)["database"].clone()
}

#[test]
fn every_new_key_is_read_and_written_back() {
    let chart = json!({
        "kind": "heatmap", "x": "d", "y": {"function": "sum", "property": "n"}, "sort": "value",
        "hideEmpty": true, "by": "s", "xGroup": "week", "size": "m", "stacked": true,
        "scheme": "purple", "animate": {"duration": 1200, "play": true},
    });
    let definition = normalize_database(&database_of(chart.clone())).unwrap();
    let read = definition.views[0].chart.as_ref().unwrap();
    assert_eq!(read.by.as_deref(), Some("s"));
    assert_eq!(read.x_group.as_deref(), Some("week"));
    assert_eq!(read.size.as_deref(), Some("m"));
    assert!(read.stacked);
    assert_eq!(read.scheme.as_deref(), Some("purple"));
    assert_eq!(
        read.animate,
        Some(ChartAnimate {
            duration: Some(1200),
            play: true
        })
    );
    assert_eq!(written(&definition)["views"][0]["chart"], chart);
}

#[test]
fn a_chart_without_the_keys_writes_back_without_them() {
    let chart = json!({"kind": "donut", "x": "s", "y": {"function": "countAll"}, "sort": "x"});
    let definition = normalize_database(&database_of(chart.clone())).unwrap();
    assert_eq!(written(&definition)["views"][0]["chart"], chart);
}

#[test]
fn a_duration_alone_or_play_alone_is_kept_and_an_empty_animate_is_dropped() {
    let base = json!({"kind": "line", "x": "s", "y": {"function": "countAll"}});
    for (animate, kept) in [
        (json!({"duration": 0}), true),
        (json!({"play": true}), true),
        (json!({}), false),
    ] {
        let mut chart = base.clone();
        chart["animate"] = animate.clone();
        let definition = normalize_database(&database_of(chart)).unwrap();
        let written = written(&definition);
        assert_eq!(written["views"][0]["chart"].get("animate").is_some(), kept);
        if kept {
            assert_eq!(written["views"][0]["chart"]["animate"], animate);
        }
    }
}

#[test]
fn an_invalid_value_is_dropped_like_the_older_keys() {
    let chart = json!({
        "kind": "bar", "x": "s", "y": {"function": "countAll"}, "xGroup": "decade", "scheme": "teal",
        "stacked": "yes", "by": "", "size": 3, "animate": {"duration": 6000, "play": "yes"},
    });
    let definition = normalize_database(&database_of(chart)).unwrap();
    let read = definition.views[0].chart.as_ref().unwrap();
    assert_eq!(
        (&read.x_group, &read.scheme, &read.by, &read.size),
        (&None, &None, &None, &None)
    );
    assert!(!read.stacked);
    assert_eq!(read.animate, None);
    assert_eq!(
        written(&definition)["views"][0]["chart"],
        json!({"kind": "bar", "x": "s", "y": {"function": "countAll"}})
    );
    let unknown = json!({"kind": "treemap", "x": "s", "y": {"function": "countAll"}});
    let definition = normalize_database(&database_of(unknown)).unwrap();
    assert!(definition.views[0].chart.is_none());
}

#[test]
fn a_column_chart_serializes_as_it_did_before() {
    let result = series(&view("column", "s", |_| {})).unwrap();
    let json = serde_json::to_value(&result).unwrap();
    let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["function", "kind", "points", "x"]);
    let mut keys: Vec<_> = json["points"][0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        ["color", "count", "key", "label", "rows", "text", "value"]
    );
}

#[test]
fn the_single_series_kinds_return_the_points_of_a_column_chart() {
    let column = series(&view("column", "s", |_| {})).unwrap();
    for kind in ["area", "pie", "radar", "polar", "cloud", "line", "donut"] {
        let result = series(&view(kind, "s", |_| {})).unwrap();
        assert_eq!(result.points, column.points, "{kind}");
        assert!(result.series.is_empty(), "{kind}");
    }
    assert_eq!(pairs(&column.points), [("Amber", 2), ("Blue", 2)]);
}

#[test]
fn by_splits_a_kind_into_one_series_per_group_in_the_order_of_x() {
    let result = series(&view("area", "s", |chart| {
        chart.by = Some("t".into());
        chart.stacked = true;
        chart.scheme = Some("blue".into());
        chart.animate = Some(ChartAnimate {
            duration: Some(300),
            play: false,
        });
    }))
    .unwrap();
    // the totals stay the points; each series has a value in every group of x
    assert_eq!(pairs(&result.points), [("Amber", 2), ("Blue", 2)]);
    let labels: Vec<_> = result
        .series
        .iter()
        .map(|group| group.label.as_str())
        .collect();
    assert_eq!(labels, ["No t", "Amber", "Blue"]);
    let amber = &result.series[1];
    assert_eq!(pairs(&amber.points), [("Amber", 1), ("Blue", 0)]);
    assert_eq!(amber.points[0].rows, ["r1"]);
    assert_eq!(result.series[2].points[1].rows, ["r3"]);
    assert!(result.stacked);
    assert_eq!(result.scheme.as_deref(), Some("blue"));
    assert_eq!(result.animate.unwrap().duration, Some(300));
}

#[test]
fn by_is_ignored_by_kinds_that_draw_one_series() {
    let result = series(&view("pie", "s", |chart| chart.by = Some("t".into()))).unwrap();
    assert!(result.series.is_empty());
}

#[test]
fn a_heatmap_is_rows_of_by_against_the_groups_of_x() {
    let result = series(&view("heatmap", "s", |chart| chart.by = Some("t".into()))).unwrap();
    let cell = |row: usize, column: usize| result.series[row].points[column].count;
    assert_eq!(
        (
            cell(0, 0),
            cell(0, 1),
            cell(1, 0),
            cell(1, 1),
            cell(2, 0),
            cell(2, 1)
        ),
        (0, 1, 1, 0, 1, 1)
    );
    assert_eq!(
        series(&view("heatmap", "s", |_| {})).unwrap_err(),
        "A heatmap needs a property to group its rows by"
    );
}

#[test]
fn a_date_x_groups_by_day_week_month_or_year() {
    let groups = |x_group: Option<&str>| {
        let result = series(&view("column", "d", |chart| {
            chart.x_group = x_group.map(Into::into);
        }))
        .unwrap();
        result
            .points
            .iter()
            .map(|point| (point.label.clone(), point.count))
            .collect::<Vec<_>>()
    };
    let named = |items: &[(&str, usize)]| {
        items
            .iter()
            .map(|(label, count)| (label.to_string(), *count))
            .collect::<Vec<_>>()
    };
    assert_eq!(groups(None), named(&[("2024-03", 3), ("2025-01", 1)]));
    assert_eq!(groups(Some("month")), groups(None));
    assert_eq!(groups(Some("year")), named(&[("2024", 3), ("2025", 1)]));
    assert_eq!(
        groups(Some("day")),
        named(&[("2024-03-04", 1), ("2024-03-10", 2), ("2025-01-02", 1)])
    );
    // 2024-03-04 is a Monday and 2024-03-10 a Sunday, which belongs to the week of the 4th;
    // 2025-01-02 is a Thursday of the week of 2024-12-30
    assert_eq!(
        groups(Some("week")),
        named(&[("2024-03-04", 3), ("2024-12-30", 1)])
    );
}

#[test]
fn a_calendar_has_a_point_per_day_and_requires_days_of_a_date() {
    let result = series(&view("calendar", "d", |_| {})).unwrap();
    assert_eq!(
        result
            .points
            .iter()
            .map(|point| (point.key.as_deref().unwrap(), point.count))
            .collect::<Vec<_>>(),
        [("2024-03-04", 1), ("2024-03-10", 2), ("2025-01-02", 1)]
    );
    assert_eq!(
        series(&view("calendar", "d", |chart| chart.x_group =
            Some("month".into())))
        .unwrap_err(),
        "A calendar chart groups by day"
    );
    assert_eq!(
        series(&view("calendar", "s", |_| {})).unwrap_err(),
        "A calendar chart needs a date property to group by"
    );
}

#[test]
fn a_scatter_chart_has_a_point_per_row_with_numbers() {
    let result = series(&view("scatter", "n", |chart| {
        chart.y.property = Some("m".into());
    }))
    .unwrap();
    // r4 has no number for x
    assert_eq!(
        result
            .points
            .iter()
            .map(|point| (point.key.as_deref().unwrap(), point.x, point.y, point.size))
            .collect::<Vec<_>>(),
        [
            ("r1", Some(1.0), Some(10.0), None),
            ("r2", Some(2.0), Some(20.0), None),
            ("r3", Some(3.0), Some(30.0), None),
        ]
    );
    assert_eq!(result.points[1].rows, ["r2"]);
    assert_eq!(result.points[1].label, "r2");
    assert_eq!(result.points[1].value, PropValue::Number(20.0));
}

#[test]
fn a_bubble_chart_adds_the_size_and_skips_rows_without_it() {
    let result = series(&view("bubble", "n", |chart| {
        chart.y.property = Some("m".into());
        chart.size = Some("w".into());
    }))
    .unwrap();
    assert_eq!(
        result
            .points
            .iter()
            .map(|point| point.size)
            .collect::<Vec<_>>(),
        [Some(5.0), Some(7.0), Some(9.0)]
    );
}

#[test]
fn scatter_and_bubble_name_the_property_they_lack() {
    let with = |kind: &str, x: &str, y: Option<&str>, size: Option<&str>| {
        series(&view(kind, x, |chart| {
            chart.y.property = y.map(Into::into);
            chart.size = size.map(Into::into);
        }))
        .unwrap_err()
    };
    assert_eq!(
        with("scatter", "s", Some("m"), None),
        "A scatter chart needs a number property for x"
    );
    assert_eq!(
        with("scatter", "n", None, None),
        "A scatter chart needs a number property for y"
    );
    assert_eq!(
        with("scatter", "n", Some("txt"), None),
        "A scatter chart needs a number property for y"
    );
    assert_eq!(
        with("bubble", "n", Some("m"), None),
        "A bubble chart needs a number property for size"
    );
}
