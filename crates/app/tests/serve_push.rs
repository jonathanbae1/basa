//! `POST /v1/push` against the real `basa serve`. Every row of the op table, moves and renames, replay and digest, `409`,
//! `skipped`, `base_missing`, and the immediate git commit. The crash points are in `serve_push_recovery.rs`.

mod serve_common;
mod serve_push_common;
mod support;

use serde_json::json;
use serve_common::{git, hash, http, wait_for};
use serve_push_common::*;
use std::fs;
use support::example::{
    PLAN_PATH, R1, R1_HASH, R2_HASH, R4_HASH, R5_HASH, plan_vault, r2, r3, r4, r5,
};

const PLAN_ID: &str = "k3f9a2";

fn plan_fx(label: &str) -> Fx {
    Fx::new(label, &[(PLAN_PATH, R1.as_bytes())])
}

fn trash_through_the_door(fx: &Fx, path: &str, base: &str) {
    let response = fx.post(
        "/v1/call/trash_page",
        &fx.agent,
        &json!({ "page": path, "base_revision": base }),
    );
    assert_eq!(response.status, 200, "trash_page: {}", response.text());
    assert_eq!(response.json()["outcome"], "applied", "{}", response.text());
}

#[test]
fn a_put_on_the_base_is_applied_and_the_manifest_and_the_receipt_follow() {
    let fx = plan_fx("push-applied");
    fx.fetch(R1_HASH);
    let before = fx.manifest()["seq"].as_u64().unwrap();
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(
        (result["seq_no"].as_u64(), result["outcome"].as_str()),
        (Some(1), Some("applied")),
        "{result}"
    );
    assert_eq!(result["path"], PLAN_PATH);
    assert_eq!(result["rev"], R2_HASH);
    assert_eq!(result["restored"], false);
    assert_eq!(fx.v.read_text(PLAN_PATH), new);

    let manifest = fx.manifest();
    assert!(
        manifest["seq"].as_u64().unwrap() > before,
        "seq rises with the change"
    );
    let entry = manifest["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == PLAN_PATH)
        .unwrap();
    assert_eq!(
        entry["rev"], R2_HASH,
        "the manifest shows the page after the push"
    );

    let receipt = fx.receipt(1).expect("a receipt");
    assert_eq!(receipt["phase"], "done");
    assert_eq!(receipt["result"][0]["outcome"], "applied");
    assert_eq!(
        receipt["target"]["plan"]["kind"], "page",
        "the intent recorded what the op would do"
    );
}

#[test]
fn a_replay_returns_the_recorded_result_and_a_different_digest_is_rejected() {
    let fx = plan_fx("push-replay");
    fx.fetch(R1_HASH);
    let rev2 = fx.upload(r2().as_bytes());
    let op = put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev2);
    let first = fx.push_ok(0, std::slice::from_ref(&op));
    // the page moves on; a replay must neither apply again nor report the new state
    fx.v.write(PLAN_PATH, r4().as_bytes());
    let again = fx.push_ok(0, &[op]);
    assert_eq!(again, first, "the recorded result, not a second write");
    assert_eq!(fx.v.read_text(PLAN_PATH), r4(), "nothing was applied again");

    let other = fx.upload(r5().as_bytes());
    let changed = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &other)]);
    assert_eq!(changed[0]["outcome"], "rejected");
    assert_eq!(
        changed[0]["code"], "invalid",
        "a seq_no used for another op is a client bug: {}",
        changed[0]
    );
    assert_eq!(fx.v.read_text(PLAN_PATH), r4(), "and nothing was applied");
    assert!(fx.v.conflict_copies("Projects").is_empty());
}

#[test]
fn a_put_against_a_hub_edit_of_another_block_is_merged() {
    let fx = plan_fx("push-merged");
    fx.fetch(R1_HASH);
    fx.v.write(PLAN_PATH, r3().as_bytes());
    let rev = fx.upload(r2().as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results[0]["outcome"], "merged", "{}", results[0]);
    assert_eq!(results[0]["rev"], R4_HASH);
    assert_eq!(fx.v.hash(PLAN_PATH), R4_HASH, "both edits are in the page");
    assert!(fx.v.conflict_copies("Projects").is_empty());
}

