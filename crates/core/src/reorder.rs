//! Manual reorder of a sibling set: the key writes of FORMAT KEY-10.
//! `Vault::reorder` applies the result under one lock.

use crate::model::PageId;
use crate::order_key::{between, spread};
use std::fmt;

/// One page of a sibling set, in the set's current order (the order the sidebar shows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiblingKey {
    pub id: PageId,
    /// The effective `order:` key: the file's, or the index's provisional key when the file has
    /// none; `None` for an unkeyed page.
    pub key: Option<String>,
    /// True when `key` is written in the page's file; false for a provisional (index-only) key.
    pub stored: bool,
    /// False for a page that is never written (UTF-4, `frontmatter_error`, `over_limit`).
    pub writable: bool,
    /// True for a page without a file; writing its key creates `Folder.md` (ID-4).
    pub folder_only: bool,
}

/// One `order:` value to write into a page's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyWrite {
    pub id: PageId,
    pub key: String,
    /// The page has no file yet; the write creates a frontmatter-only `Folder.md`.
    pub create_folder_page: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReorderError {
    /// `moved` is not in the sibling set.
    UnknownPage { id: PageId },
    /// `new_index` is not a position in the set (`0..siblings.len()`).
    IndexOutOfRange { index: usize, len: usize },
    /// The moved page is read-only.
    ReadOnlyMoved { id: PageId },
    /// A keyed sibling is read-only, so the set cannot be renumbered (`read_only_sibling`,
    /// KEY-10 item 4); no file is changed.
    ReadOnlySibling { id: PageId },
    /// An internal error.
    Internal { message: String },
}

impl fmt::Display for ReorderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReorderError::UnknownPage { id } => write!(f, "page {id} is not in the sibling set"),
            ReorderError::IndexOutOfRange { index, len } => {
                write!(f, "index {index} is outside a set of {len} pages")
            }
            ReorderError::ReadOnlyMoved { id } => write!(f, "page {id} is read-only"),
            ReorderError::ReadOnlySibling { id } => {
                write!(
                    f,
                    "sibling {id} is read-only and keyed; the set cannot be renumbered"
                )
            }
            ReorderError::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for ReorderError {}

