//! On-demand attachment lifecycle with real vaults and a temporary, in-process hub.
mod cycle_common;

use std::{fs, path::Path};

use basa_sync::cycle::{
    Counts, CycleOptions, CycleReport, download, evict, large_files, mobile_cycle,
};
use basa_sync::protocol::{Manifest, PushReply, PushRequest};
use basa_sync::state::{State, download_dir};
use basa_sync::transport::{BlobFetch, Result, Transport, TransportError};
use cycle_common::{Device, Link, Rig};

const FILE: &str = "attachments/large.pdf";
const LIMIT: usize = 15 * 1024 * 1024;

fn sync(phone: &Device) -> CycleReport {
    let report = mobile_cycle(&phone.vault, &phone.link, &CycleOptions::default());
    assert!(report.complete, "{report:?}");
    report
}

struct Interrupted<'a>(&'a Link);

impl Transport for Interrupted<'_> {
    fn manifest(&self, condition: Option<&str>) -> Result<Option<Manifest>> {
        self.0.manifest(condition)
    }

    fn get_blob(&self, _: &str, dest: &Path) -> Result<BlobFetch> {
        fs::write(dest, b"incomplete").unwrap();
        Err(TransportError::Io("connection lost".into()))
    }

    fn put_blob(&self, _: &str, _: &Path) -> Result<()> {
        panic!("a download must not upload")
    }

    fn push(&self, _: &PushRequest) -> Result<PushReply> {
        panic!("a download must not push")
    }
}

#[test]
fn missing_and_interrupted_downloads_never_become_deletions() {
    let rig = Rig::new(&["phone", "desktop"], &[]);
    let phone = rig.dev("phone");
    let desktop = rig.dev("desktop");
    let data = vec![7; LIMIT + 1];
    rig.hub.write(FILE, &data);
    rig.hub.write("small.bin", &data[..LIMIT]);
    desktop.cycle();
    assert_eq!(sync(phone).adopted.puts, 1);
    assert!(phone.exists("small.bin"));
    assert!(!phone.exists(FILE));
    assert!(!large_files(&phone.vault).unwrap()[0].downloaded);
    assert!(download(&phone.vault, &Interrupted(&phone.link), FILE).is_err());
    assert!(!phone.exists(FILE));
    assert!(
        fs::read_dir(download_dir(&phone.state_dir()))
            .unwrap()
            .next()
            .is_none()
    );
    // A killed process does not run the scratch guard's destructor.
    let partial = download_dir(&phone.state_dir()).join(".basa-tmp-demand");
    fs::write(&partial, b"abandoned bytes").unwrap();
    phone.reopen();
    assert_eq!(sync(phone).pushed.deletes, 0);
    assert!(!partial.exists() && !phone.exists(FILE));
    desktop.cycle();
    assert!(desktop.exists(FILE) && rig.hub.exists(FILE));
    download(&phone.vault, &phone.link, FILE).unwrap();
    assert_eq!(fs::read(phone.root.join(FILE)).unwrap(), data);
    assert!(large_files(&phone.vault).unwrap()[0].downloaded);
    // A true deletion of a downloaded file still propagates.
    phone.remove(FILE);
    assert_eq!(sync(phone).pushed.deletes, 1);
    desktop.cycle();
    assert!(!desktop.exists(FILE) && !rig.hub.exists(FILE));
}

#[test]
fn upgrade_evict_reopen_and_download_again_preserves_other_devices() {
    let rig = Rig::new(&["phone", "desktop"], &[]);
    let phone = rig.dev("phone");
    let desktop = rig.dev("desktop");
    let data = vec![3; LIMIT + 1];
    rig.hub.write(FILE, &data);
    desktop.cycle();
    phone.cycle(); // old, eager policy; checkpoint has no large-file catalogue
    phone.reopen();
    sync(phone);
    assert!(large_files(&phone.vault).unwrap()[0].downloaded);
    evict(&phone.vault, FILE).unwrap();
    assert!(!phone.exists(FILE));
    assert!(
        !State::load(&phone.state_dir())
            .unwrap()
            .base
            .entries
            .contains_key(FILE)
    );
    phone.reopen();
    assert_eq!(sync(phone).pushed.deletes, 0);
    desktop.cycle();
    assert!(desktop.exists(FILE) && rig.hub.exists(FILE));
    download(&phone.vault, &phone.link, FILE).unwrap();
    assert_eq!(fs::read(phone.root.join(FILE)).unwrap(), data);
    // Either a stop before eviction's unlink or a stop after download's rename:
    // the durable checkpoint is remote-only, but the entire verified copy still exists.
    let mut interrupted = State::load(&phone.state_dir()).unwrap();
    interrupted.base.entries.remove(FILE).unwrap();
    interrupted.store(&phone.state_dir()).unwrap();
    phone.reopen();
    let resumed = sync(phone);
    assert_eq!(resumed.pushed, Counts::default());
    assert!(large_files(&phone.vault).unwrap()[0].downloaded);
    phone.write(FILE, b"offline edit");
    assert!(evict(&phone.vault, FILE).is_err());
    assert_eq!(phone.read(FILE), "offline edit");
    assert_eq!(sync(phone).pushed.puts, 1);
    assert_eq!(rig.hub.read(FILE), "offline edit");
}

#[test]
fn eviction_requires_a_completed_exchange_with_the_configured_hub() {
    let rig = Rig::new(&["phone", "desktop"], &[]);
    let phone = rig.dev("phone");
    let desktop = rig.dev("desktop");
    let data = vec![5; LIMIT + 1];
    rig.hub.write(FILE, &data);
    desktop.cycle();
    sync(phone);
    download(&phone.vault, &phone.link, FILE).unwrap();
    assert!(phone.exists(FILE));

    // A new hub that has not reconciled its manifest keeps the old catalogue, but cannot
    // authorize removing the only local copy.
    let elsewhere = basa_sync::state::HubConfig {
        url: "https://other-hub.test".to_owned(),
        device: "phone".to_owned(),
    };
    elsewhere.store(&phone.state_dir()).unwrap();
    assert!(evict(&phone.vault, FILE).is_err());
    assert!(phone.exists(FILE));
    assert!(
        State::load(&phone.state_dir())
            .unwrap()
            .base
            .entries
            .contains_key(FILE)
    );

    // Returning to the original URL is a new configuration too: a completed exchange is
    // still required before the download can be removed.
    basa_sync::state::HubConfig {
        url: "https://hub.test".to_owned(),
        device: "phone".to_owned(),
    }
    .store(&phone.state_dir())
    .unwrap();
    assert!(evict(&phone.vault, FILE).is_err());
    sync(phone);
    evict(&phone.vault, FILE).unwrap();
    assert!(!phone.exists(FILE));
}

#[test]
fn remote_replacement_invalidates_cached_bytes_without_an_eager_download() {
    let rig = Rig::new(&["phone"], &[(FILE, b"old")]);
    let phone = rig.dev("phone");
    sync(phone);
    rig.hub.write(FILE, &vec![1; LIMIT + 1]);
    phone.write("another.txt", b"send me too");
    assert_eq!(sync(phone).pushed.puts, 1);
    assert!(!phone.exists(FILE));
    assert!(rig.hub.exists(FILE));
    rig.hub.write(FILE, b"current");
    assert!(download(&phone.vault, &phone.link, FILE).is_err());
    sync(phone);
    assert_eq!(phone.read(FILE), "current");
    assert!(large_files(&phone.vault).unwrap().is_empty());
}
