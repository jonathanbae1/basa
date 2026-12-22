//! `basa sync` against the real hub process: one cycle over HTTP, the report on standard
//! output, `hub.json` kept in the state directory, and the refusals the command makes before it sends anything.
//! The push route is the hub applier's own acceptance (next to the hub); here the device only takes.

mod serve_common;
mod support;

use basa_vault::session::{OpenOptions, Vault};
use serde_json::Value;
use serve_common::*;
use std::fs;
use std::path::Path;
use std::process::Stdio;
use support::TestVault;

/// Sets the file's Unix mode. Windows has no mode bits: the file keeps the folder's access list, which is the user's.
fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// A device vault (its own state directory) and a token file in its scratch folder.
struct Device {
    v: TestVault,
}

impl Device {
    fn new(label: &str) -> Device {
        Device {
            v: TestVault::empty(label),
        }
    }

    fn token_file(&self, token: &str, mode: u32) -> String {
        let path = self.v.scratch().join(format!("token-{mode:o}"));
        fs::write(&path, format!("{token}\n")).unwrap();
        set_mode(&path, mode);
        path.to_string_lossy().into_owned()
    }

    /// `basa sync --vault <device> <args>`: exit code and the JSON reply.
    fn sync(&self, args: &[&str]) -> (i32, Value) {
        let out = basa()
            .arg("sync")
            .args(args)
            .arg("--vault")
            .arg(&self.v.vault)
            .env("BASA_STATE_DIR", &self.v.state)
            .stdin(Stdio::null())
            .output()
            .expect("run basa sync");
        let reply = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "stdout is not JSON ({e}): {}",
                String::from_utf8_lossy(&out.stdout)
            )
        });
        (out.status.code().unwrap_or(-1), reply)
    }

    fn hub_json(&self) -> Value {
        let dir = fs::read_dir(self.v.state.join("vaults"))
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path();
        serde_json::from_slice(&fs::read(dir.join("sync").join("hub.json")).unwrap()).unwrap()
    }
}

fn hub_vault(label: &str) -> TestVault {
    TestVault::with_files(
        label,
        &[
            (
                "Projects/Plan.md",
                b"---\nid: k3f9a2\n---\n# Plan\n\nText\n",
            ),
            ("Projects/Plan/Sub.md", b"---\nid: s1\n---\nSub\n"),
            ("img/cat.png", b"\x89PNG not really"),
        ],
    )
}

fn read_tree(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue; // the hub's .git is not synced
            }
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = std::collections::BTreeMap::default();
    visit(root, root, &mut out);
    out
}

#[test]
fn a_first_sync_takes_the_hub_s_files_over_http_and_remembers_the_hub() {
    let hub = hub_vault("sync-cli-hub");
    init(&hub);
    let token = add_token(&hub, "laptop", false);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);

    let device = Device::new("sync-cli-device");
    let token_file = device.token_file(&token, 0o600);
    let (code, report) = device.sync(&[
        "--hub",
        &url,
        "--token-file",
        &token_file,
        "--device",
        "laptop",
    ]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["errors"], serde_json::json!([]), "{report}");
    assert_eq!(report["device"], "laptop");
    assert_eq!(report["adopted"]["puts"], 3, "{report}");
    assert_eq!(report["complete"], true, "{report}");
    assert_eq!(report["epoch"], server.epoch.as_str());
    assert_eq!(
        read_tree(&device.v.vault),
        read_tree(&hub.vault),
        "the device holds what the hub holds"
    );
    assert_eq!(
        device.hub_json(),
        serde_json::json!({ "url": url, "device": "laptop" })
    );

    // The second run needs only the token, and finds nothing to do.
    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["adopted"]["puts"], 0, "{report}");
    assert_eq!(report["pushed"]["puts"], 0, "{report}");
    assert_eq!(report["epoch_changed"], false, "{report}");
    assert_eq!(report["device"], "laptop", "the device name is remembered");

    // A change on the hub arrives at the next run.
    hub.write(
        "Projects/Plan.md",
        b"---\nid: k3f9a2\n---\n# Plan\n\nText, edited on the hub\n",
    );
    wait_for("the hub sees its file change", 20, || {
        let manifest = server.manifest(&token);
        entry(&manifest, "Projects/Plan.md")
            .filter(|e| e["size"].as_u64() > Some(40))
            .map(|_| ())
    });
    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["adopted"]["puts"], 1, "{report}");
    assert!(
        String::from_utf8_lossy(&fs::read(device.v.path("Projects/Plan.md")).unwrap())
            .contains("edited on the hub")
    );
}