#[test]
fn a_put_against_a_hub_edit_of_the_same_block_keeps_one_conflict_copy_named_by_the_token() {
    let fx = plan_fx("push-conflict");
    fx.fetch(R1_HASH);
    fx.v.write(PLAN_PATH, r5().as_bytes());
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    let result = &results[0];
    assert_eq!(result["outcome"], "conflict", "{result}");
    assert_eq!(result["code"], "conflict");
    assert_eq!(result["rev"], R5_HASH, "the hub's version is the page");
    let copies = fx.v.conflict_copies("Projects");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(result["conflict_file"], copies[0].as_str());
    assert!(
        copies[0].starts_with("Plan (conflict mac "),
        "the writer in the name is the token's: {}",
        copies[0]
    );
    assert_eq!(
        fx.v.read_text(&format!("Projects/{}", copies[0])),
        new,
        "the copy holds the device's version"
    );
    assert_eq!(fx.v.read_text(PLAN_PATH), r5());
    // the name was fixed when the op was first received
    let receipt = fx.receipt(1).unwrap();
    assert_eq!(
        receipt["target"]["plan"]["conflict_name"],
        copies[0].as_str()
    );
}

#[test]
fn a_new_page_is_created_and_a_taken_name_gets_the_next_free_one() {
    let fx = Fx::new(
        "push-create",
        &[("Notes.md", page("pga", "# A\n").as_bytes())],
    );
    let new = page("pgnew", "# New\n");
    let rev = fx.upload(new.as_bytes());
    let created = fx.push_ok(0, &[put(1, at("Sub/New.md"), "Sub/New.md", None, &rev)]);
    assert_eq!(
        (created[0]["outcome"].as_str(), created[0]["path"].as_str()),
        (Some("applied"), Some("Sub/New.md")),
        "{}",
        created[0]
    );
    assert_eq!(fx.v.read_text("Sub/New.md"), new);
    assert_eq!(created[0]["rev"], fx.v.hash("Sub/New.md"));

    // another page of the same name: two creations are two items, never one merged page
    let other = page("pgb", "# B\n");
    let other_rev = fx.upload(other.as_bytes());
    let taken = fx.push_ok(0, &[put(2, at("Notes.md"), "Notes.md", None, &other_rev)]);
    assert_eq!(taken[0]["outcome"], "applied", "{}", taken[0]);
    assert_eq!(
        taken[0]["path"], "Notes 2.md",
        "the device moves its file there"
    );
    assert_eq!(fx.v.read_text("Notes 2.md"), other);
    assert_eq!(
        fx.v.read_text("Notes.md"),
        page("pga", "# A\n"),
        "the hub's page is untouched"
    );

    // another spelling of the same key is the same name
    let third = page("pgc", "# C\n");
    let third_rev = fx.upload(third.as_bytes());
    let cased = fx.push_ok(0, &[put(3, at("NOTES.md"), "NOTES.md", None, &third_rev)]);
    assert_eq!(cased[0]["path"], "NOTES 3.md", "{}", cased[0]);
    assert_eq!(fx.v.read_text("NOTES 3.md"), third);

    // the same bytes already there: nothing to write
    let same = fx.upload(other.as_bytes());
    let noop = fx.push_ok(0, &[put(4, at("Notes 2.md"), "Notes 2.md", None, &same)]);
    assert_eq!(
        (noop[0]["outcome"].as_str(), noop[0]["path"].as_str()),
        (Some("applied"), Some("Notes 2.md"))
    );
    assert!(!fx.v.exists("Notes 2 2.md"));
}

