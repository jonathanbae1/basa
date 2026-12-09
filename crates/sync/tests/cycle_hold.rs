//! The sync hold: a held device walks and sends nothing; a hold asked for while
//! a cycle runs is granted only after the cycle ends; an expired hold keeps sync paused until the person releases it.

mod cycle_common;

use std::cell::RefCell;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use basa_sync::cycle::{CycleOptions, CycleReport, Hooks, cycle};
use basa_sync::hold::{self, HoldError};
use basa_sync::protocol::{Manifest, PushReply, PushRequest};
use basa_sync::state::lock_file as state_file_lock;
use basa_sync::transport::{BlobFetch, Transport, TransportError};
use cycle_common::{Device, Rig, page};

const MINUTE: u64 = 60_000;

/// A transport that counts every request before passing it on.
struct Counting<'a> {
    inner: &'a dyn Transport,
    requests: AtomicUsize,
}

impl Transport for Counting<'_> {
    fn manifest(&self, if_none_match: Option<&str>) -> Result<Option<Manifest>, TransportError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.inner.manifest(if_none_match)
    }

    fn get_blob(&self, rev: &str, dest: &Path) -> Result<BlobFetch, TransportError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.inner.get_blob(rev, dest)
    }

    fn put_blob(&self, rev: &str, src: &Path) -> Result<(), TransportError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.inner.put_blob(rev, src)
    }

    fn push(&self, request: &PushRequest) -> Result<PushReply, TransportError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.inner.push(request)
    }
}

/// One cycle of `device` and the number of requests it sent.
fn counted_cycle(device: &Device) -> (CycleReport, usize) {
    let counting = Counting {
        inner: &device.link,
        requests: AtomicUsize::new(0),
    };
    let report = cycle(
        &device.vault,
        &counting,
        &CycleOptions {
            device: &device.name,
            ..CycleOptions::default()
        },
    );
    (report, counting.requests.load(Ordering::SeqCst))
}

/// A hub and a device that has synced once, holding `A.md`.
fn rig() -> Rig {
    let a = page("pa", "One");
    let rig = Rig::new(&["mac"], &[("A.md", a.as_slice())]);
    rig.settle(1);
    rig
}

const EDITED: &str = "---\nid: pa\n---\nOne, edited under the hold\n";

#[test]
fn a_held_device_sends_nothing_and_publishes_the_job_after_the_release() {
    let rig = rig();
    let mac = rig.dev("mac");
    let state = mac.state_dir();
    let now = hold::now_ms();
    let taken = hold::take(&state, "bot", "bulk import", 15, now, hold::LOCK_WAIT).unwrap();
    mac.write("A.md", EDITED.as_bytes());

    let (report, requests) = counted_cycle(mac);
    assert_eq!(requests, 0, "a held device sends no request: {report:?}");
    let held = report.held.as_ref().expect("the report names the hold");
    assert_eq!((held.hold.holder.as_str(), held.expired), ("bot", false));
    assert!(!report.complete && report.errors.is_empty(), "{report:?}");
    assert!(
        !rig.hub.read("A.md").contains("edited"),
        "the hub still has the old page"
    );

    // Another writer can neither take nor release it; the holder extends its own hold.
    assert!(matches!(
        hold::take(&state, "other", "x", 15, now, hold::LOCK_WAIT),
        Err(HoldError::Held(_))
    ));
    assert!(matches!(
        hold::release(&state, "other", now, hold::LOCK_WAIT),
        Err(HoldError::Held(_))
    ));
    let extended = hold::take(
        &state,
        "bot",
        "bulk import, part 2",
        30,
        now + MINUTE,
        hold::LOCK_WAIT,
    )
    .unwrap();
    assert_eq!(
        extended.taken_ms, taken.taken_ms,
        "an extension keeps when the hold was taken"
    );
    assert_eq!(extended.expires_ms, now + 31 * MINUTE);
    assert_eq!(extended.reason, "bulk import, part 2");

    let released = hold::release(&state, "bot", now + MINUTE, hold::LOCK_WAIT).unwrap();
    assert_eq!(released.map(|h| h.holder), Some("bot".to_owned()));
    assert_eq!(hold::load(&state).unwrap(), None);
    let (report, requests) = counted_cycle(mac);
    assert!(requests > 0 && report.held.is_none(), "{report:?}");
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert_eq!(rig.hub.read("A.md"), EDITED);
}

#[test]
fn a_hold_asked_for_during_a_cycle_is_granted_after_the_cycle_ends() {
    let rig = rig();
    let mac = rig.dev("mac");
    let state = mac.state_dir();
    mac.write("A.md", EDITED.as_bytes());

    let (granted_tx, granted) = mpsc::channel();
    let waiter = RefCell::new(None);
    let after_walk = || {
        if waiter.borrow().is_some() {
            return; // a second round of the same cycle
        }
        let (state, granted_tx) = (state.clone(), granted_tx.clone());
        *waiter.borrow_mut() = Some(thread::spawn(move || {
            let taken = hold::take(&state, "bot", "job", 15, hold::now_ms(), hold::LOCK_WAIT);
            granted_tx.send(taken.is_ok()).unwrap();
        }));
        // The cycle is still inside its walk, so the hold must not have been granted yet.
        assert!(
            granted.recv_timeout(Duration::from_millis(300)).is_err(),
            "the hold was granted mid-cycle"
        );
    };
    let report = mac.cycle_with(Hooks {
        after_walk: Some(&after_walk),
        ..Hooks::default()
    });
    assert_eq!(
        report.pushed.puts, 1,
        "the cycle that was running finished its push: {report:?}"
    );
    assert!(
        granted.recv_timeout(hold::LOCK_WAIT).unwrap(),
        "the hold is granted once the cycle ends"
    );
    waiter.take().unwrap().join().unwrap();
    assert_eq!(
        hold::load(&state).unwrap().map(|h| h.holder),
        Some("bot".to_owned())
    );
    let (report, requests) = counted_cycle(mac);
    assert_eq!(requests, 0, "{report:?}");
}