/// A page whose file has no `id:` (put on the hub directly, as a first deployment from the tracker fixture does)
/// gets the hub's id before any device reads it. Before, each device wrote an id of its own on adopt and the hub
/// refused every later push of that page.
#[test]
fn a_page_without_an_id_gets_the_hub_s_and_a_device_s_edit_of_it_is_applied() {
    let hub = TestVault::with_files(
        "sync-cli-hub-noid",
        &[("Tracker/Row.md", b"# Row\n\nStatus: open\n")],
    );
    init(&hub);
    let token = add_token(&hub, "laptop", false);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let on_hub = hub.read_text("Tracker/Row.md");
    assert!(
        on_hub.starts_with("---\nid: \""),
        "the hub wrote its id at start: {on_hub}"
    );

    let device = Device::new("sync-cli-device-noid");
    let token_file = device.token_file(&token, 0o600);
    let (code, report) = device.sync(&[
        "--hub",
        &url,
        "--token-file",
        &token_file,
        "--device",
        "laptop",
    ]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(
        fs::read_to_string(device.v.path("Tracker/Row.md")).unwrap(),
        on_hub,
        "adopted as the hub holds it"
    );

    let edited = on_hub.replace("Status: open", "Status: closed");
    fs::write(device.v.path("Tracker/Row.md"), &edited).unwrap();
    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["rejected"], serde_json::json!([]), "{report}");
    assert_eq!(report["pushed"]["puts"], 1, "{report}");
    assert_eq!(report["complete"], true, "{report}");
    assert_eq!(hub.read_text("Tracker/Row.md"), edited);

    // The other way (a Markdown file copied into a device's vault from another app): a device pushes a page
    // without an `id:`, the hub's create writes its id, and the device takes the hub's bytes.
    fs::write(device.v.path("Tracker/New.md"), "# New\n").unwrap();
    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 0, "{report}");
    let created = hub.read_text("Tracker/New.md");
    assert!(created.starts_with("---\nid: \""), "{created}");
    for _ in 0..2 {
        let (code, report) = device.sync(&["--token-file", &token_file]);
        assert_eq!(code, 0, "{report}");
        assert_eq!(report["rejected"], serde_json::json!([]), "{report}");
    }
    assert_eq!(
        fs::read_to_string(device.v.path("Tracker/New.md")).unwrap(),
        created
    );
    assert_eq!(read_tree(&device.v.vault), read_tree(&hub.vault));
}

#[test]
fn a_refused_token_stops_the_cycle_with_exit_code_1_and_changes_nothing() {
    let hub = hub_vault("sync-cli-hub-401");
    init(&hub);
    let agent = add_token(&hub, "bot", true);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let device = Device::new("sync-cli-device-401");

    for (what, token) in [
        ("an unknown token", "not-a-token"),
        ("an agent token", agent.as_str()),
    ] {
        let token_file = device.token_file(token, 0o600);
        let (code, report) = device.sync(&["--hub", &url, "--token-file", &token_file]);
        assert_eq!(code, 1, "{what}: {report}");
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{what}: {report}");
        assert!(
            errors[0].as_str().unwrap().contains("refused the token"),
            "{what}: {report}"
        );
        assert_eq!(report["code"], "io");
        assert!(
            read_tree(&device.v.vault).is_empty(),
            "{what}: the vault is untouched"
        );
    }
}

