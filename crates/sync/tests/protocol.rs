//! Wire shapes and path keys.

use basa_sync::paths::{dir_key, key_collisions, key_is_under, path_key};
use basa_sync::protocol::{
    DeleteBody, ItemRef, Manifest, ManifestEntry, MoveBody, Op, OpResult, Outcome, PushReply,
    PushRequest, PutBody, manifest_etag,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// The value serializes to `expected`, and `expected` deserializes back to the value.
fn shape<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    value: &T,
    expected: Value,
) {
    assert_eq!(serde_json::to_value(value).unwrap(), expected);
    assert_eq!(
        &serde_json::from_value::<T>(expected.clone()).unwrap(),
        value
    );
    let text = serde_json::to_string(value).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), value);
}

#[test]
fn manifest_shape() {
    let manifest = Manifest {
        epoch: "e1".into(),
        seq: 42,
        entries: vec![
            ManifestEntry {
                path: "a.md".into(),
                rev: "r1".into(),
                size: 12,
                id: Some("A".into()),
            },
            ManifestEntry {
                path: "img.png".into(),
                rev: "r2".into(),
                size: 3,
                id: None,
            },
        ],
        incomplete: vec!["locked".into()],
        by: [("a.md".to_owned(), "agent".to_owned())].into(),
    };
    shape(
        &manifest,
        json!({
            "epoch": "e1",
            "seq": 42,
            "entries": [
                {"path": "a.md", "rev": "r1", "size": 12, "id": "A"},
                {"path": "img.png", "rev": "r2", "size": 3, "id": null},
            ],
            "incomplete": ["locked"],
            "by": {"a.md": "agent"},
        }),
    );
    assert_eq!(manifest_etag("e1", 42), "\"e1:42\"");

    // the manifest of a hub from before `by` names no writer
    let older: Manifest =
        serde_json::from_value(json!({"epoch": "e1", "seq": 1, "entries": [], "incomplete": []}))
            .unwrap();
    assert!(older.by.is_empty());
}

#[test]
fn item_refs_are_id_or_path() {
    shape(&ItemRef::id("A"), json!({"id": "A"}));
    shape(&ItemRef::path("img.png"), json!({"path": "img.png"}));
}

#[test]
fn put_op_shape() {
    let op = Op::Put {
        seq_no: 7,
        put: PutBody {
            item: ItemRef::id("A"),
            path: "a.md".into(),
            base: Some("r1".into()),
            rev: "r2".into(),
        },
    };
    shape(
        &op,
        json!({"op": "put", "seq_no": 7, "item": {"id": "A"}, "path": "a.md", "base": "r1", "rev": "r2"}),
    );
    let op = Op::Put {
        seq_no: 8,
        put: PutBody {
            item: ItemRef::path("new.png"),
            path: "new.png".into(),
            base: None,
            rev: "r3".into(),
        },
    };
    shape(
        &op,
        json!({"op": "put", "seq_no": 8, "item": {"path": "new.png"}, "path": "new.png", "base": null, "rev": "r3"}),
    );
    assert_eq!(op.seq_no(), 8);
}

#[test]
fn moves_op_shape() {
    let op = Op::Moves {
        seq_no: 3,
        moves: vec![
            MoveBody {
                item: ItemRef::id("A"),
                from: "a.md".into(),
                to: "b.md".into(),
                base: "r1".into(),
                rev: "r1".into(),
            },
            MoveBody {
                item: ItemRef::path("x.png"),
                from: "x.png".into(),
                to: "y.png".into(),
                base: "r2".into(),
                rev: "r2".into(),
            },
        ],
    };
    shape(
        &op,
        json!({
            "op": "moves",
            "seq_no": 3,
            "moves": [
                {"item": {"id": "A"}, "from": "a.md", "to": "b.md", "base": "r1", "rev": "r1"},
                {"item": {"path": "x.png"}, "from": "x.png", "to": "y.png", "base": "r2", "rev": "r2"},
            ],
        }),
    );
}

#[test]
fn delete_op_shape() {
    let op = Op::Delete {
        seq_no: 9,
        delete: DeleteBody {
            item: ItemRef::id("A"),
            base: "r1".into(),
        },
    };
    shape(
        &op,
        json!({"op": "delete", "seq_no": 9, "item": {"id": "A"}, "base": "r1"}),
    );
}