#[test]
fn an_expired_hold_keeps_sync_paused_until_the_person_releases_it() {
    let rig = rig();
    let mac = rig.dev("mac");
    let state = mac.state_dir();
    // Taken two hours ago for 15 minutes: the job crashed.
    let then = hold::now_ms() - 120 * MINUTE;
    hold::take(&state, "bot", "crashed job", 15, then, hold::LOCK_WAIT).unwrap();
    mac.write("A.md", EDITED.as_bytes());

    let (report, requests) = counted_cycle(mac);
    assert_eq!(requests, 0, "{report:?}");
    assert!(
        report.held.as_ref().is_some_and(|h| h.expired),
        "{report:?}"
    );

    let now = hold::now_ms();
    for (what, refused) in [
        (
            "the holder extends it",
            hold::take(&state, "bot", "again", 15, now, hold::LOCK_WAIT).err(),
        ),
        (
            "the holder releases it",
            hold::release(&state, "bot", now, hold::LOCK_WAIT).err(),
        ),
    ] {
        match refused {
            Some(HoldError::Held(status)) => assert!(status.expired, "{what}"),
            other => panic!("{what}: {other:?}"),
        }
    }
    assert!(
        hold::load(&state).unwrap().is_some(),
        "the expired hold is still there"
    );

    let released = hold::release_any(&state, hold::LOCK_WAIT).unwrap();
    assert_eq!(released.map(|h| h.reason), Some("crashed job".to_owned()));
    let report = mac.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert_eq!(rig.hub.read("A.md"), EDITED);
}

/// A release reads, checks and removes the hold under the cycle lock, as `take` writes it. Without the lock, a
/// release that read A's hold could remove a hold B took after A's was gone, and a cycle would publish B's job
/// halfway through.
#[test]
fn a_release_waits_for_the_cycle_lock_and_removes_nothing_while_another_process_has_it() {
    let rig = rig();
    let state = rig.dev("mac").state_dir();
    let now = hold::now_ms();
    hold::take(&state, "bot", "job", 15, now, hold::LOCK_WAIT).unwrap();

    // Another process (a take, a release or a cycle) has the cycle lock.
    let other = File::options()
        .write(true)
        .open(state_file_lock(&state))
        .unwrap();
    other.try_lock().unwrap();
    let short = Duration::from_millis(100);
    assert!(matches!(
        hold::release(&state, "bot", now, short),
        Err(HoldError::Busy)
    ));
    assert!(matches!(
        hold::release_any(&state, short),
        Err(HoldError::Busy)
    ));
    assert!(
        hold::load(&state).unwrap().is_some(),
        "nothing was removed while the lock was held"
    );

    drop(other);
    assert!(hold::release(&state, "bot", now, short).unwrap().is_some());
    assert_eq!(hold::load(&state).unwrap(), None);
}

/// The person confirms a release of the hold they were shown. When that hold was released and another writer took a
/// new one before the confirmation, the new hold must stay: releasing it would publish that job half done.
#[test]
fn a_release_of_the_shown_hold_leaves_a_hold_taken_after_it_was_shown() {
    let rig = rig();
    let state = rig.dev("mac").state_dir();
    let now = hold::now_ms();
    let shown = hold::take(&state, "a", "job A", 15, now, hold::LOCK_WAIT).unwrap();

    // A finishes and releases; B takes the hold before the person confirms
    hold::release(&state, "a", now + 1, hold::LOCK_WAIT).unwrap();
    let b = hold::take(&state, "b", "job B", 15, now + 2, hold::LOCK_WAIT).unwrap();
    match hold::release_shown(
        &state,
        &shown.holder,
        shown.taken_ms,
        now + 3,
        hold::LOCK_WAIT,
    ) {
        Err(HoldError::Held(status)) => assert_eq!(status.hold, b),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        hold::load(&state).unwrap(),
        Some(b.clone()),
        "B's hold stays"
    );

    // the same holder taking its hold again (an extension, same `taken_ms`) is the same hold
    let extended = hold::take(&state, "b", "job B, part 2", 30, now + 4, hold::LOCK_WAIT).unwrap();
    let released =
        hold::release_shown(&state, &b.holder, b.taken_ms, now + 5, hold::LOCK_WAIT).unwrap();
    assert_eq!(released, Some(extended));
    // the shown hold already gone and nothing else held: nothing to refuse
    assert_eq!(
        hold::release_shown(&state, "b", b.taken_ms, now + 6, hold::LOCK_WAIT).unwrap(),
        None
    );
}