#[test]
fn the_command_refuses_before_it_sends_anything() {
    let device = Device::new("sync-cli-refuse");
    let closed = device.token_file("secret", 0o600);
    let empty = {
        let path = device.v.scratch().join("empty-token");
        fs::write(&path, "\n").unwrap();
        set_mode(&path, 0o600);
        path.to_string_lossy().into_owned()
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut cases: Vec<(&str, Vec<&str>, &str)> = vec![
        (
            "no token file",
            vec!["--hub", "https://hub.example"],
            "--token-file",
        ),
        (
            "an empty token file",
            vec!["--hub", "https://hub.example", "--token-file", &empty],
            "is empty",
        ),
        (
            "a token file that is not there",
            vec![
                "--hub",
                "https://hub.example",
                "--token-file",
                "/nonexistent/t",
            ],
            "cannot read",
        ),
        (
            "the first sync without --hub",
            vec!["--token-file", &closed],
            "--hub",
        ),
        (
            "plain http to another host",
            vec!["--hub", "http://hub.example", "--token-file", &closed],
            "HTTPS only",
        ),
        (
            "an unknown flag",
            vec!["--hub", "https://h", "--token-file", &closed, "--nope"],
            "unexpected argument",
        ),
        (
            "a flag twice",
            vec![
                "--hub",
                "https://h",
                "--hub",
                "https://h",
                "--token-file",
                &closed,
            ],
            "twice",
        ),
    ];
    // only a Unix file has mode bits that can let others read it (`read_token` checks them there)
    #[cfg(unix)]
    let open = device.token_file("secret", 0o644);
    #[cfg(unix)]
    cases.insert(
        1,
        (
            "a token file others can read",
            vec!["--hub", "https://hub.example", "--token-file", &open],
            "chmod 600",
        ),
    );
    for (what, args, needle) in cases {
        let (code, reply) = device.sync(&args);
        assert_eq!(code, 2, "{what}: {reply}");
        assert!(
            reply["message"].as_str().unwrap().contains(needle),
            "{what}: {reply}"
        );
    }
    assert!(read_tree(&device.v.vault).is_empty());
}

#[test]
fn a_hub_that_is_not_running_is_an_error_report_not_a_crash() {
    let device = Device::new("sync-cli-down");
    let token_file = device.token_file("secret", 0o600);
    // Nothing listens on port 1.
    let (code, report) = device.sync(&["--hub", "http://127.0.0.1:1", "--token-file", &token_file]);
    assert_eq!(code, 1, "{report}");
    assert!(
        report["errors"][0]
            .as_str()
            .unwrap()
            .contains("cannot reach the hub"),
        "{report}"
    );
}

#[test]
fn the_help_describes_sync() {
    let out = basa().args(["help", "sync"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("basa sync --workspace") && text.contains("--token-file"),
        "{text}"
    );
    let out = basa().args(["help", "all"]).output().unwrap();
    let catalog = String::from_utf8_lossy(&out.stdout);
    assert!(catalog.contains("  sync --hub"), "{catalog}");
}

#[test]
fn the_http_transport_streams_blobs_both_ways_and_maps_the_hub_s_answers() {
    use basa_sync::protocol::manifest_etag;
    use basa_sync::{BlobFetch, HttpTransport, Transport, TransportError};

    let hub = hub_vault("sync-cli-transport");
    init(&hub);
    let token = add_token(&hub, "laptop", false);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let transport = HttpTransport::new(&url, &token).unwrap();
    let scratch = hub.scratch();

    // manifest: a body, then 304 for its own etag
    let manifest = transport.manifest(None).unwrap().expect("a manifest");
    assert_eq!(manifest.epoch, server.epoch);
    assert_eq!(manifest.entries.len(), 3);
    let etag = manifest_etag(&manifest.epoch, manifest.seq);
    assert!(
        transport.manifest(Some(&etag)).unwrap().is_none(),
        "304 is None"
    );

    // get_blob: a file the hub holds, streamed to the destination; an unknown revision is NotFound
    let cat = manifest
        .entries
        .iter()
        .find(|e| e.path == "img/cat.png")
        .unwrap();
    let dest = scratch.join("cat.png");
    assert_eq!(
        transport.get_blob(&cat.rev, &dest).unwrap(),
        BlobFetch::Found
    );
    assert_eq!(fs::read(&dest).unwrap(), b"\x89PNG not really");
    assert_eq!(
        transport
            .get_blob(&"0".repeat(64), &scratch.join("none"))
            .unwrap(),
        BlobFetch::NotFound
    );

    // put_blob: bytes whose hash is the revision are accepted and land in the hub's incoming store; a wrong
    // revision is refused (400) and nothing is stored
    let bytes = b"uploaded bytes".to_vec();
    let src = scratch.join("up.bin");
    fs::write(&src, &bytes).unwrap();
    transport.put_blob(&hash(&bytes), &src).unwrap();
    let refused = transport
        .put_blob(&hash(b"something else"), &src)
        .unwrap_err();
    assert!(
        matches!(refused, TransportError::Status { status: 400, .. }),
        "{refused:?}"
    );

    // a token the hub does not know
    let stranger = HttpTransport::new(&url, "not-a-token").unwrap();
    assert!(matches!(
        stranger.manifest(None).unwrap_err(),
        TransportError::Unauthorized(_)
    ));

    // a hub that is not there
    let down = HttpTransport::new("http://127.0.0.1:1", &token).unwrap();
    assert!(matches!(
        down.manifest(None).unwrap_err(),
        TransportError::Io(_)
    ));
}

#[test]
fn two_devices_sync_through_the_real_hub_an_edit_a_new_file_and_a_conflict() {
    let hub = TestVault::with_files(
        "sync-cli-two",
        &[
            ("Plan.md", b"---\nid: k3f9a2\n---\nOne\n\nTwo\n\nThree\n"),
            ("img/cat.png", b"\x89PNG not really"),
        ],
    );
    init(&hub);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let alice = Device::new("sync-cli-alice");
    let bob = Device::new("sync-cli-bob");
    let a_token = alice.token_file(&add_token(&hub, "alice", false), 0o600);
    let b_token = bob.token_file(&add_token(&hub, "bob", false), 0o600);
    let sync = |d: &Device, token: &str, name: &str| {
        let (code, report) = d.sync(&["--hub", &url, "--token-file", token, "--device", name]);
        assert_eq!(code, 0, "{name}: {report}");
        assert_eq!(report["errors"], serde_json::json!([]), "{name}: {report}");
        report
    };
    sync(&alice, &a_token, "alice");
    sync(&bob, &b_token, "bob");

    // An edit, a new page and a new file travel from alice to bob through the hub.
    fs::write(
        alice.v.path("Plan.md"),
        b"---\nid: k3f9a2\n---\nOne by alice\n\nTwo\n\nThree\n",
    )
    .unwrap();
    fs::write(alice.v.path("New.md"), b"---\nid: n1\n---\nnew page\n").unwrap();
    fs::write(alice.v.path("img/dog.png"), b"\x89PNG dog").unwrap();
    let report = sync(&alice, &a_token, "alice");
    assert_eq!(report["pushed"]["puts"], 3, "{report}");
    let report = sync(&bob, &b_token, "bob");
    assert_eq!(report["adopted"]["puts"], 3, "{report}");
    assert_eq!(read_tree(&bob.v.vault), read_tree(&alice.v.vault));
    assert_eq!(read_tree(&bob.v.vault), read_tree(&hub.vault));

    // Both edit the same block while apart: the hub keeps alice's page and one copy of bob's.
    fs::write(
        alice.v.path("Plan.md"),
        b"---\nid: k3f9a2\n---\nOne by alice\n\nTwo by alice\n\nThree\n",
    )
    .unwrap();
    fs::write(
        bob.v.path("Plan.md"),
        b"---\nid: k3f9a2\n---\nOne by alice\n\nTwo by bob\n\nThree\n",
    )
    .unwrap();
    sync(&alice, &a_token, "alice");
    let report = sync(&bob, &b_token, "bob");
    assert_eq!(report["conflicts"].as_array().unwrap().len(), 1, "{report}");
    sync(&alice, &a_token, "alice");
    let (hub_tree, alice_tree, bob_tree) = (
        read_tree(&hub.vault),
        read_tree(&alice.v.vault),
        read_tree(&bob.v.vault),
    );
    assert_eq!(alice_tree, hub_tree);
    assert_eq!(bob_tree, hub_tree);
    let copies: Vec<&String> = hub_tree
        .keys()
        .filter(|p| p.starts_with("Plan (conflict bob"))
        .collect();
    assert_eq!(copies.len(), 1, "{:?}", hub_tree.keys().collect::<Vec<_>>());
    assert!(String::from_utf8_lossy(&hub_tree[copies[0]]).contains("Two by bob"));
    assert!(String::from_utf8_lossy(&hub_tree["Plan.md"]).contains("Two by alice"));
}

/// Removing a task moves its file into `.trash/`, and Empty Trash deletes it for good. Both reach the hub,
/// including a task created and removed between two runs, whose first appearance is in the trash. The hub
/// used to refuse a delete in `.trash/` and a put of a file that is not a page there, on every cycle, so
/// the device never had a complete sync again.
#[test]
fn a_removed_task_and_an_emptied_trash_reach_the_hub() {
    use basa_vault::personal::{self, Data, Todo};
    let hub = hub_vault("sync-cli-trash-hub");
    init(&hub);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let device = Device::new("sync-cli-trash-device");
    let token = device.token_file(&add_token(&hub, "laptop", false), 0o600);
    let sync = || {
        let (code, report) =
            device.sync(&["--hub", &url, "--token-file", &token, "--device", "laptop"]);
        assert_eq!(code, 0, "{report}");
        assert_eq!(report["rejected"], serde_json::json!([]), "{report}");
        assert_eq!(report["complete"], true, "{report}");
        report
    };
    let in_trash = |root: &Path| -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root.join(".trash"))
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    };
    sync();

    let kept = Data {
        tasks: vec![Todo::new("Water the plants".into())],
        lists: Vec::new(),
    };
    personal::save(&device.v.vault, &Data::default(), &kept).unwrap();
    sync();
    // One task removed after it synced (a move into the trash), one created and removed in between.
    let brief = Data {
        tasks: vec![Todo::new("Call the vet".into())],
        lists: Vec::new(),
    };
    personal::save(&device.v.vault, &Data::default(), &brief).unwrap();
    personal::save(&device.v.vault, &brief, &Data::default()).unwrap();
    personal::save(&device.v.vault, &kept, &Data::default()).unwrap();
    let mut trashed = vec![
        format!("task-{}.json", brief.tasks[0].id),
        format!("task-{}.json", kept.tasks[0].id),
    ];
    trashed.sort();
    assert_eq!(in_trash(&device.v.vault), trashed);
    sync();
    assert_eq!(
        in_trash(&hub.vault),
        trashed,
        "both removed tasks are in the hub's trash"
    );

    let mut vault = Vault::open(
        &device.v.vault,
        OpenOptions {
            state_root: Some(device.v.state.clone()),
        },
    )
    .unwrap();
    assert_eq!(
        vault.empty_trash("app").outcome,
        basa_core::ops::Outcome::Applied
    );
    drop(vault);
    assert_eq!(in_trash(&device.v.vault), Vec::<String>::new());
    let report = sync();
    assert_eq!(report["pushed"]["deletes"], 2, "{report}");
    assert_eq!(
        in_trash(&hub.vault),
        Vec::<String>::new(),
        "the emptied trash is empty on the hub too"
    );
}

