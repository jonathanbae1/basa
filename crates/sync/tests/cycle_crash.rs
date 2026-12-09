//! A device stopped at every `state.json` write boundary of a cycle, then resumed, ends where an uninterrupted run
//! ends: an interrupted sync loses no edit and makes no duplicate copy.
//!
//! The scenario has two devices with offline edits that exercise every op: a merged put, a conflicting put, a
//! create, a delete, a delete against an edit, a page move, a file move and a file put. Each device's first and
//! second cycle is stopped (the hook panics) before and after each of its writes, in turn; the device is opened
//! again, and the pair cycles until nothing is left. The hub's files and both devices' files must equal those of the
//! reference run, conflict copies included (the fake hub names a copy from the op's `seq_no`, so a second copy for a
//! replayed op would be a different name).

mod cycle_common;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};

use basa_sync::cycle::{Checkpoint, Hooks};
use basa_sync::state::State;
use cycle_common::{Rig, page};

type Tree = BTreeMap<String, Vec<u8>>;

const THREE: &[u8] = b"---\nid: pa\n---\nOne\n\nTwo\n\nThree\n";

fn scenario() -> Rig {
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Alpha.md", THREE.to_vec()),
        (
            "Clash.md",
            b"---\nid: pc\n---\nOne\n\nTwo\n\nThree\n".to_vec(),
        ),
        ("Notes/Beta.md", page("pb", "Beta text")),
        ("Notes/Gone.md", page("pg", "Gone text")),
        ("Folder/Move.md", page("pm", "Move text")),
        ("img/logo.png", b"PNG-1".to_vec()),
    ];
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let rig = Rig::new(&["alice", "bob"], &refs);
    rig.settle(1);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne by alice\n\nTwo\n\nThree\n",
    );
    alice.write(
        "Clash.md",
        b"---\nid: pc\n---\nOne\n\nTwo by alice\n\nThree\n",
    );
    alice.write("New.md", &page("pn", "new page"));
    alice.remove("Notes/Gone.md");
    alice.rename("Folder/Move.md", "Moved/Move.md");
    alice.rename("img/logo.png", "img/brand.png");
    alice.write("data/blob.bin", b"binary content");
    bob.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo\n\nThree by bob\n",
    );
    bob.write(
        "Clash.md",
        b"---\nid: pc\n---\nOne\n\nTwo by bob\n\nThree\n",
    );
    bob.write("Notes/Gone.md", &page("pg", "Gone text, edited by bob"));
    bob.write("Notes/Beta.md", &page("pb", "Beta text, edited by bob"));
    rig
}

/// The order the devices cycle in, and the device index of each step.
const STEPS: [usize; 4] = [0, 1, 0, 1];

/// Runs step `step`, with `hook` when given, and returns whether it was stopped.
fn run_step(rig: &Rig, step: usize, hook: Option<&dyn Fn(Checkpoint)>) -> bool {
    let device = &rig.devices[STEPS[step]];
    let Some(hook) = hook else {
        device.cycle();
        return false;
    };
    let stopped = catch_unwind(AssertUnwindSafe(|| {
        device.cycle_with(Hooks {
            checkpoint: Some(hook),
            ..Hooks::default()
        });
    }))
    .is_err();
    if stopped {
        device.reopen();
    }
    stopped
}

/// Cycles both devices until they are quiet, then returns the three trees.
fn finish(rig: &Rig) -> (Tree, Tree, Tree) {
    for _ in 0..3 {
        rig.settle(1);
    }
    for d in &rig.devices {
        let state = State::load(&d.state_dir()).unwrap();
        assert!(state.pending.is_empty(), "{}: {:?}", d.name, state.pending);
        for dir in ["outgoing", "download"] {
            let left: Vec<_> = std::fs::read_dir(d.state_dir().join("sync").join(dir))
                .map(|rd| rd.flatten().map(|e| e.file_name()).collect())
                .unwrap_or_default();
            assert!(left.is_empty(), "{}: {dir} still holds {left:?}", d.name);
        }
    }
    rig.assert_converged();
    (
        rig.hub.files(),
        rig.dev("alice").files(),
        rig.dev("bob").files(),
    )
}

fn names(tree: &Tree) -> Vec<&String> {
    tree.keys().collect()
}

