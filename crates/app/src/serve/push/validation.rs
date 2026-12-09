use basa_core::vault_paths::{is_hidden_path, is_in_trash, is_page_file};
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

/// A path sync may name on the hub: canonical, not hidden. `.trash/` is allowed only where
/// `trash_ok`.
fn bad_path(path: &str, trash_ok: bool) -> Option<String> {
    if let Err(error) = basa_vault::paths::validate_relative(path) {
        return Some(error.to_string());
    }
    if is_in_trash(path) {
        return (!trash_ok).then(|| format!("{path:?} is in the trash"));
    }
    is_hidden_path(path).then(|| format!("{path:?} is hidden"))
}

/// `trash_ok`: a page put names a trashed page by its path, so a put of a page may as well.
fn check_item(item: &ItemRef, trash_ok: bool) -> Option<String> {
    match item {
        ItemRef::Path { path } => bad_path(path, trash_ok),
        ItemRef::Id { id } => id.is_empty().then(|| "an empty page id".to_owned()),
    }
}

fn check_rev(name: &str, rev: &str) -> Option<String> {
    (!is_revision(rev)).then(|| format!("{name} {rev:?} is not a revision"))
}

/// Why the op is not well formed, if it is not.
pub(super) fn malformed(op: &Op) -> Option<String> {
    match op {
        Op::Put { put, .. } => check_item(&put.item, is_page_file(&put.path))
            .or_else(|| bad_path(&put.path, is_page_file(&put.path)))
            .or_else(|| check_rev("rev", &put.rev))
            .or_else(|| put.base.as_deref().and_then(|b| check_rev("base", b))),
        Op::Delete { delete, .. } => {
            check_item(&delete.item, false).or_else(|| check_rev("base", &delete.base))
        }
        Op::Moves { moves, .. } => {
            if moves.is_empty() {
                return Some("a moves op has no moves".to_owned());
            }
            moves.iter().find_map(|m| {
                check_item(&m.item, false)
                    .or_else(|| bad_path(&m.from, true))
                    .or_else(|| bad_path(&m.to, true))
                    .or_else(|| check_rev("base", &m.base))
                    .or_else(|| check_rev("rev", &m.rev))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_sync::protocol::{MoveBody, PutBody};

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
        assert!(
            malformed(&put(".trash/img.png", None)).is_some(),
            "a file may not"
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