/// An agent's sync hold stops `basa sync` before it walks or sends anything; the holder's release, or the
/// person's `--release true`, lets the next run publish the job in one push. The hub's door has no hold.
#[test]
fn a_sync_hold_pauses_basa_sync_until_it_is_released() {
    let hub = hub_vault("sync-cli-hold-hub");
    init(&hub);
    let token = add_token(&hub, "laptop", false);
    let agent = add_token(&hub, "bot", true);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let device = Device::new("sync-cli-hold");
    let token_file = device.token_file(&token, 0o600);
    let (code, report) = device.sync(&[
        "--hub",
        &url,
        "--token-file",
        &token_file,
        "--device",
        "laptop",
    ]);
    assert_eq!(code, 0, "{report}");

    let (code, reply) = device.sync(&[
        "hold",
        "--reason",
        "bulk import",
        "--minutes",
        "10",
        "--writer",
        "bot",
    ]);
    assert_eq!(code, 0, "{reply}");
    assert_eq!(reply["hold"]["holder"], "bot", "{reply}");
    assert_eq!(reply["hold"]["expired"], false, "{reply}");
    let edited = b"---\nid: k3f9a2\n---\n# Plan\n\nText, edited under the hold\n";
    fs::write(device.v.path("Projects/Plan.md"), edited).unwrap();
    let seq = server.manifest(&token)["seq"].clone();

    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["code"], "held", "{report}");
    assert_eq!(report["held"]["holder"], "bot", "{report}");
    assert_eq!(report["pushed"]["puts"], 0, "{report}");
    assert_eq!(server.manifest(&token)["seq"], seq, "the hub saw nothing");
    assert!(!hub.read_text("Projects/Plan.md").contains("under the hold"));

    let (code, status) = device.sync(&["status"]);
    assert_eq!(
        (code, &status["hold"]["reason"]),
        (0, &serde_json::json!("bulk import")),
        "{status}"
    );
    let (code, refused) = device.sync(&["release", "--writer", "other"]);
    assert_eq!(code, 1, "{refused}");
    assert_eq!(refused["code"], "lock_timeout", "{refused}");
    assert_eq!(refused["detail"]["reason"], "held", "{refused}");
    let (code, released) = device.sync(&["release", "--writer", "bot"]);
    assert_eq!(code, 0, "{released}");
    assert_eq!(released["released"]["holder"], "bot", "{released}");
    let (_, status) = device.sync(&["status"]);
    assert_eq!(status["hold"], Value::Null, "{status}");

    let (code, report) = device.sync(&["--token-file", &token_file]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["pushed"]["puts"], 1, "{report}");
    assert_eq!(hub.read_bytes("Projects/Plan.md"), edited);

    // The person's override releases another writer's hold and syncs in the same run.
    let (code, _) = device.sync(&["hold", "--reason", "second job", "--writer", "bot"]);
    assert_eq!(code, 0);
    let (code, report) = device.sync(&["--token-file", &token_file, "--release", "true"]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["released"]["reason"], "second job", "{report}");
    assert_eq!(report["held"], Value::Null, "{report}");

    // The hub's HTTP door answers not_supported and keeps no hold.
    let response = server.call(
        &agent,
        "sync_hold",
        &serde_json::json!({ "reason": "on the hub" }),
    );
    let reply = response.json();
    assert_eq!(reply["code"], "invalid", "{reply}");
    assert_eq!(reply["detail"]["reason"], "not_supported", "{reply}");
}

