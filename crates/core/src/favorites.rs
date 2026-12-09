//! Favorites use a page’s `favorite:` sort key; an older vault's registry is read only for import.
//! Favorites sync with the page and merge key by key. The planner in `field_commands`
//! turns a [`Placement`] into writes, the vault runs them.

use crate::model::{PageId, PageMeta};
use crate::order_key::{between, compare as compare_keys, spread};
use crate::tree::{Pages, live_pages};
use std::cmp::Ordering;
use std::fmt;

/// FAV-2: favorites sort by key (byte order, KEY-3), equal keys by `id`; a favorite with no key
/// (a mirror entry, which carries only the flag) sorts after the keyed ones.
pub fn compare(a: &PageMeta, b: &PageMeta) -> Ordering {
    match (&a.favorite_key, &b.favorite_key) {
        (Some(x), Some(y)) => compare_keys(x, y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.id.cmp(&b.id))
}

/// The favorites a reader shows: starred pages that are not in the trash nor inside a trashed
/// page, in favorite order (FAV-2). A starred page that is archived stays in the list.
pub fn favorites(pages: &Pages) -> Vec<&PageMeta> {
    let mut list: Vec<&PageMeta> = live_pages(pages)
        .into_iter()
        .filter(|p| p.favorite)
        .collect();
    list.sort_by(|a, b| compare(a, b));
    list
}

/// Where a favorite goes: its own key and the keys of other favorites that change with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub key: String,
    pub rewrites: Vec<(PageId, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceError {
    /// `index` is not a position among the other favorites (`0..=len`).
    IndexOutOfRange { index: usize, len: usize },
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlaceError::IndexOutOfRange { index, len } => {
                write!(f, "index {index} is outside the {len} other favorites")
            }
        }
    }
}