#[test]
fn a_device_stopped_at_every_state_write_resumes_to_the_uninterrupted_result() {
    // The planned stops are silent; any other panic prints as usual.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let planned = info
            .payload()
            .downcast_ref::<String>()
            .is_some_and(|message| message.starts_with("stopped at boundary"));
        if !planned {
            default_hook(info);
        }
    }));

    // The reference run, counting the boundaries of each step.
    let rig = scenario();
    let mut boundaries = [0usize; 4];
    for (step, slot) in boundaries.iter_mut().enumerate() {
        let count = AtomicUsize::new(0);
        let counter = |_: Checkpoint| {
            count.fetch_add(1, Ordering::SeqCst);
        };
        run_step(&rig, step, Some(&counter));
        *slot = count.load(Ordering::SeqCst);
    }
    let (hub, alice, bob) = finish(&rig);
    drop(rig);
    eprintln!("boundaries per step: {boundaries:?}");
    assert!(
        boundaries[0] >= 8,
        "the first cycle writes state several times: {boundaries:?}"
    );
    assert!(
        hub.contains_key("Moved/Move.md")
            && hub.contains_key("img/brand.png")
            && hub.contains_key("New.md")
    );
    assert!(
        hub.contains_key("Notes/Gone.md"),
        "the edit comes back over the delete"
    );
    assert_eq!(
        hub.keys()
            .filter(|p| p.starts_with("Clash (conflict"))
            .count(),
        1,
        "{:?}",
        names(&hub)
    );
    let merged = String::from_utf8_lossy(&hub["Alpha.md"]).into_owned();
    assert!(
        merged.contains("One by alice") && merged.contains("Three by bob"),
        "{merged}"
    );

    let mut stopped_runs = 0;
    for (step, &count) in boundaries.iter().enumerate() {
        for n in 1..=count {
            let rig = scenario();
            for earlier in 0..step {
                run_step(&rig, earlier, None);
            }
            let seen = AtomicUsize::new(0);
            let crash = move |c: Checkpoint| {
                assert!(
                    seen.fetch_add(1, Ordering::SeqCst) + 1 != n,
                    "stopped at boundary {n}: {c:?}"
                );
            };
            assert!(
                run_step(&rig, step, Some(&crash)),
                "step {step} boundary {n} was not reached"
            );
            stopped_runs += 1;
            let (h, a, b) = finish(&rig);
            for (what, got, want) in [("hub", &h, &hub), ("alice", &a, &alice), ("bob", &b, &bob)] {
                assert_eq!(
                    names(got),
                    names(want),
                    "{what} after a stop at step {step} boundary {n}"
                );
                for (path, bytes) in want {
                    assert_eq!(
                        String::from_utf8_lossy(&got[path]),
                        String::from_utf8_lossy(bytes),
                        "{what}: {path} after a stop at step {step} boundary {n}"
                    );
                }
            }
        }
    }
    eprintln!("{stopped_runs} stopped runs matched the reference");
    assert_eq!(stopped_runs, boundaries.iter().sum::<usize>());
}

/// A device that takes 70 pages from the hub writes `state.json` after every 32 of them. A stop at any of those
/// writes, or at the others, resumes into the same files, and a stop after the first interim write keeps the base it
/// wrote (the pages already adopted are not fetched again).
#[test]
fn a_stop_during_a_long_adoption_resumes_without_adopting_twice() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let planned = info
            .payload()
            .downcast_ref::<String>()
            .is_some_and(|message| message.starts_with("stopped at boundary"));
        if !planned {
            default_hook(info);
        }
    }));
    let build = || {
        let rig = Rig::new(&["alice"], &[("Seed.md", &page("p0", "seed")[..])]);
        rig.settle(1);
        for n in 1..=70 {
            rig.hub.write(
                &format!("Hub/Page {n:02}.md"),
                &page(&format!("h{n:02}"), &format!("page {n}")),
            );
        }
        rig
    };

    let rig = build();
    let labels = std::sync::Mutex::new(Vec::new());
    let record = |c: Checkpoint| {
        if c.written {
            labels.lock().unwrap().push(c.label);
        }
    };
    rig.dev("alice").cycle_with(Hooks {
        checkpoint: Some(&record),
        ..Hooks::default()
    });
    let labels = labels.into_inner().unwrap();
    assert_eq!(
        labels,
        ["adopt", "adopt", "settled"],
        "70 pages are two interim writes and the final one"
    );
    let reference = rig.dev("alice").files();
    assert_eq!(reference.len(), 71);
    drop(rig);

    for n in 1..=6 {
        let rig = build();
        let seen = AtomicUsize::new(0);
        let crash = move |c: Checkpoint| {
            assert!(
                seen.fetch_add(1, Ordering::SeqCst) + 1 != n,
                "stopped at boundary {n}: {c:?}"
            );
        };
        let alice = rig.dev("alice");
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            alice.cycle_with(Hooks {
                checkpoint: Some(&crash),
                ..Hooks::default()
            });
        }))
        .is_err();
        assert!(stopped, "boundary {n} was not reached");
        alice.reopen();
        let report = alice.cycle();
        assert!(report.complete, "boundary {n}: {report:?}");
        assert_eq!(alice.files(), reference, "after a stop at boundary {n}");
        let state = State::load(&alice.state_dir()).unwrap();
        assert!(state.pending.is_empty());
        assert_eq!(state.base.entries.len(), 71, "boundary {n}");
        // What was already on disk when the run stopped is not fetched again: pages the saved base covers need
        // nothing, pages adopted after the last write only advance the base.
        let expected = [(38, 32), (38, 0), (6, 32), (6, 0), (0, 6), (0, 0)][n - 1];
        assert_eq!(
            (report.adopted.puts, report.advanced),
            expected,
            "boundary {n}: {report:?}"
        );
    }
    let _ = std::panic::take_hook();
}
