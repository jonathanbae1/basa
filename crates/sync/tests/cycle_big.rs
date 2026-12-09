//! A large file crosses the cycle with bounded memory. The file is hashed, copied for upload, uploaded, applied by the
//! hub, downloaded, verified and written by the second device, all by streaming: peak memory grows by a few buffers,
//! not by the file's size.
//!
//! `a_64_mb_file_...` runs with the suite. `a_1_gb_file_...` is the same test at 1 GiB and is ignored because it
//! writes about 4 GiB to disk and is slow in a debug build; run it with
//! `cargo test -p basa-sync --release --test cycle_big -- --ignored`.
//! This file is its own test binary, so the peak resident size it measures is not shared with other tests.

mod cycle_common;

use std::fs::File;
use std::io::{Read, Write};

use cycle_common::Rig;

/// The peak resident set size of this process, in bytes.
#[cfg(unix)]
fn peak_rss() -> u64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid, writable `rusage`.
    let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) };
    assert_eq!(rc, 0);
    // macOS reports bytes, Linux kilobytes.
    if cfg!(target_os = "macos") {
        usage.ru_maxrss as u64
    } else {
        usage.ru_maxrss as u64 * 1024
    }
}

/// The peak working set of this process, in bytes (`PROCESS_MEMORY_COUNTERS`).
#[cfg(windows)]
fn peak_rss() -> u64 {
    #[repr(C)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut counters: Counters = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<Counters>() as u32;
    // SAFETY: `counters` is a valid, writable `PROCESS_MEMORY_COUNTERS` whose `cb` is its size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    assert_ne!(ok, 0);
    counters.peak_working_set_size as u64
}

/// A file of `mb` MiB of pseudo-random bytes, written in chunks.
fn write_big(path: &std::path::Path, mb: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = File::create(path).unwrap();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut chunk = vec![0u8; 1 << 20];
    for _ in 0..mb {
        for word in chunk.as_chunks_mut::<8>().0 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *word = state.to_le_bytes();
        }
        file.write_all(&chunk).unwrap();
    }
    file.sync_all().unwrap();
}

fn same_bytes(a: &std::path::Path, b: &std::path::Path) -> bool {
    let (mut a, mut b) = (File::open(a).unwrap(), File::open(b).unwrap());
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let n = a.read(&mut x).unwrap();
        let m = b.read(&mut y[..n.max(1)]).unwrap();
        if n != m || x[..n] != y[..m] {
            return false;
        }
        if n == 0 {
            return true;
        }
    }
}

fn sync_a_big_file(mb: u64, allowed_growth: u64) {
    let rig = Rig::new(
        &["alice", "bob"],
        &[("Small.md", b"---\nid: ps\n---\nSmall\n")],
    );
    rig.settle(1);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    write_big(&alice.root.join("big/data.bin"), mb);
    // The page index and the hub's manifest are small; the baseline is taken after everything is warm.
    let before = peak_rss();
    let report = alice.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    let report = bob.cycle();
    assert_eq!(report.adopted.puts, 1, "{report:?}");
    let growth = peak_rss().saturating_sub(before);
    eprintln!(
        "{mb} MiB file: peak resident size grew by {} KiB",
        growth / 1024
    );
    assert!(
        growth <= allowed_growth,
        "peak memory grew by {growth} bytes for a {mb} MiB file (allowed {allowed_growth})"
    );
    assert!(same_bytes(
        &alice.root.join("big/data.bin"),
        &bob.root.join("big/data.bin")
    ));
    assert!(same_bytes(
        &alice.root.join("big/data.bin"),
        &rig.hub.root.join("big/data.bin")
    ));
}

#[test]
fn a_64_mb_file_syncs_with_memory_far_below_its_size() {
    sync_a_big_file(64, 24 * 1024 * 1024);
}

#[test]
#[ignore = "writes about 4 GiB and is slow without --release; see the file's header"]
fn a_1_gb_file_syncs_with_bounded_memory() {
    sync_a_big_file(1024, 48 * 1024 * 1024);
}