#[test]
fn a_file_is_replaced_kept_beside_the_hubs_version_or_recreated() {
    let fx = Fx::new("push-file", &[]);
    let v1 = fx.upload(b"png-v1");
    let created = fx.push_ok(0, &[put(1, at("img/cat.png"), "img/cat.png", None, &v1)]);
    assert_eq!(created[0]["outcome"], "applied", "{}", created[0]);
    assert_eq!(fx.v.read_bytes("img/cat.png"), b"png-v1");

    let v2 = fx.upload(b"png-v2");
    let replaced = fx.push_ok(
        0,
        &[put(2, at("img/cat.png"), "img/cat.png", Some(&v1), &v2)],
    );
    assert_eq!(replaced[0]["outcome"], "applied");
    assert_eq!(fx.v.read_bytes("img/cat.png"), b"png-v2");

    // changed on the hub too: a file is never merged, both are kept
    fx.v.write("img/cat.png", b"hub-edit");
    let v3 = fx.upload(b"png-v3");
    let both = fx.push_ok(
        0,
        &[put(3, at("img/cat.png"), "img/cat.png", Some(&v2), &v3)],
    );
    assert_eq!(both[0]["outcome"], "conflict", "{}", both[0]);
    let copy = both[0]["conflict_file"].as_str().unwrap();
    assert!(
        copy.starts_with("cat (conflict mac ") && copy.ends_with(").png"),
        "{copy}"
    );
    assert_eq!(fx.v.read_bytes(&format!("img/{copy}")), b"png-v3");
    assert_eq!(fx.v.read_bytes("img/cat.png"), b"hub-edit");

    // deleted on the hub, edited on the device: the edit wins
    fs::remove_file(fx.v.path("img/cat.png")).unwrap();
    let v4 = fx.upload(b"png-v4");
    let restored = fx.push_ok(
        0,
        &[put(4, at("img/cat.png"), "img/cat.png", Some(&v2), &v4)],
    );
    assert_eq!(
        (
            restored[0]["outcome"].as_str(),
            restored[0]["restored"].as_bool()
        ),
        (Some("applied"), Some(true)),
        "{}",
        restored[0]
    );
    assert_eq!(fx.v.read_bytes("img/cat.png"), b"png-v4");
}

#[test]
fn an_edit_beats_a_delete_on_the_hub_and_the_page_comes_back() {
    let fx = plan_fx("push-edit-wins-delete");
    fx.fetch(R1_HASH);
    fs::remove_file(fx.v.path(PLAN_PATH)).unwrap();
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["restored"], true);
    assert_eq!(results[0]["path"], PLAN_PATH);
    assert_eq!(
        fx.v.read_text(PLAN_PATH),
        new,
        "recreated from the device's revision"
    );
    assert!(
        fx.v.conflict_copies("Projects").is_empty(),
        "no copy: the page is simply back"
    );
}

#[test]
fn an_edit_beats_the_trash_and_the_page_is_moved_back_before_it_is_merged() {
    let fx = plan_fx("push-edit-wins-trash");
    fx.fetch(R1_HASH);
    trash_through_the_door(&fx, PLAN_PATH, R1_HASH);
    assert!(!fx.v.exists(PLAN_PATH) && fx.v.exists(".trash/Plan.md"));
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["restored"], true);
    assert_eq!(fx.v.read_text(PLAN_PATH), new);
    assert!(!fx.v.exists(".trash/Plan.md"), "it is out of the trash");
}

#[test]
fn an_edit_in_the_trash_is_merged_into_the_restored_page() {
    let fx = plan_fx("push-trash-merge");
    fx.fetch(R1_HASH);
    // the hub edited the page, then trashed it
    fx.v.write(PLAN_PATH, r3().as_bytes());
    let r3_hash = hash(r3().as_bytes());
    trash_through_the_door(&fx, PLAN_PATH, &r3_hash);
    let rev = fx.upload(r2().as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results[0]["outcome"], "merged", "{}", results[0]);
    assert_eq!(results[0]["restored"], true);
    assert_eq!(fx.v.hash(PLAN_PATH), R4_HASH);
}