/// A page an agent writes through the hub's door is adopted on a device under `agent`, and
/// the device's Inbox (`Vault::agent_changes`, what the app's Inbox reads) lists it; a page another device pushed is
/// adopted as `sync`, and the Inbox leaves it out.
#[test]
fn an_agent_s_hub_write_is_adopted_under_its_name_and_a_device_s_push_as_sync() {
    let hub = hub_vault("sync-cli-origin-hub");
    init(&hub);
    let agent = add_token(&hub, "agent", true);
    let laptop_token = add_token(&hub, "laptop", false);
    let desk_token = add_token(&hub, "desk", false);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let laptop = Device::new("sync-cli-origin-laptop");
    let desk = Device::new("sync-cli-origin-desk");
    let (laptop_file, desk_file) = (
        laptop.token_file(&laptop_token, 0o600),
        desk.token_file(&desk_token, 0o600),
    );
    for (device, file, name) in [
        (&laptop, &laptop_file, "laptop"),
        (&desk, &desk_file, "desk"),
    ] {
        let (code, report) = device.sync(&["--hub", &url, "--token-file", file, "--device", name]);
        assert_eq!(code, 0, "{report}");
    }
    let newest_writer = |device: &Device, page: &str| {
        let history = device.v.cli().run(&["page", "history", page]);
        history.json["versions"][0]["writer"]
            .as_str()
            .map_or_else(|| panic!("{}", history.describe()), str::to_owned)
    };

    // An agent edits a page through the hub's door: the manifest names it as the writer of that revision
    let read = server
        .call(
            &agent,
            "read_page",
            &serde_json::json!({ "page": "Projects/Plan.md" }),
        )
        .json();
    let wrote = server
        .call(&agent, "edit_page", &serde_json::json!({
            "page": "Projects/Plan.md", "base_revision": read["revision"], "content": "# Plan\n\nText, by an agent\n",
        }))
        .json();
    assert_eq!(wrote["outcome"], "applied", "{wrote}");
    let manifest = wait_for("the hub publishes the agent's edit", 20, || {
        let manifest = server.manifest(&laptop_token);
        (entry(&manifest, "Projects/Plan.md")?["rev"] == wrote["revision"]).then_some(manifest)
    });
    assert_eq!(
        manifest["by"],
        serde_json::json!({ "Projects/Plan.md": "agent" }),
        "{manifest}"
    );

    let (code, report) = laptop.sync(&["--token-file", &laptop_file]);
    assert_eq!(
        (code, report["adopted"]["puts"].as_u64()),
        (0, Some(1)),
        "{report}"
    );
    assert_eq!(
        newest_writer(&laptop, "Projects/Plan.md"),
        "agent",
        "the laptop journaled the adopt under the agent's name"
    );

    // the laptop's own edit reaches the desk as `sync`, and the hub names no writer for it
    fs::write(
        laptop.v.path("Projects/Plan/Sub.md"),
        b"---\nid: s1\n---\nSub, edited on the laptop\n",
    )
    .unwrap();
    let (code, report) = laptop.sync(&["--token-file", &laptop_file]);
    assert_eq!(
        (code, report["pushed"]["puts"].as_u64()),
        (0, Some(1)),
        "{report}"
    );
    let manifest = server.manifest(&desk_token);
    assert_eq!(
        manifest["by"],
        serde_json::json!({ "Projects/Plan.md": "agent" }),
        "a device's push is not an agent's: {manifest}"
    );
    let (code, report) = desk.sync(&["--token-file", &desk_file]);
    assert_eq!(
        (code, report["adopted"]["puts"].as_u64()),
        (0, Some(2)),
        "{report}"
    );
    assert_eq!(newest_writer(&desk, "Projects/Plan/Sub.md"), "sync");
    assert_eq!(newest_writer(&desk, "Projects/Plan.md"), "agent");

    // the desk's Inbox, read from its vault and state as `basa sync` left them, the way the app reads it
    let vault = Vault::open(
        &desk.v.vault,
        OpenOptions {
            state_root: Some(desk.v.state.clone()),
        },
    )
    .unwrap();
    let inbox: Vec<(String, String, Option<String>)> = vault
        .agent_changes(0)
        .unwrap()
        .into_iter()
        .map(|c| (c.path, c.writer, c.new))
        .collect();
    let agent_rev = wrote["revision"].as_str().map(str::to_owned);
    assert!(
        inbox.contains(&("Projects/Plan.md".to_owned(), "agent".to_owned(), agent_rev)),
        "the Inbox lists the agent's revision: {inbox:?}"
    );
    assert!(
        !inbox
            .iter()
            .any(|(path, ..)| path == "Projects/Plan/Sub.md"),
        "the laptop's push is not an agent change: {inbox:?}"
    );
    assert!(
        inbox.iter().all(|(_, writer, _)| writer == "agent"),
        "{inbox:?}"
    );
}

