use basa_core::vault_paths::is_hidden_path;
use basa_sync::paths::path_key;
use basa_sync::protocol::{ItemRef, Op};

use crate::door::args::is_revision;

fn item_key(item: &ItemRef) -> String {
    match item {
        ItemRef::Id { id } => format!("id:{id}"),
        ItemRef::Path { path } => format!("path:{}", path_key(path)),
    }
}

pub(super) fn item_keys(op: &Op) -> Vec<String> {
    match op {
        Op::Put { put, .. } => vec![item_key(&put.item)],
        Op::Delete { delete, .. } => vec![item_key(&delete.item)],
        Op::Moves { moves, .. } => moves.iter().map(|m| item_key(&m.item)).collect(),
    }
}

/// A path sync may name on the hub: canonical, not hidden. `.trash/` is a folder the sync walk
/// lists like any other, so any file in it may be put, moved or deleted: a device's vault moves
/// removed files there (a deleted task, for one) and its Empty Trash deletes them for good.
fn bad_path(path: &str) -> Option<String> {
    if let Err(error) = basa_vault::paths::validate_relative(path) {
        return Some(error.to_string());
    }
    is_hidden_path(path).then(|| format!("{path:?} is hidden"))
}

fn check_item(item: &ItemRef) -> Option<String> {
    match item {
        ItemRef::Path { path } => bad_path(path),
        ItemRef::Id { id } => id.is_empty().then(|| "an empty page id".to_owned()),
    }
}

fn check_rev(name: &str, rev: &str) -> Option<String> {
    (!is_revision(rev)).then(|| format!("{name} {rev:?} is not a revision"))
}

/// Why the op is not well formed, if it is not.
pub(super) fn malformed(op: &Op) -> Option<String> {
    match op {
        Op::Put { put, .. } => check_item(&put.item)
            .or_else(|| bad_path(&put.path))
            .or_else(|| check_rev("rev", &put.rev))
            .or_else(|| put.base.as_deref().and_then(|b| check_rev("base", b))),
        Op::Delete { delete, .. } => {
            check_item(&delete.item).or_else(|| check_rev("base", &delete.base))
        }
        Op::Moves { moves, .. } => {
            if moves.is_empty() {
                return Some("a moves op has no moves".to_owned());
            }
            moves.iter().find_map(|m| {
                check_item(&m.item)
                    .or_else(|| bad_path(&m.from))
                    .or_else(|| bad_path(&m.to))
                    .or_else(|| check_rev("base", &m.base))
                    .or_else(|| check_rev("rev", &m.rev))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_sync::protocol::{DeleteBody, MoveBody, PutBody};

    #[test]
    fn an_op_that_is_not_well_formed_is_named_before_anything_is_planned() {
        let rev = "a".repeat(64);
        let put = |path: &str, base: Option<String>| Op::Put {
            seq_no: 1,
            put: PutBody {
                item: ItemRef::path(path),
                path: path.to_owned(),
                base,
                rev: rev.clone(),
            },
        };
        assert_eq!(malformed(&put("A.md", None)), None);
        assert!(malformed(&put("../A.md", None)).is_some());
        assert!(malformed(&put(".git/config", None)).is_some());
        assert_eq!(
            malformed(&put(".trash/A.md", None)),
            None,
            "a page may be put in the trash"
        );
        assert_eq!(
            malformed(&put(".trash/task-1.json", None)),
            None,
            "so may a file: removing a task moves its file there"
        );
        assert!(
            malformed(&put(".trash/.hidden/x", None)).is_some(),
            "a hidden path stays hidden inside the trash"
        );
        assert_eq!(
            malformed(&Op::Delete {
                seq_no: 4,
                delete: DeleteBody {
                    item: ItemRef::path(".trash/task-1.json"),
                    base: rev.clone(),
                },
            }),
            None,
            "Empty Trash deletes a file in the trash for good"
        );
        assert!(malformed(&put("A.md", Some("zz".into()))).is_some());
        let moves = |to: &str| Op::Moves {
            seq_no: 2,
            moves: vec![MoveBody {
                item: ItemRef::id("p1"),
                from: "A.md".into(),
                to: to.into(),
                base: rev.clone(),
                rev: rev.clone(),
            }],
        };
        assert_eq!(
            malformed(&moves(".trash/A.md")),
            None,
            "a move into the trash is a move"
        );
        assert!(malformed(&moves(".hidden/A.md")).is_some());
        assert!(
            malformed(&Op::Moves {
                seq_no: 3,
                moves: vec![]
            })
            .is_some()
        );
    }

    #[test]
    fn a_failed_item_key_is_the_id_or_the_path_key() {
        assert_eq!(item_key(&ItemRef::id("p1")), "id:p1");
        // NFC and NFD spellings, and upper and lower case, are one path key
        assert_eq!(
            item_key(&ItemRef::path("Caf\u{e9}.md")),
            item_key(&ItemRef::path("cafe\u{301}.MD"))
        );
        assert_ne!(item_key(&ItemRef::id("p1")), item_key(&ItemRef::path("p1")));
    }
}