#[test]
fn a_put_at_a_trash_path_replaces_the_trashed_page_where_it_is_and_restores_nothing() {
    let fx = plan_fx("push-trash-put");
    fx.fetch(R1_HASH);
    trash_through_the_door(&fx, PLAN_PATH, R1_HASH);
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    // the device has the page in the trash too, and edited it there
    let results = fx.push_ok(
        0,
        &[put(1, id(PLAN_ID), ".trash/Plan.md", Some(R1_HASH), &rev)],
    );
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["path"], ".trash/Plan.md");
    assert_eq!(results[0]["restored"], false);
    assert_eq!(fx.v.read_text(".trash/Plan.md"), new);
    assert!(!fx.v.exists(PLAN_PATH), "the page stays in the trash");

    // a page made in the trash on the device is created there, at the next free name when taken
    let made = page("tr1", "made in the trash\n");
    let made_rev = fx.upload(made.as_bytes());
    let results = fx.push_ok(
        1,
        &[put(
            2,
            at(".trash/Made.md"),
            ".trash/Made.md",
            None,
            &made_rev,
        )],
    );
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["path"], ".trash/Made.md");
    assert_eq!(fx.v.read_text(".trash/Made.md"), made);
    let other = page("tr2", "another page of that name\n");
    let other_rev = fx.upload(other.as_bytes());
    let results = fx.push_ok(
        2,
        &[put(
            3,
            at(".trash/Made.md"),
            ".trash/Made.md",
            None,
            &other_rev,
        )],
    );
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["path"], ".trash/Made 2.md");
    assert_eq!(fx.v.read_text(".trash/Made 2.md"), other);
    assert_eq!(fx.v.read_text(".trash/Made.md"), made);

    // a file that is not a page lands in the trash too: removing a task moves its file there
    let task = br#"{"id":"t1"}"#;
    let task_rev = fx.upload(task);
    let results = fx.push_ok(
        3,
        &[put(
            4,
            at(".trash/task-t1.json"),
            ".trash/task-t1.json",
            None,
            &task_rev,
        )],
    );
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(fx.v.read_text(".trash/task-t1.json"), r#"{"id":"t1"}"#);
}

#[test]
fn a_delete_removes_the_item_at_its_current_path_and_a_stale_one_keeps_the_edit_without_a_copy() {
    let fx = plan_fx("push-delete");
    // a stale base: the hub's page was edited
    fx.v.write(PLAN_PATH, r2().as_bytes());
    let stale = fx.push_ok(0, &[delete(1, id(PLAN_ID), R1_HASH)]);
    assert_eq!(stale[0]["outcome"], "conflict", "{}", stale[0]);
    assert_eq!(stale[0]["rev"], R2_HASH, "the device adopts the hub's page");
    assert!(stale[0]["conflict_file"].is_null());
    assert_eq!(fx.v.read_text(PLAN_PATH), r2(), "the edit wins");
    assert!(
        fx.v.conflict_copies("Projects").is_empty(),
        "a delete keeps no copy"
    );

    // the page moved on the hub meanwhile: the id finds it
    fs::create_dir_all(fx.v.path("Archive")).unwrap();
    fs::rename(fx.v.path(PLAN_PATH), fx.v.path("Archive/Plan.md")).unwrap();
    fx.wait_listed("Archive/Plan.md", true);
    let moved = fx.push_ok(0, &[delete(2, id(PLAN_ID), R2_HASH)]);
    assert_eq!(
        (moved[0]["outcome"].as_str(), moved[0]["path"].as_str()),
        (Some("applied"), Some("Archive/Plan.md")),
        "{}",
        moved[0]
    );
    assert!(!fx.v.exists("Archive/Plan.md"));
    assert!(!fx.v.exists("Archive"), "an empty folder is removed");

    // already gone: the state the device wants
    let gone = fx.push_ok(0, &[delete(3, id(PLAN_ID), R2_HASH)]);
    assert_eq!(gone[0]["outcome"], "applied");
    assert!(gone[0]["path"].is_null());
}

#[test]
fn a_file_delete_is_by_path_key_and_keeps_an_edited_file() {
    let fx = Fx::new(
        "push-delete-file",
        &[("img/a.png", b"one"), ("img/b.png", b"two")],
    );
    let applied = fx.push_ok(0, &[delete(1, at("IMG/A.png"), &hash(b"one"))]);
    assert_eq!(
        (applied[0]["outcome"].as_str(), applied[0]["path"].as_str()),
        (Some("applied"), Some("img/a.png")),
        "{}",
        applied[0]
    );
    assert!(!fx.v.exists("img/a.png"));
    let stale = fx.push_ok(0, &[delete(2, at("img/b.png"), &hash(b"zero"))]);
    assert_eq!(stale[0]["outcome"], "conflict");
    assert!(fx.v.exists("img/b.png"));
}

