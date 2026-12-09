use basa_vault::session::{OpenOptions, Vault};
use criterion::{Criterion, SamplingMode, criterion_group, criterion_main};
use std::{hint::black_box, time::Duration};
mod common;

fn bench(c: &mut Criterion) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    std::fs::create_dir(&root).unwrap();
    for (name, bytes) in common::pages(5000) {
        std::fs::write(root.join(name), bytes).unwrap();
    }
    let options = OpenOptions {
        state_root: Some(temp.path().join("state")),
    };
    let mut group = c.benchmark_group("vault");
    group.sample_size(30).sampling_mode(SamplingMode::Flat);
    group.bench_function("open-5000-warm-os-cache", |b| {
        b.iter(|| black_box(Vault::open(black_box(&root), options.clone()).unwrap()));
    });
    group.finish();
}
criterion_group! { name = baseline; config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(100)).measurement_time(Duration::from_millis(250)); targets = bench }
criterion_main!(baseline);
