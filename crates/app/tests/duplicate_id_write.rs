//! After the copy of a duplicated id is written, its file carries the id the index assigned and the original's file is
//! unchanged (FORMAT "Duplicate ids", steps 3 and 5; spec/AGENT-API.md 3.1, 5.2).

mod support;

use serde_json::{Value, json};
use support::*;

fn expected() -> Value {
    let text =
        std::fs::read_to_string(fixture("vaults/duplicate-id/expected/duplicates.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn expected_hashes() -> Value {
    let text =
        std::fs::read_to_string(fixture("vaults/duplicate-id/expected/hashes.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// ID-1: `^[A-Za-z0-9_-]{1,64}$`.
fn is_valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[test]
fn copy_gets_the_index_id_on_its_next_write_and_the_original_is_untouched() {
    let spec = expected();
    let keeper = spec["keeps_id"].as_str().unwrap().to_string();
    let copy = spec["receives_new_id"].as_str().unwrap().to_string();
    let shared = spec["id"].as_str().unwrap().to_string();
    let v = TestVault::from_dir("dup-id-write", &fixture("vaults/duplicate-id/input"));
    for (name, stamp) in spec["mtimes"].as_object().unwrap() {
        set_mtime(&v.path(name), stamp.as_str().unwrap());
    }
    // The inputs are what the fixture says they are.
    for (name, hash) in expected_hashes().as_object().unwrap() {
        assert_eq!(v.hash(name), hash.as_str().unwrap(), "fixture file {name}");
    }
    let files_before = v.snapshot();
    let cli = v.cli_as("probe");

    // Read half: the scan reports the duplicate and the copy has a new id in the index only.
    let check = cli.run(&["vault", "check"]);
    check.expect_read();
    assert_eq!(
        check.get("/duplicate_ids/0/id").as_str(),
        Some(shared.as_str()),
        "{}",
        check.describe()
    );
    assert_eq!(
        check.get("/duplicate_ids/0/kept").as_str(),
        Some(keeper.as_str())
    );
    assert_eq!(
        check.get("/duplicate_ids/0/reassigned/0").as_str(),
        Some(copy.as_str())
    );

    let original_read = cli.read(&keeper);
    original_read.expect_read();
    assert_eq!(
        original_read.str("id"),
        Some(shared.as_str()),
        "{}",
        original_read.describe()
    );

    let copy_read = cli.read(&copy);
    copy_read.expect_read();
    let new_id = copy_read.str("id").unwrap_or("").to_string();
    assert!(
        is_valid_id(&new_id) && new_id != shared && new_id.len() == 16,
        "the copy needs a fresh 16-character id in the index (ID-2), got {new_id:?}: {}",
        copy_read.describe()
    );
    assert_eq!(
        copy_read.get("/id_persisted").as_bool(),
        Some(false),
        "the new id lives only in the index until the copy is written: {}",
        copy_read.describe()
    );
    assert_eq!(v.snapshot(), files_before, "reading writes nothing");
    let base = copy_read
        .revision()
        .expect("revision of the copy")
        .to_string();
    assert_eq!(base, v.hash(&copy));

    // Write half: the next write of the copy.
    let edit = cli.edit_ops(
        &copy,
        &base,
        &json!([replace_op(target(&[], Some(0)), "Edited copy content.")]),
        &[],
    );
    edit.expect("applied", None);
    assert_eq!(edit.str("id"), Some(new_id.as_str()), "{}", edit.describe());
    assert_eq!(
        edit.get("/id_persisted").as_bool(),
        Some(true),
        "{}",
        edit.describe()
    );

    // The copy's file carries the index-assigned id as a double-quoted scalar, and nothing else
    // of its frontmatter changed (ID-3, ID-4, DUP step 5a).
    let expected_copy = format!("---\nid: \"{new_id}\"\n---\nEdited copy content.\n");
    assert_eq!(v.read_text(&copy), expected_copy);
    assert_eq!(edit.revision(), Some(v.hash(&copy).as_str()));

    // The keeper and the unrelated page are byte-identical, and so are their modification times.
    let hashes = expected_hashes();
    assert_eq!(
        v.hash(&keeper),
        hashes[&keeper].as_str().unwrap(),
        "the original is unchanged"
    );
    assert_eq!(v.hash("Normal.md"), hashes["Normal.md"].as_str().unwrap());
    let mtime = std::fs::metadata(v.path(&keeper))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        mtime,
        parse_utc(spec["mtimes"][&keeper].as_str().unwrap()),
        "the keeper was not rewritten"
    );
    let files_after = v.snapshot();
    assert_eq!(
        files_after.keys().collect::<Vec<_>>(),
        files_before.keys().collect::<Vec<_>>(),
        "the edit adds and removes no file"
    );

    // Reopened from a fresh process: ids agree and the duplicate is gone.
    let reread = cli.read(&copy);
    assert_eq!(
        reread.str("id"),
        Some(new_id.as_str()),
        "{}",
        reread.describe()
    );
    assert_eq!(reread.get("/id_persisted").as_bool(), Some(true));
    assert_eq!(cli.read(&keeper).str("id"), Some(shared.as_str()));
    let recheck = cli.run(&["vault", "check"]);
    recheck.expect_read();
    assert_eq!(
        recheck.get("/duplicate_ids").as_array().map(Vec::len),
        Some(0),
        "no duplicate remains: {}",
        recheck.describe()
    );
}