#[test]
fn a_page_move_goes_by_id_and_a_move_made_elsewhere_keeps_the_hubs_path() {
    let fx = plan_fx("push-moves");
    let results = fx.push_ok(
        0,
        &[moves(
            1,
            &[(id(PLAN_ID), PLAN_PATH, "Archive/Plan.md", R1_HASH, R1_HASH)],
        )],
    );
    assert_eq!(
        (results[0]["outcome"].as_str(), results[0]["path"].as_str()),
        (Some("applied"), Some("Archive/Plan.md")),
        "{}",
        results[0]
    );
    assert_eq!(
        fx.v.read_text("Archive/Plan.md"),
        R1,
        "a move changes no content"
    );
    assert!(!fx.v.exists(PLAN_PATH));

    // the hub moved it to X/ meanwhile; the device moves it from where it last saw it to Y/
    fs::create_dir_all(fx.v.path("X")).unwrap();
    fs::rename(fx.v.path("Archive/Plan.md"), fx.v.path("X/Plan.md")).unwrap();
    fx.wait_listed("X/Plan.md", true);
    let elsewhere = fx.push_ok(
        0,
        &[moves(
            2,
            &[(
                id(PLAN_ID),
                "Archive/Plan.md",
                "Y/Plan.md",
                R1_HASH,
                R1_HASH,
            )],
        )],
    );
    assert_eq!(elsewhere[0]["outcome"], "conflict", "{}", elsewhere[0]);
    assert_eq!(
        elsewhere[0]["path"], "X/Plan.md",
        "the hub's path stays and the device follows it"
    );
    assert!(fx.v.exists("X/Plan.md") && !fx.v.exists("Y/Plan.md"));

    // the same rename on both sides: nothing to do
    let same = fx.push_ok(
        0,
        &[moves(
            3,
            &[(
                id(PLAN_ID),
                "Archive/Plan.md",
                "X/Plan.md",
                R1_HASH,
                R1_HASH,
            )],
        )],
    );
    assert_eq!(
        (same[0]["outcome"].as_str(), same[0]["path"].as_str()),
        (Some("applied"), Some("X/Plan.md")),
        "{}",
        same[0]
    );
}

#[test]
fn a_move_of_a_page_the_hub_deleted_recreates_it_from_the_revision() {
    let fx = plan_fx("push-move-recreate");
    fs::remove_file(fx.v.path(PLAN_PATH)).unwrap();
    let rev = fx.upload(r2().as_bytes());
    let results = fx.push_ok(
        0,
        &[moves(
            1,
            &[(id(PLAN_ID), PLAN_PATH, "Archive/Plan.md", R1_HASH, &rev)],
        )],
    );
    assert_eq!(results[0]["outcome"], "applied", "{}", results[0]);
    assert_eq!(results[0]["restored"], true);
    assert_eq!(results[0]["path"], "Archive/Plan.md");
    assert_eq!(fx.v.read_text("Archive/Plan.md"), r2());
}

#[test]
fn a_move_of_a_trashed_page_out_of_the_trash_restores_it_without_a_second_copy() {
    let a = page("pga", "# A\n");
    let fx = Fx::new("push-move-from-trash", &[("A.md", a.as_bytes())]);
    let rev = hash(a.as_bytes());
    // the hub trashed the page; the device still has it beside its new name
    fs::create_dir_all(fx.v.path(".trash")).unwrap();
    fs::rename(fx.v.path("A.md"), fx.v.path(".trash/A.md")).unwrap();
    fx.wait_listed(".trash/A.md", true);
    let results = fx.push_ok(0, &[moves(1, &[(id("pga"), "A.md", "B.md", &rev, &rev)])]);
    assert_eq!(
        (results[0]["outcome"].as_str(), results[0]["path"].as_str()),
        (Some("applied"), Some("B.md")),
        "{}",
        results[0]
    );
    assert_eq!(fx.v.read_text("B.md"), a);
    assert!(
        !fx.v.exists(".trash/A.md"),
        "the page moved out of the trash and has no copy left in it"
    );
    assert!(!fx.v.exists("A.md"));
}