/// FAV-3: the key page `id` gets when it is placed at `index` among the other favorites
/// (absent: last). The neighbours `l` and `r` of the position decide: `between(l, r)`, with an
/// open end at either side of the list. A rebalance (`spread` over the whole order after the
/// move, rewriting each other favorite whose key changes) happens when `between` has no room or
/// the neighbours' keys are equal or out of order, which two devices that starred different
/// pages at once produce, or when a favorite has no key to compare.
pub fn place(pages: &Pages, id: &str, index: Option<usize>) -> Result<Placement, PlaceError> {
    let others: Vec<&PageMeta> = favorites(pages)
        .into_iter()
        .filter(|p| p.id != id)
        .collect();
    let at = index.unwrap_or(others.len());
    if at > others.len() {
        return Err(PlaceError::IndexOutOfRange {
            index: at,
            len: others.len(),
        });
    }
    if others.iter().all(|p| p.favorite_key.is_some()) {
        let left = at
            .checked_sub(1)
            .and_then(|i| others[i].favorite_key.as_deref());
        let right = others.get(at).and_then(|p| p.favorite_key.as_deref());
        if let Some(key) = between(left, right) {
            return Ok(Placement {
                key,
                rewrites: Vec::new(),
            });
        }
    }
    let keys = spread(others.len() + 1);
    let rewrites = others
        .iter()
        .enumerate()
        .map(|(i, page)| (page, &keys[if i < at { i } else { i + 1 }]))
        .filter(|(page, key)| page.favorite_key.as_deref() != Some(key.as_str()))
        .map(|(page, key)| (page.id.clone(), key.clone()))
        .collect();
    Ok(Placement {
        key: keys[at].clone(),
        rewrites,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: &str, key: Option<&str>) -> PageMeta {
        let mut page = PageMeta::new(id.into(), None, format!("{id}.md"));
        page.favorite = key.is_some();
        page.favorite_key = key.map(str::to_string);
        page
    }

    fn pages(list: &[(&str, Option<&str>)]) -> Pages {
        list.iter()
            .map(|(id, key)| (id.to_string(), page(id, *key)))
            .collect()
    }

    fn ids(pages: &Pages) -> Vec<String> {
        favorites(pages).iter().map(|p| p.id.clone()).collect()
    }

    #[test]
    fn favorites_sort_by_key_then_id_and_skip_the_trash() {
        let mut state = pages(&[
            ("c", Some("a")),
            ("b", Some("a")),
            ("a", Some("i")),
            ("plain", None),
        ]);
        assert_eq!(ids(&state), ["b", "c", "a"]);
        state.get_mut("b").unwrap().trashed_at = Some(1.0);
        assert_eq!(ids(&state), ["c", "a"]);
    }

    #[test]
    fn a_free_gap_writes_only_the_placed_page() {
        let state = pages(&[
            ("a", Some("9")),
            ("b", Some("i")),
            ("c", Some("r")),
            ("x", None),
        ]);
        let last = place(&state, "x", None).unwrap();
        assert_eq!(
            last,
            Placement {
                key: "s".into(),
                rewrites: vec![]
            }
        );
        let first = place(&state, "x", Some(0)).unwrap();
        assert_eq!(
            first,
            Placement {
                key: "8".into(),
                rewrites: vec![]
            }
        );
        let middle = place(&state, "x", Some(1)).unwrap();
        assert_eq!(
            middle,
            Placement {
                key: "d".into(),
                rewrites: vec![]
            }
        );
        assert!(first.key.as_str() < "9" && "9" < middle.key.as_str() && middle.key.as_str() < "i");
    }

    #[test]
    fn the_first_favorite_gets_the_middle_key() {
        let state = pages(&[("x", None)]);
        assert_eq!(place(&state, "x", None).unwrap().key, "i");
    }

    #[test]
    fn moving_a_favorite_ignores_its_own_old_place() {
        let state = pages(&[("a", Some("9")), ("b", Some("i")), ("c", Some("r"))]);
        // c to the front: the others are a, b
        let moved = place(&state, "c", Some(0)).unwrap();
        assert!(moved.key.as_str() < "9" && moved.rewrites.is_empty());
        // c to the end of the others is "last": after b, so before its own old key counts for nothing
        let last = place(&state, "a", None).unwrap();
        assert_eq!(last.key, "s");
        assert!(matches!(
            place(&state, "c", Some(3)),
            Err(PlaceError::IndexOutOfRange { index: 3, len: 2 })
        ));
    }

    #[test]
    fn equal_neighbour_keys_rebalance_the_others() {
        // two devices each starred a page when nothing was starred: both took "i"
        let state = pages(&[("a", Some("i")), ("b", Some("i")), ("x", None)]);
        let placed = place(&state, "x", Some(1)).unwrap();
        let keys = spread(3);
        assert_eq!(placed.key, keys[1]);
        // `a` keeps nothing new if its key is already the first spread key; `b` moves to the third
        let mut after = state.clone();
        for (id, key) in &placed.rewrites {
            after.get_mut(id).unwrap().favorite_key = Some(key.clone());
        }
        let x = after.get_mut("x").unwrap();
        x.favorite = true;
        x.favorite_key = Some(placed.key);
        assert_eq!(ids(&after), ["a", "x", "b"]);
    }

    #[test]
    fn an_exhausted_gap_rebalances() {
        let low = format!("{}y", "0".repeat(23));
        let high = format!("{}z", "0".repeat(23));
        let state = pages(&[("a", Some(&low)), ("b", Some(&high)), ("x", None)]);
        let placed = place(&state, "x", Some(1)).unwrap();
        let mut after = state.clone();
        for (id, key) in &placed.rewrites {
            after.get_mut(id).unwrap().favorite_key = Some(key.clone());
        }
        let x = after.get_mut("x").unwrap();
        x.favorite = true;
        x.favorite_key = Some(placed.key.clone());
        assert_eq!(ids(&after), ["a", "x", "b"]);
        assert!(!placed.rewrites.is_empty());
    }

    #[test]
    fn a_favorite_without_a_key_is_given_one_by_a_rebalance() {
        let mut state = pages(&[("a", Some("i")), ("b", None)]);
        state.get_mut("b").unwrap().favorite = true;
        state.insert("x".into(), page("x", None));
        let placed = place(&state, "x", Some(0)).unwrap();
        let keys = spread(3);
        // `a` already holds the key its new place gets; `b` is given one
        assert_eq!(placed.rewrites, vec![("b".to_string(), keys[2].clone())]);
        assert_eq!(placed.key, keys[0]);
    }
}
