//! Path keys: the form in which sync compares paths.
//!
//! A key is the path in Unicode NFC, case-folded. The original spelling is kept and written; the key only decides
//! whether two paths are the same item. Case folding is `str::to_lowercase`, not full Unicode case folding: it
//! agrees with the fold on every character that has a lowercase form, and differs on a few (`ß` stays `ß`, where
//! the fold gives `ss`; final sigma stays `ς`). Those pairs are two items here, which is the safe side: two
//! spellings synced separately are never merged by mistake. The lowercased text is normalized again, because
//! lowercasing may produce a sequence that is not NFC.

use std::collections::BTreeMap;

use unicode_normalization::UnicodeNormalization;

/// The comparison key of a vault-relative path.
pub fn path_key(path: &str) -> String {
    // ASCII is already NFC and its lowercase is ASCII, so both normalizations are the identity.
    if path.is_ascii() {
        return path.to_ascii_lowercase();
    }
    let lowered: String = path.nfc().collect::<String>().to_lowercase();
    lowered.nfc().collect()
}

/// Two or more entries of one side whose paths have one key (possible on a case-sensitive volume, or when two
/// spellings of one name are both present). Such entries are not synced; the status names every path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyCollision {
    pub key: String,
    /// Every path with this key, sorted, at least two.
    pub paths: Vec<String>,
}

/// The key collisions among `paths`, ordered by key.
pub fn key_collisions<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<KeyCollision> {
    let mut by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths {
        by_key
            .entry(path_key(path))
            .or_default()
            .push(path.to_owned());
    }
    by_key
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(key, mut paths)| {
            paths.sort();
            KeyCollision { key, paths }
        })
        .collect()
}

/// The key of a directory path: no leading or trailing `/`, and `""` for the vault root (`""`, `"."`, `"/"`).
pub fn dir_key(dir: &str) -> String {
    let trimmed = dir.trim_matches('/');
    if trimmed == "." {
        String::new()
    } else {
        path_key(trimmed)
    }
}

/// Whether the file or directory with key `path_key` is `dir_key` itself or below it. The root contains everything.
pub fn key_is_under(path_key: &str, dir_key: &str) -> bool {
    dir_key.is_empty()
        || path_key == dir_key
        || path_key
            .strip_prefix(dir_key)
            .is_some_and(|rest| rest.starts_with('/'))
}