#[test]
fn a_swap_of_two_pages_is_one_group_and_leaves_no_temporary_name() {
    let a = page("pga", "# A\n");
    let b = page("pgb", "# B\n");
    let fx = Fx::new(
        "push-swap",
        &[("A.md", a.as_bytes()), ("B.md", b.as_bytes())],
    );
    let (ra, rb) = (hash(a.as_bytes()), hash(b.as_bytes()));
    let results = fx.push_ok(
        0,
        &[moves(
            1,
            &[
                (id("pga"), "A.md", "B.md", &ra, &ra),
                (id("pgb"), "B.md", "A.md", &rb, &rb),
            ],
        )],
    );
    assert_eq!(results.len(), 2, "one result per move");
    assert!(
        results.iter().all(|r| r["outcome"] == "applied"),
        "{results:?}"
    );
    assert_eq!(fx.v.read_text("B.md"), a);
    assert_eq!(fx.v.read_text("A.md"), b);
    let names: Vec<String> = fs::read_dir(&fx.v.vault)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|n| !n.starts_with(".basa-sync-")),
        "{names:?}"
    );
}

#[test]
fn a_move_group_is_all_or_nothing_and_a_stale_trash_is_refused() {
    let p = page("pgp", "# P\n");
    let q = page("pgq", "# Q\n");
    let fx = Fx::new(
        "push-group",
        &[("P.md", p.as_bytes()), ("Q.md", q.as_bytes())],
    );
    let (rp, rq) = (hash(p.as_bytes()), hash(q.as_bytes()));
    // the hub edited P: trashing it from the device's old base is refused, like a delete
    fx.v.write("P.md", page("pgp", "# P, edited\n").as_bytes());
    let results = fx.push_ok(
        0,
        &[moves(
            1,
            &[
                (id("pgp"), "P.md", ".trash/P.md", &rp, &rp),
                (id("pgq"), "Q.md", "Z/Q.md", &rq, &rq),
            ],
        )],
    );
    assert_eq!(results[0]["outcome"], "conflict", "{}", results[0]);
    assert_eq!(results[0]["path"], "P.md");
    assert_eq!(
        results[1]["outcome"], "rejected",
        "the other move is not made either: {}",
        results[1]
    );
    assert!(
        fx.v.exists("P.md")
            && fx.v.exists("Q.md")
            && !fx.v.exists("Z/Q.md")
            && !fx.v.exists(".trash/P.md")
    );
}

#[test]
fn a_move_onto_a_path_another_page_has_gets_the_next_free_name() {
    let p = page("pgp", "# P\n");
    let q = page("pgq", "# Q\n");
    let fx = Fx::new(
        "push-move-taken",
        &[("P.md", p.as_bytes()), ("Q.md", q.as_bytes())],
    );
    let rp = hash(p.as_bytes());
    let results = fx.push_ok(0, &[moves(1, &[(id("pgp"), "P.md", "Q.md", &rp, &rp)])]);
    assert_eq!(
        (results[0]["outcome"].as_str(), results[0]["path"].as_str()),
        (Some("applied"), Some("Q 2.md")),
        "{}",
        results[0]
    );
    assert_eq!(fx.v.read_text("Q.md"), q, "the other page stays");
    assert_eq!(fx.v.read_text("Q 2.md"), p);
}