/// The Inbox's read state goes through the hub in both directions: an agent writes through the hub's door, the desk
/// marks the change read, the laptop's exchange shows it read, and the laptop's mark unread follows back. The exchange is
/// the library's (`basa_sync::inbox::Store`), the way the app runs it; no command line marks anything read.
#[test]
fn the_inbox_read_state_follows_the_person_between_devices_through_the_hub() {
    use basa_sync::HttpTransport;
    use basa_sync::inbox::{Action, Store};
    use basa_vault::journal::unix_ms;

    let hub = hub_vault("sync-cli-inbox-hub");
    init(&hub);
    let agent = add_token(&hub, "agent", true);
    let laptop_token = add_token(&hub, "laptop", false);
    let desk_token = add_token(&hub, "desk", false);
    let server = Server::start(&hub);
    let url = format!("http://{}", server.addr);
    let laptop = Device::new("sync-cli-inbox-laptop");
    let desk = Device::new("sync-cli-inbox-desk");
    let (laptop_file, desk_file) = (
        laptop.token_file(&laptop_token, 0o600),
        desk.token_file(&desk_token, 0o600),
    );
    for (device, file, name) in [
        (&laptop, &laptop_file, "laptop"),
        (&desk, &desk_file, "desk"),
    ] {
        let (code, report) = device.sync(&["--hub", &url, "--token-file", file, "--device", name]);
        assert_eq!(code, 0, "{report}");
    }
    let read = server
        .call(
            &agent,
            "read_page",
            &serde_json::json!({ "page": "Projects/Plan.md" }),
        )
        .json();
    let wrote = server
        .call(&agent, "edit_page", &serde_json::json!({
            "page": "Projects/Plan.md", "base_revision": read["revision"], "content": "# Plan\n\nText, by an agent\n",
        }))
        .json();
    assert_eq!(wrote["outcome"], "applied", "{wrote}");
    wait_for("the hub publishes the agent's edit", 20, || {
        (entry(&server.manifest(&laptop_token), "Projects/Plan.md")?["rev"] == wrote["revision"])
            .then_some(())
    });
    for (device, file) in [(&laptop, &laptop_file), (&desk, &desk_file)] {
        let (code, report) = device.sync(&["--token-file", file]);
        assert_eq!(code, 0, "{report}");
    }

    // each device lists the same change under the same key
    let open = |device: &Device| {
        Vault::open(
            &device.v.vault,
            OpenOptions {
                state_root: Some(device.v.state.clone()),
            },
        )
        .unwrap()
    };
    let (laptop_vault, desk_vault) = (open(&laptop), open(&desk));
    let keys: Vec<(String, u64)> = [&laptop_vault, &desk_vault]
        .iter()
        .map(|vault| {
            let change = vault
                .agent_changes(0)
                .unwrap()
                .into_iter()
                .find(|c| c.writer == "agent")
                .expect("the agent's change is in the Inbox");
            (
                format!("{}@{}", change.page_id, change.new.unwrap()),
                change.t_ms,
            )
        })
        .collect();
    assert_eq!(
        keys[0].0, keys[1].0,
        "one change has one key on every device"
    );
    let (key, _) = keys[0].clone();

    let laptop_store = Store::new(laptop_vault.state_dir());
    let desk_store = Store::new(desk_vault.state_dir());
    let laptop_hub = HttpTransport::new(&url, &laptop_token).unwrap();
    let desk_hub = HttpTransport::new(&url, &desk_token).unwrap();
    let state_of = |store: &Store| {
        store
            .load(unix_ms())
            .unwrap()
            .entries
            .get(&key)
            .map(|e| e.s)
    };

    // the desk marks it read and sends it; the laptop's exchange brings it in
    desk_store
        .act(&[keys[1].clone()], Action::Read, unix_ms())
        .unwrap();
    assert!(
        !desk_store.sync(&desk_hub, unix_ms()).unwrap(),
        "nothing came in for the desk"
    );
    assert_eq!(state_of(&laptop_store), None);
    assert!(laptop_store.sync(&laptop_hub, unix_ms()).unwrap());
    assert_eq!(state_of(&laptop_store), Some(Action::Read));
    assert!(
        !laptop_store.sync(&laptop_hub, unix_ms()).unwrap(),
        "a second exchange changes nothing"
    );

    // the laptop marks it unread; the desk follows
    laptop_store
        .act(&[keys[0].clone()], Action::Unread, unix_ms())
        .unwrap();
    laptop_store.sync(&laptop_hub, unix_ms()).unwrap();
    assert!(desk_store.sync(&desk_hub, unix_ms()).unwrap());
    assert_eq!(state_of(&desk_store), Some(Action::Unread));

    // a device that lost its local copy erases nothing: it learns the state from the hub
    let fresh = TestVault::empty("sync-cli-inbox-fresh");
    let fresh_store = Store::new(&fresh.state);
    assert!(fresh_store.sync(&desk_hub, unix_ms()).unwrap());
    assert_eq!(state_of(&fresh_store), Some(Action::Unread));
    assert_eq!(state_of(&desk_store), Some(Action::Unread));

    // the real transport reads the ETag, and a request that names it is answered 304
    use basa_sync::Transport;
    let fetched = desk_hub.inbox(None).unwrap().expect("a map");
    let etag = fetched.etag.clone().expect("an ETag");
    assert!(
        desk_hub.inbox(Some(&etag)).unwrap().is_none(),
        "304 for the same map"
    );
    assert!(!desk_store.sync(&desk_hub, unix_ms()).unwrap());
    assert!(
        !desk_store.sync(&desk_hub, unix_ms()).unwrap(),
        "an unchanged map is not sent again"
    );

    // an agent token is refused
    let agent_hub = HttpTransport::new(&url, &agent).unwrap();
    assert!(matches!(
        desk_store.sync(&agent_hub, unix_ms()),
        Err(basa_sync::inbox::InboxError::Transport(
            basa_sync::TransportError::Unauthorized(_)
        ))
    ));
}

/// `app`, `sync` and `hub` are Basa's own writer names; no agent or token may take one.
#[test]
fn the_reserved_writer_names_are_refused() {
    let hub = hub_vault("sync-cli-reserved");
    init(&hub);
    for name in ["app", "sync", "hub"] {
        let (code, reply) = serve_cmd(&hub, &["token", "add", name, "--agent"]);
        assert_ne!(code, 0, "token add {name}: {reply}");
        let page = hub
            .cli()
            .run(&["--writer", name, "page", "read", "Projects/Plan.md"]);
        assert_eq!(page.exit, Some(2), "{}", page.describe());
        assert_eq!(page.reason(), Some("bad_writer"), "{}", page.describe());
        let mcp = basa()
            .args(["mcp", "--vault"])
            .arg(&hub.vault)
            .args(["--writer", name])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(mcp.status.code(), Some(2), "basa mcp --writer {name}");
        assert!(
            String::from_utf8_lossy(&mcp.stderr).contains("reserved"),
            "{}",
            String::from_utf8_lossy(&mcp.stderr)
        );
    }
    // control: an agent's own name is fine
    assert_eq!(serve_cmd(&hub, &["token", "add", "agent", "--agent"]).0, 0);
}
