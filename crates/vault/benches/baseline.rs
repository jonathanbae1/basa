use basa_core::ops::{Change, OnConflict, Snapshot, WriteRequest};
use basa_vault::read::read_file;
use basa_vault::session::{OpenOptions, PageRef, Vault};
use criterion::{Criterion, SamplingMode, criterion_group, criterion_main};
use std::{hint::black_box, time::Duration};
mod common;

const PAGES: usize = 5000;

fn bench(c: &mut Criterion) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    std::fs::create_dir(&root).unwrap();
    for (name, bytes) in common::pages(PAGES) {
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

    // Opened once: what a running app pays per watcher batch, per editor save and per page switch.
    let mut vault = Vault::open(&root, options.clone()).unwrap();
    // A file is reused by a refresh only once its times are older than the scan that read it (SC-17).
    std::thread::sleep(Duration::from_millis(2_200));
    vault.refresh(&[], &[]);
    group.bench_function("refresh-5000-no-change", |b| {
        b.iter(|| black_box(vault.refresh(&[], &[])));
    });
    group.bench_function("read-page-in-5000", |b| {
        let page = PageRef::Path("page-02500.md".into());
        b.iter(|| black_box(vault.read_page(black_box(&page)).unwrap()));
    });
    // What the bridge mirror cost per call when it read every page file for its revision, and what it costs now.
    group.bench_function("mirror-revisions-5000-read-files", |b| {
        let paths: Vec<String> = common::pages(PAGES).into_iter().map(|(n, _)| n).collect();
        b.iter(|| {
            for path in &paths {
                black_box(read_file(vault.root(), path).unwrap());
            }
        });
    });
    group.bench_function("mirror-revisions-5000-scanned", |b| {
        let paths: Vec<String> = common::pages(PAGES).into_iter().map(|(n, _)| n).collect();
        b.iter(|| {
            for path in &paths {
                black_box(vault.scanned_revision(path).unwrap());
            }
        });
    });
    // The editor save: one coordinated write to a page of a vault of 5000 (it ends in a refresh).
    group.bench_function("write-one-page-in-5000", |b| {
        let path = "page-02500.md".to_owned();
        let mut n = 0u64;
        b.iter(|| {
            n += 1;
            let current = std::fs::read(root.join(&path)).unwrap();
            let mut text = String::from_utf8(current.clone()).unwrap();
            text.push_str(&format!("\nedit {n}\n"));
            let request = WriteRequest {
                path: path.clone(),
                base: Some(basa_core::ops::revision_of(&current)),
                change: Change::Replace {
                    bytes: text.into_bytes(),
                },
                writer: "bench".into(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            };
            black_box(vault.write(request))
        });
    });
    group.finish();
}
criterion_group! { name = baseline; config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(100)).measurement_time(Duration::from_millis(250)); targets = bench }
criterion_main!(baseline);
