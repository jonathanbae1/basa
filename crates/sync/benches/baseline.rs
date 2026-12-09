use criterion::{Criterion, SamplingMode, criterion_group, criterion_main};
use std::{hint::black_box, time::Duration};
#[path = "../../vault/benches/common/mod.rs"]
mod common;
#[path = "../tests/cycle_common/mod.rs"]
mod cycle_common;

fn bench(c: &mut Criterion) {
    let page = cycle_common::page("page-1", "# Project\n\nWeekly project update.");
    let rig = cycle_common::Rig::new(&["device"], &[("Project.md", &page)]);
    rig.settle(2);
    let mut group = c.benchmark_group("sync");
    group.sample_size(30).sampling_mode(SamplingMode::Flat);
    group.bench_function("no-change-cycle-1-page", |b| {
        b.iter(|| black_box(rig.dev("device").cycle()));
    });
    let pages = common::pages(5000);
    let files: Vec<_> = pages
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let large = cycle_common::Rig::new(&["device"], &files);
    large.dev("device").cycle();
    let report = large.dev("device").cycle();
    assert_eq!(report.pushed, basa_sync::cycle::Counts::default());
    assert_eq!(report.adopted, basa_sync::cycle::Counts::default());
    assert!(report.complete);
    group.bench_function("no-change-cycle-5000-pages", |b| {
        b.iter(|| black_box(large.dev("device").cycle()));
    });
    group.finish();
}
criterion_group! { name = baseline; config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(100)).measurement_time(Duration::from_millis(250)); targets = bench }
criterion_main!(baseline);