#[test]
fn ops_after_a_failed_op_on_the_same_item_are_skipped_and_other_items_continue() {
    let p = page("pgp", "# P\n");
    let q = page("pgq", "# Q\n");
    let fx = Fx::new(
        "push-skipped",
        &[("P.md", p.as_bytes()), ("Q.md", q.as_bytes())],
    );
    let (rp, rq) = (hash(p.as_bytes()), hash(q.as_bytes()));
    fx.v.write("P.md", page("pgp", "# P, edited\n").as_bytes());
    let q2 = page("pgq", "# Q, edited\n");
    let (p2, q2_rev) = (
        fx.upload(page("pgp", "# P, device\n").as_bytes()),
        fx.upload(q2.as_bytes()),
    );
    let ops = [
        delete(1, id("pgp"), &rp),                 // the hub's edit wins: conflict
        put(2, id("pgp"), "P.md", Some(&rp), &p2), // same item: skipped
        put(3, id("pgq"), "Q.md", Some(&rq), &q2_rev), // another item: applied
    ];
    let results = fx.push_ok(0, &ops);
    assert_eq!(
        results
            .iter()
            .map(|r| r["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["conflict", "skipped", "applied"],
        "{results:?}"
    );
    assert_eq!(results[1]["seq_no"], 2);
    assert_eq!(
        fx.v.read_text("P.md"),
        page("pgp", "# P, edited\n"),
        "the skipped put did nothing"
    );
    assert_eq!(fx.v.read_text("Q.md"), q2);
    // the skipped answer is recorded: a replay gives it again and still applies nothing
    assert_eq!(fx.push_ok(0, &ops), results);
    assert!(fx.v.conflict_copies("").is_empty());
}

#[test]
fn an_op_whose_predecessor_the_hub_never_saw_is_refused_with_409_and_nothing_is_applied() {
    let fx = plan_fx("push-409");
    fx.fetch(R1_HASH);
    let rev = fx.upload(r2().as_bytes());
    let response = fx.push(0, &[put(2, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(response.status, 409, "{}", response.text());
    assert_eq!(response.json()["code"], "predecessor_missing");
    assert_eq!(response.json()["missing"], 1);
    assert_eq!(fx.v.read_text(PLAN_PATH), R1, "nothing was applied");
    assert!(fx.receipt_files().is_empty(), "and nothing was recorded");

    // the first op is fine, then a gap again; ops that follow each other need no help
    let first = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(first[0]["outcome"], "applied");
    let rev3 = fx.upload(r4().as_bytes());
    let gap = fx.push(0, &[put(3, id(PLAN_ID), PLAN_PATH, Some(R2_HASH), &rev3)]);
    assert_eq!(gap.status, 409);
    let chain = fx.push_ok(
        0,
        &[
            put(2, id(PLAN_ID), PLAN_PATH, Some(R2_HASH), &rev3),
            delete(3, at("nothing.bin"), &hash(b"x")),
        ],
    );
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0]["seq_no"], 2);
}

#[test]
fn a_request_that_is_not_ascending_or_not_a_push_is_refused() {
    let fx = plan_fx("push-400");
    let rev = fx.upload(r2().as_bytes());
    let op = |n| put(n, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev);
    for ops in [vec![op(2), op(1)], vec![op(1), op(1)], vec![op(0)]] {
        let response = fx.push(0, &ops);
        assert_eq!(response.status, 400, "{}", response.text());
    }
    let response = http(
        &fx.hub.addr,
        "POST",
        "/v1/push",
        Some(&fx.token),
        &[],
        b"{\"ops\": 3}",
        None,
    );
    assert_eq!(response.status, 400);
    assert_eq!(fx.v.read_text(PLAN_PATH), R1);
    // an agent token belongs to the door, not to sync
    let agent = http(
        &fx.hub.addr,
        "POST",
        "/v1/push",
        Some(&fx.agent),
        &[],
        b"{\"acked_through\":0,\"ops\":[]}",
        None,
    );
    assert_eq!(agent.status, 403);
}

#[test]
fn acked_through_deletes_receipts_and_an_acknowledged_op_is_never_applied_late() {
    let fx = plan_fx("push-ack");
    fx.fetch(R1_HASH);
    let rev = fx.upload(r2().as_bytes());
    let ops = [
        put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev),
        delete(2, at("a.bin"), &hash(b"a")),
        delete(3, at("b.bin"), &hash(b"b")),
    ];
    fx.push_ok(0, &ops);
    assert_eq!(fx.receipt_files().len(), 3);
    // the device has the results through 2: those receipts go, and 3 stays
    let results = fx.push_ok(2, &[delete(4, at("c.bin"), &hash(b"c"))]);
    assert_eq!(results.len(), 1);
    let left = fx.receipt_files();
    assert!(!left.iter().any(|n| n.starts_with("00000000000000000001") || n.starts_with("00000000000000000002")), "{left:?}");
    assert!(
        left.iter().any(|n| n.starts_with("00000000000000000003"))
            && left.iter().any(|n| n.starts_with("00000000000000000004")),
        "{left:?}"
    );
    // a late replay of an acknowledged op is refused: it would be applied a second time
    fx.v.write(PLAN_PATH, R1.as_bytes());
    let late = fx.push_ok(2, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(late[0]["outcome"], "rejected");
    assert_eq!(late[0]["code"], "invalid");
    assert_eq!(fx.v.read_text(PLAN_PATH), R1, "and not applied");
}

#[test]
fn a_base_the_hub_does_not_hold_is_base_missing_with_no_copy_until_the_device_uploads_it() {
    let fx = plan_fx("push-base-missing");
    fx.fetch(R1_HASH);
    // the hub's page moved on to R5; the device edited R2, which the hub never held
    fx.v.write(PLAN_PATH, r5().as_bytes());
    let edit = fx.upload(r4().as_bytes());
    let first = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R2_HASH), &edit)]);
    assert_eq!(first[0]["outcome"], "rejected", "{}", first[0]);
    assert_eq!(first[0]["code"], "base_missing");
    assert!(
        fx.v.conflict_copies("Projects").is_empty(),
        "base_missing writes no copy"
    );
    assert_eq!(fx.v.read_text(PLAN_PATH), r5(), "and changes nothing");

    // the device uploads the base and sends the op again under a new seq_no
    fx.upload(r2().as_bytes());
    let second = fx.push_ok(0, &[put(2, id(PLAN_ID), PLAN_PATH, Some(R2_HASH), &edit)]);
    assert_eq!(second[0]["outcome"], "merged", "{}", second[0]);
    assert!(fx.v.conflict_copies("Projects").is_empty());
    assert!(
        fx.v.read_text(PLAN_PATH).contains("Budget is approved.")
            && fx.v.read_text(PLAN_PATH).contains("Ship the CLI first.")
    );
}

