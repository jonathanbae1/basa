//! The hub's vault is a git work tree committed by one worker after a change settles; a file over 15 MB stays out of
//! git and the commit records its path and hash, also when the file grows past 15 MB after it was committed.

mod serve_common;
mod support;

use serde_json::json;
use serve_common::*;
use std::fs;
use support::TestVault;
use support::example::{PLAN_PATH, R1_HASH, plan_vault};

const MIB: usize = 1024 * 1024;

fn big_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn tracked(v: &TestVault) -> Vec<String> {
    git(&v.vault, &["ls-files"])
}

fn head_message(v: &TestVault) -> String {
    git(&v.vault, &["log", "-1", "--format=%B"]).join("\n")
}

/// The number of commits (0 before the first).
fn commits(v: &TestVault) -> usize {
    git(&v.vault, &["rev-list", "--count", "--all"])[0]
        .parse()
        .unwrap()
}

/// Waits for the hub's first commit, which also puts the plan page under git.
#[track_caller]
fn first_commit(v: &TestVault) {
    wait_for("the first commit", 30, || (commits(v) >= 1).then_some(()));
}

#[test]
fn a_file_over_15_mb_reaches_the_manifest_and_not_git_and_the_commit_records_it() {
    let v = plan_vault("serve-git-large");
    let video = big_bytes(16 * MIB, 3);
    v.write("Media/clip [1] #2.mov", &video);
    v.write("Media/small.png", b"png");
    init(&v);
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);

    // the hub commits what it found at start, after the quiet period
    first_commit(&v);
    let files = tracked(&v);
    assert!(files.contains(&"Media/small.png".to_string()), "{files:?}");
    assert!(
        !files.iter().any(|f| f.contains("clip")),
        "the large file is not tracked: {files:?}"
    );
    let message = head_message(&v);
    assert!(
        message.contains(&format!(
            "Large-File: {} Media/clip [1] #2.mov",
            hash(&video)
        )),
        "the commit records the path and the hash: {message}"
    );
    // the exclude file holds the escaped, anchored path
    let exclude = fs::read_to_string(v.path(".git/info/exclude")).unwrap();
    assert!(
        exclude.lines().any(|l| l == "/Media/clip \\[1\\] #2.mov"),
        "{exclude}"
    );
    // the file itself is on disk and in the manifest with its revision
    assert_eq!(fs::read(v.path("Media/clip [1] #2.mov")).unwrap(), video);
    let manifest = server.manifest(&token);
    let listed = entry(&manifest, "Media/clip [1] #2.mov").expect("listed");
    assert_eq!(
        (
            listed["rev"].as_str().unwrap(),
            listed["size"].as_u64().unwrap()
        ),
        (hash(&video).as_str(), video.len() as u64)
    );
    // and it can be fetched
    let got = server.get(&format!("/v1/blobs/{}", hash(&video)), Some(&token));
    assert_eq!((got.status, got.body.len()), (200, video.len()));
}

#[test]
fn a_file_that_grows_past_15_mb_after_it_was_committed_leaves_git() {
    let v = plan_vault("serve-git-grow");
    v.write("data.bin", &big_bytes(1024, 1));
    init(&v);
    let _token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    first_commit(&v);
    assert!(tracked(&v).contains(&"data.bin".to_string()));
    let before = commits(&v);

    let grown = big_bytes(17 * MIB, 9);
    fs::write(v.path("data.bin"), &grown).unwrap();
    // the removal from the index is a commit of its own: wait for the commit, not for the index
    wait_for("the commit that removes the grown file", 30, || {
        (commits(&v) > before).then_some(())
    });
    assert!(
        !tracked(&v).contains(&"data.bin".to_string()),
        "the grown file left the index"
    );
    assert!(v.exists("data.bin"), "the file stays on disk");
    assert_eq!(fs::read(v.path("data.bin")).unwrap(), grown);
    assert!(
        tracked(&v).contains(&PLAN_PATH.to_string()),
        "other files stay tracked"
    );
    let message = head_message(&v);
    assert!(
        message.contains(&format!("Large-File: {} data.bin", hash(&grown))),
        "{message}"
    );
    // the smaller version stays in history
    let older = git(
        &v.vault,
        &[
            "cat-file",
            "-s",
            &format!("HEAD~{}:data.bin", commits(&v) - before),
        ],
    );
    assert_eq!(older, vec!["1024".to_string()]);

    // a later edit of the large file is recorded by a commit of its own
    let changed = big_bytes(17 * MIB, 10);
    fs::write(v.path("data.bin"), &changed).unwrap();
    wait_for("the new hash to be recorded", 30, || {
        head_message(&v).contains(&hash(&changed)).then_some(())
    });
    assert!(!tracked(&v).contains(&"data.bin".to_string()));
    // shrinking it puts it back under git
    fs::write(v.path("data.bin"), b"small again").unwrap();
    wait_for("the shrunk file to be tracked again", 30, || {
        tracked(&v).contains(&"data.bin".to_string()).then_some(())
    });
    drop(server);
}

#[test]
fn a_door_write_is_committed_after_the_quiet_period_by_the_token_s_name() {
    let v = plan_vault("serve-git-door");
    init(&v);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    first_commit(&v);
    let before = commits(&v);
    let reply = server
        .call(&agent, "edit_page", &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": "# Plan\n\nCommitted.\n" }))
        .json();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    wait_for("the door write to be committed", 30, || {
        (commits(&v) > before).then_some(())
    });
    assert_eq!(
        git(&v.vault, &["log", "-1", "--format=%an <%ae>"]),
        vec!["agent <agent@basa>".to_string()]
    );
    assert!(
        git(&v.vault, &["show", &format!("HEAD:{PLAN_PATH}")])
            .join("\n")
            .contains("Committed.")
    );
    assert!(
        git(&v.vault, &["status", "--porcelain"]).is_empty(),
        "nothing is left uncommitted"
    );
}

#[test]
fn stopping_the_hub_commits_what_is_pending() {
    let v = plan_vault("serve-git-stop");
    init(&v);
    let token = add_token(&v, "mac", false);
    // a quiet period of a minute: after the startup commit, only the stop can commit within this test
    let server = Server::start_with_debounce(&v, 60_000);
    first_commit(&v);
    assert_eq!(
        git(&v.vault, &["log", "-1", "--format=%an"]),
        vec!["hub".to_string()],
        "the startup commit is the hub's"
    );
    v.write("Late.md", b"# Late\n");
    wait_for("the hub to see Late.md", 20, || {
        entry(&server.manifest(&token), "Late.md").map(|_| ())
    });
    assert_eq!(commits(&v), 1, "the quiet period has not passed");
    let log = server.stop();
    assert_eq!(commits(&v), 2, "{log}");
    let files = tracked(&v);
    assert!(
        files.contains(&"Late.md".to_string()) && files.contains(&PLAN_PATH.to_string()),
        "{files:?}\n{log}"
    );
}

#[test]
fn the_hub_does_not_commit_its_transient_names() {
    let v = plan_vault("serve-git-transient");
    v.write(".basa-tmp-123", b"half a write");
    v.write("Projects/.basa-sync-abc", b"a move in flight");
    init(&v);
    let _server = Server::start(&v);
    first_commit(&v);
    let files = tracked(&v);
    assert!(!files.iter().any(|f| f.contains(".basa-")), "{files:?}");
}