/// The key writes that put `moved` at `new_index` of `siblings` (the index is a position in the
/// set after the move): first reorder, move in a keyed set, promotion of index-only keys and
/// rebalance, KEY-10 items 1 to 4. Pages whose file stays as it is are not returned.
pub fn plan_reorder(
    siblings: &[SiblingKey],
    moved: &PageId,
    new_index: usize,
) -> Result<Vec<KeyWrite>, ReorderError> {
    let old_index = siblings
        .iter()
        .position(|s| &s.id == moved)
        .ok_or_else(|| ReorderError::UnknownPage { id: moved.clone() })?;
    if new_index >= siblings.len() {
        return Err(ReorderError::IndexOutOfRange {
            index: new_index,
            len: siblings.len(),
        });
    }
    if !siblings[old_index].writable {
        return Err(ReorderError::ReadOnlyMoved { id: moved.clone() });
    }

    let mut ordered: Vec<_> = siblings.iter().collect();
    let page = ordered.remove(old_index);
    ordered.insert(new_index, page);
    let first = siblings.iter().all(|s| s.key.is_none());
    let candidate = if first || (new_index > 0 && ordered[new_index - 1].key.is_none()) {
        None
    } else {
        let left = new_index
            .checked_sub(1)
            .and_then(|i| ordered[i].key.as_deref());
        let right = ordered.get(new_index + 1).and_then(|s| s.key.as_deref());
        between(left, right)
    };
    let write = |s: &SiblingKey, key: String| KeyWrite {
        id: s.id.clone(),
        key,
        create_folder_page: s.folder_only,
    };
    if let Some(key) = candidate {
        return Ok(ordered
            .iter()
            .filter_map(|s| {
                if s.id == *moved {
                    Some(write(s, key.clone()))
                } else if s.writable && !s.stored {
                    s.key.as_ref().map(|key| write(s, key.clone()))
                } else {
                    None
                }
            })
            .collect());
    }

    if !first && let Some(s) = ordered.iter().find(|s| !s.writable && s.key.is_some()) {
        return Err(ReorderError::ReadOnlySibling { id: s.id.clone() });
    }
    Ok(ordered
        .iter()
        .zip(spread(ordered.len()))
        .filter_map(|(s, key)| {
            (s.writable && (first || s.id == *moved || !s.stored || s.key.as_deref() != Some(&key)))
                .then(|| write(s, key))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sibling(id: &str, key: Option<&str>) -> SiblingKey {
        SiblingKey {
            id: id.into(),
            key: key.map(str::to_owned),
            stored: key.is_some(),
            writable: true,
            folder_only: false,
        }
    }
    fn plan(s: &[SiblingKey], id: &str, index: usize) -> Vec<(String, String)> {
        plan_reorder(s, &id.into(), index)
            .unwrap()
            .into_iter()
            .map(|w| (w.id, w.key))
            .collect()
    }
    fn pairs(values: &[(&str, &str)]) -> Vec<(String, String)> {
        values
            .iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect()
    }

    #[test]
    fn key_10_first_reorder_and_read_only() {
        let mut s = vec![sibling("A", None), sibling("B", None), sibling("C", None)];
        assert_eq!(
            plan(&s, "C", 1),
            pairs(&[("A", "9"), ("C", "i"), ("B", "r")])
        );
        s[0].writable = false;
        assert_eq!(plan(&s, "C", 1), pairs(&[("C", "i"), ("B", "r")]));
    }

    #[test]
    fn key_10_keyed_example_and_promotion() {
        let mut s = vec![
            sibling("A", Some("9")),
            sibling("B", Some("i")),
            sibling("C", Some("r")),
            sibling("D", None),
        ];
        assert_eq!(plan(&s, "D", 1), pairs(&[("D", "d")]));
        s[2].stored = false;
        s[2].folder_only = true;
        let writes = plan_reorder(&s, &"D".into(), 1).unwrap();
        assert_eq!(
            writes[1],
            KeyWrite {
                id: "C".into(),
                key: "r".into(),
                create_folder_page: true
            }
        );
        s[2].writable = false;
        assert_eq!(plan(&s, "D", 1), pairs(&[("D", "d")]));
    }

    #[test]
    fn key_10_exhausted_and_equal_rebalance() {
        let x = format!("{}y", "0".repeat(23));
        let y = format!("{}z", "0".repeat(23));
        let s = vec![
            sibling("X", Some(&x)),
            sibling("Y", Some(&y)),
            sibling("P", None),
        ];
        assert_eq!(
            plan(&s, "P", 1),
            pairs(&[("X", "9"), ("P", "i"), ("Y", "r")])
        );
        let s = vec![
            sibling("A", Some("i")),
            sibling("B", Some("i")),
            sibling("P", None),
        ];
        assert_eq!(
            plan(&s, "P", 1),
            pairs(&[("A", "9"), ("P", "i"), ("B", "r")])
        );
    }

    #[test]
    fn key_10_unkeyed_left_rebalances_and_skips_unchanged() {
        let s = vec![
            sibling("A", Some("9")),
            sibling("B", Some("i")),
            sibling("C", None),
            sibling("D", None),
        ];
        let writes = plan(&s, "D", 3);
        let keys = spread(4);
        assert_eq!(
            writes,
            pairs(&[
                ("A", &keys[0]),
                ("B", &keys[1]),
                ("C", &keys[2]),
                ("D", &keys[3])
            ])
        );
        let mut s = vec![
            sibling("A", Some("9")),
            sibling("B", Some("i")),
            sibling("C", Some("r")),
        ];
        s[0].stored = false;
        assert_eq!(plan(&s, "B", 1), pairs(&[("A", "9"), ("B", "i")]));
    }

    #[test]
    fn key_10_read_only_keyed_rebalance_fails_and_input_errors() {
        let mut s = vec![
            sibling("A", Some("i")),
            sibling("B", Some("i")),
            sibling("P", None),
        ];
        s[0].writable = false;
        assert_eq!(
            plan_reorder(&s, &"P".into(), 1),
            Err(ReorderError::ReadOnlySibling { id: "A".into() })
        );
        assert_eq!(
            plan_reorder(&s, &"A".into(), 1),
            Err(ReorderError::ReadOnlyMoved { id: "A".into() })
        );
        assert_eq!(
            plan_reorder(&s, &"missing".into(), 0),
            Err(ReorderError::UnknownPage {
                id: "missing".into()
            })
        );
        assert_eq!(
            plan_reorder(&s, &"P".into(), 3),
            Err(ReorderError::IndexOutOfRange { index: 3, len: 3 })
        );
    }

    #[test]
    fn key_9_creation_example_uses_order_key_primitives() {
        assert_eq!(between(Some("r"), None).as_deref(), Some("s"));
    }
}