#[test]
fn an_op_with_a_blob_the_hub_does_not_have_or_a_malformed_path_is_rejected_whole() {
    let fx = plan_fx("push-rejected");
    fx.fetch(R1_HASH);
    let missing = "b".repeat(64);
    let results = fx.push_ok(
        0,
        &[
            put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &missing),
            put(2, at("../escape.md"), "../escape.md", None, &missing),
            put(3, at("img/x.png"), "img/x.png", None, &missing),
        ],
    );
    assert_eq!(
        (results[0]["outcome"].as_str(), results[0]["code"].as_str()),
        (Some("rejected"), Some("blob_missing")),
        "{}",
        results[0]
    );
    assert_eq!(
        (results[1]["outcome"].as_str(), results[1]["code"].as_str()),
        (Some("rejected"), Some("invalid")),
        "{}",
        results[1]
    );
    assert_eq!(results[2]["code"], "blob_missing");
    assert_eq!(fx.v.read_text(PLAN_PATH), R1);
}

#[test]
fn a_push_that_changed_files_is_committed_to_git_at_once_under_the_token_name() {
    let v = plan_vault("push-git");
    let fx = Fx::with(v, 60_000, &[]); // the quiet period is a minute: after the startup commit, only the push can commit
    fx.fetch(R1_HASH);
    let rev = fx.upload(r2().as_bytes());
    let results = fx.push_ok(0, &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev)]);
    assert_eq!(results[0]["outcome"], "applied");
    let authors: Vec<String> = wait_for("the push's git commit", 20, || {
        let log = std::process::Command::new("git")
            .arg("-C")
            .arg(&fx.v.vault)
            .args(["log", "--format=%an"])
            .output()
            .ok()?;
        let lines: Vec<String> = String::from_utf8_lossy(&log.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        (lines.len() == 2).then_some(lines)
    });
    assert_eq!(
        authors,
        ["mac", "hub"],
        "the push's commit, after the hub's startup commit"
    );
    let tracked = git(&fx.v.vault, &["show", "HEAD:Projects/Plan.md"]).join("\n");
    assert!(
        tracked.contains("Ship the CLI and the MCP server."),
        "the commit holds the pushed page"
    );
}

#[test]
fn a_page_is_found_by_id_where_it_is_now_even_before_the_watcher_has_seen_the_move() {
    let fx = plan_fx("push-stale-index");
    fs::create_dir_all(fx.v.path("Archive")).unwrap();
    fs::rename(fx.v.path(PLAN_PATH), fx.v.path("Archive/Plan.md")).unwrap();
    // no wait: the hub's index may still hold the old path, and the op must not read that as a deletion
    let results = fx.push_ok(0, &[delete(1, id(PLAN_ID), R1_HASH)]);
    assert_eq!(
        (results[0]["outcome"].as_str(), results[0]["path"].as_str()),
        (Some("applied"), Some("Archive/Plan.md")),
        "{}",
        results[0]
    );
    assert!(!fx.v.exists("Archive/Plan.md"));
}