#[test]
fn result_shape_and_outcomes() {
    let result = OpResult {
        seq_no: 7,
        outcome: Outcome::Merged,
        path: Some("a.md".into()),
        rev: Some("r9".into()),
        conflict_file: None,
        restored: false,
        code: None,
        message: None,
    };
    shape(
        &result,
        json!({
            "seq_no": 7, "outcome": "merged", "path": "a.md", "rev": "r9",
            "conflict_file": null, "restored": false, "code": null, "message": null,
        }),
    );
    for (outcome, name) in [
        (Outcome::Applied, "applied"),
        (Outcome::Merged, "merged"),
        (Outcome::Conflict, "conflict"),
        (Outcome::Rejected, "rejected"),
        (Outcome::Skipped, "skipped"),
    ] {
        assert_eq!(serde_json::to_value(outcome).unwrap(), json!(name));
    }
    // A hub that leaves out `restored` and the null fields is still understood.
    let lenient: OpResult = serde_json::from_value(
        json!({"seq_no": 1, "outcome": "skipped", "path": null, "rev": null}),
    )
    .unwrap();
    assert_eq!(lenient.outcome, Outcome::Skipped);
    assert!(!lenient.restored && lenient.code.is_none() && lenient.conflict_file.is_none());
}

#[test]
fn push_request_and_reply_shapes() {
    let request = PushRequest {
        acked_through: 6,
        ops: vec![Op::Delete {
            seq_no: 7,
            delete: DeleteBody {
                item: ItemRef::path("old.png"),
                base: "r1".into(),
            },
        }],
    };
    shape(
        &request,
        json!({"acked_through": 6, "ops": [{"op": "delete", "seq_no": 7, "item": {"path": "old.png"}, "base": "r1"}]}),
    );
    let reply = PushReply {
        results: vec![OpResult {
            seq_no: 7,
            outcome: Outcome::Conflict,
            path: Some("a.md".into()),
            rev: Some("r2".into()),
            conflict_file: Some("a (conflict mac 2026-11-14 10-00).md".into()),
            restored: true,
            code: Some("conflict".into()),
            message: Some("edited on the hub".into()),
        }],
    };
    shape(
        &reply,
        json!({"results": [{
            "seq_no": 7, "outcome": "conflict", "path": "a.md", "rev": "r2",
            "conflict_file": "a (conflict mac 2026-11-14 10-00).md", "restored": true,
            "code": "conflict", "message": "edited on the hub",
        }]}),
    );
}

#[test]
fn an_unknown_op_is_refused() {
    let bad = json!({"op": "rename", "seq_no": 1});
    assert!(serde_json::from_value::<Op>(bad).is_err());
}

// ---- path keys --------------------------------------------------------------------------------------------------

#[test]
fn keys_fold_normalization_and_case() {
    assert_eq!(path_key("caf\u{e9}.md"), path_key("cafe\u{301}.md"));
    assert_eq!(path_key("Notes/README.md"), path_key("notes/readme.MD"));
    assert_eq!(path_key("CAF\u{c9}.md"), path_key("cafe\u{301}.md"));
    assert_ne!(path_key("a.md"), path_key("b.md"));
    assert_ne!(path_key("a/b.md"), path_key("ab.md"));
    // The key is NFC.
    assert_eq!(path_key("cafe\u{301}.md"), "caf\u{e9}.md");
    // Keys are stable: a key is its own key.
    for p in [
        "Notes/\u{130}stanbul.md",
        "\u{212b}.md",
        "Stra\u{df}e.md",
        "\u{3a3}.md",
    ] {
        assert_eq!(path_key(&path_key(p)), path_key(p), "{p}");
    }
}

#[test]
fn collisions_name_every_path_with_one_key() {
    let found = key_collisions(["a.md", "B.md", "A.md", "b.MD", "c.md", "b.md"]);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].key, "a.md");
    assert_eq!(found[0].paths, ["A.md", "a.md"]);
    assert_eq!(found[1].key, "b.md");
    assert_eq!(found[1].paths, ["B.md", "b.MD", "b.md"]);
    assert!(key_collisions(["a.md", "b.md"]).is_empty());
}

#[test]
fn directory_keys_cover_their_subtree_only() {
    assert!(key_is_under(&path_key("Notes/x.md"), &dir_key("notes")));
    assert!(key_is_under(
        &path_key("Notes/a/b/x.md"),
        &dir_key("Notes/")
    ));
    assert!(key_is_under(&path_key("Notes"), &dir_key("Notes")));
    assert!(!key_is_under(&path_key("Notes2/x.md"), &dir_key("Notes")));
    assert!(!key_is_under(&path_key("Note/x.md"), &dir_key("Notes")));
    assert!(key_is_under(&path_key("anything.md"), &dir_key("")));
    assert!(key_is_under(&path_key("anything.md"), &dir_key(".")));
    assert_eq!(dir_key("/"), "");
}
