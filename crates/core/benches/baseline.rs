use basa_core::{
    database,
    envelope::{self, LIMITS},
    markdown::{self, NoNamer, NoResolver},
    model::{DocNode, PageMeta, PropValue, WorkspaceState},
    search,
};
use basa_vault::session::{OpenOptions, Vault};
use criterion::{Criterion, criterion_group, criterion_main};
use std::{hint::black_box, path::PathBuf, time::Duration};

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/fixtures")
        .join(path)
}
fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
fn benches(c: &mut Criterion) {
    let mut inputs = Vec::new();
    for name in ["probe-lf", "probe-crlf", "probe-bom", "probe-noeol"] {
        inputs.push((
            name.to_owned(),
            std::fs::read_to_string(fixture(&format!("probes/{name}.md"))).unwrap(),
        ));
    }
    let large = inputs[0].1.repeat(7);
    inputs.push(("large-page".into(), large));
    for n in [50, 65, 72, 260, 300, 306] {
        inputs.push((
            format!("realistic-{n}"),
            std::fs::read_to_string(fixture(&format!("realistic-note-{n}/input.md"))).unwrap(),
        ));
    }
    let mut group = c.benchmark_group("markdown");
    for (name, source) in &inputs {
        let page = envelope::parse_page(source.as_bytes(), &NoResolver, LIMITS);
        let doc = markdown::parse(source, &NoResolver, LIMITS).unwrap();
        group.bench_function(format!("page/{name}"), |b| {
            b.iter(|| envelope::parse_page(black_box(source.as_bytes()), &NoResolver, LIMITS));
        });
        group.bench_function(format!("parse/{name}"), |b| {
            b.iter(|| markdown::parse(black_box(source), &NoResolver, LIMITS).unwrap());
        });
        group.bench_function(format!("serialize/{name}"), |b| {
            b.iter(|| markdown::serialize(black_box(&doc), &NoNamer));
        });
        if let Some(mut edited) = page.doc.clone()
            && let Some(first) = edited.content.as_mut().and_then(|v| v.first_mut())
        {
            *first = DocNode::new("paragraph")
                .with_content(vec![DocNode::text("Updated benchmark paragraph")]);
            group.bench_function(format!("writeback/{name}"), |b| {
                b.iter(|| {
                    markdown::writeback::write_back(
                        black_box(source.as_bytes()),
                        &page,
                        &edited,
                        &NoNamer,
                        &NoResolver,
                    )
                    .unwrap()
                });
            });
        }
    }
    group.finish();
    let mut state = WorkspaceState::default();
    let words = [
        "meeting project review",
        "design roadmap release",
        "notes planning team",
        "한국어 업무 계획",
        "customer support report",
    ];
    for i in 0..5000 {
        let id = format!("page-{i:05}");
        let mut p = PageMeta::new(id.clone(), None, format!("{id}.md"));
        p.title = format!("{} {i}", words[i % words.len()]);
        if i % 7 == 0 {
            p.tags.push("project".into());
        }
        let doc = markdown::parse(
            &format!(
                "{}\n\n{} next actions and weekly project update",
                words[i % words.len()],
                words[(i * 7 + 1) % words.len()]
            ),
            &NoResolver,
            LIMITS,
        )
        .unwrap();
        state.docs.insert(id.clone(), doc);
        state.pages.insert(id, p);
    }
    let mut group = c.benchmark_group("search-5000");
    for (name, query) in [
        ("word", "project"),
        ("two-words", "project review"),
        ("phrase", "\"weekly project\""),
        ("tag", "#project"),
        ("no-hit", "zxqvneverfound"),
    ] {
        group.bench_function(name, |b| {
            b.iter(|| search::search_workspace(black_box(&state), black_box(query), 50, 1, 0.0));
        });
    }
    group.finish();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    copy_dir(&fixture("vaults/tracker/input"), &root);
    let vault = Vault::open(
        &root,
        OpenOptions {
            state_root: Some(temp.path().join("state")),
        },
    )
    .unwrap();
    let state = &vault.index().state;
    let db_page = state.pages.values().find(|p| p.database.is_some()).unwrap();
    let db = db_page.database.as_ref().unwrap();
    let rows: Vec<_> = database::rows_of(state, &db_page.id)
        .into_iter()
        .cloned()
        .collect();
    let mut group = c.benchmark_group("database-tracker");
    for view in &db.views {
        group.bench_function(format!("visible/{}", view.name), |b| {
            b.iter(|| database::visible_rows(black_box(&rows), view, db, "2026-01-01"));
        });
        let visible = database::visible_rows(&rows, view, db, "2026-01-01");
        group.bench_function(format!("group/{}", view.name), |b| {
            b.iter(|| {
                database::group_rows(
                    black_box(&visible),
                    view.group_by.as_deref().or(view.date_prop.as_deref()),
                    db,
                    "2026-01-01",
                    Some(view),
                )
            });
        });
    }
    group.finish();
    let mut rows10 = Vec::with_capacity(10_000);
    for i in 0..10_000 {
        let mut row = PageMeta::new(format!("row-{i}"), None, format!("row-{i}.md"));
        row.title = format!("Task {}", 10_000 - i);
        row.properties.insert(
            "status".into(),
            PropValue::Text(["open", "doing", "done"][i % 3].into()),
        );
        row.properties.insert(
            "date".into(),
            PropValue::Text(format!("2026-{:02}-{:02}", i % 12 + 1, i % 28 + 1)),
        );
        rows10.push(row);
    }
    let db: basa_core::model::DatabaseDef = serde_json::from_value(serde_json::json!({"properties":[{"id":"status","name":"Status","type":"select","options":[{"id":"open","name":"Open","color":"blue"},{"id":"doing","name":"Doing","color":"yellow"},{"id":"done","name":"Done","color":"green"}]},{"id":"date","name":"Date","type":"date"}],"views":[]})).unwrap();
    let view: basa_core::model::ViewDef = serde_json::from_value(serde_json::json!({"id":"view","name":"View","type":"table","filters":[{"id":"f","prop":"status","op":"is","value":"open"}],"sorts":[{"prop":"date","dir":"asc"}]})).unwrap();
    let mut group = c.benchmark_group("database-10000");
    group.bench_function("visible-filter-sort", |b| {
        b.iter(|| database::visible_rows(black_box(&rows10), &view, &db, "2026-01-01"));
    });
    for prop in ["status", "date"] {
        group.bench_function(format!("group-{prop}"), |b| {
            b.iter(|| {
                database::group_rows(
                    black_box(&rows10),
                    Some(prop),
                    &db,
                    "2026-01-01",
                    Some(&view),
                )
            });
        });
    }
    let mut date_view = view.clone();
    date_view.chart = Some(basa_core::model::ChartDef {
        kind: "bar".into(),
        x: "date".into(),
        y: basa_core::model::ChartY {
            function: "countAll".into(),
            property: None,
        },
        ..Default::default()
    });
    group.bench_function("chart-group-date", |b| {
        b.iter(|| {
            database::chart_series(&date_view, &db, black_box(&rows10), "2026-01-01").unwrap()
        });
    });
    group.finish();
}
criterion_group! { name = baseline; config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(100)).measurement_time(Duration::from_millis(250)); targets = benches }
criterion_main!(baseline);
