//! The hub epoch names the base a device built. A hub that becomes a new epoch while a cycle is
//! pushing must not let the rest of that cycle compare the old base with the new epoch's manifest
//! and adopt absences as deletions.

mod cycle_common;

use std::cell::Cell;
use std::sync::Arc;

use basa_sync::cycle::{CycleOptions, Hooks, cycle};
use basa_sync::protocol::{Manifest, PushReply, PushRequest};
use basa_sync::transport::{BlobFetch, Transport, TransportError};
use cycle_common::{FakeHub, Link, Rig, page};

struct ResetAfterPush<'a> {
    link: &'a Link,
    hub: &'a Arc<FakeHub>,
    manifests: Cell<usize>,
}

impl Transport for ResetAfterPush<'_> {
    fn manifest(&self, if_none_match: Option<&str>) -> Result<Option<Manifest>, TransportError> {
        let call = self.manifests.get() + 1;
        self.manifests.set(call);
        if call == 2 {
            // The hub was re-initialized after the push: a new epoch with an empty vault.
            self.hub.set_epoch("epoch-2");
            self.hub.remove("A.md");
            return self.link.manifest(None);
        }
        self.link.manifest(if_none_match)
    }

    fn get_blob(&self, rev: &str, dest: &std::path::Path) -> Result<BlobFetch, TransportError> {
        self.link.get_blob(rev, dest)
    }

    fn put_blob(&self, rev: &str, src: &std::path::Path) -> Result<(), TransportError> {
        self.link.put_blob(rev, src)
    }

    fn push(&self, request: &PushRequest) -> Result<PushReply, TransportError> {
        self.link.push(request)
    }
}

#[test]
fn a_new_epoch_after_a_push_keeps_a_local_edit_instead_of_adopting_a_delete() {
    let r0 = page("pa", "One");
    let r1 = page("pa", "One edited");
    let rig = Rig::new(&["mac"], &[("A.md", r0.as_slice())]);
    rig.settle(1);
    let mac = rig.dev("mac");
    mac.write("A.md", &r1);
    let transport = ResetAfterPush {
        link: &mac.link,
        hub: &rig.hub,
        manifests: Cell::new(0),
    };
    let report = cycle(
        &mac.vault,
        &transport,
        &CycleOptions {
            device: "mac",
            writer: "sync",
            hooks: Hooks::default(),
        },
    );
    assert!(report.errors.is_empty(), "{report:?}");
    assert!(
        mac.exists("A.md"),
        "the edit must survive a hub epoch change: {report:?}"
    );
    assert_eq!(mac.read("A.md"), String::from_utf8(r1.clone()).unwrap());
    assert_eq!(
        rig.hub.read("A.md"),
        String::from_utf8(r1).unwrap(),
        "the edit is pushed to the new epoch's hub"
    );
}
