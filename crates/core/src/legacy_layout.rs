//! The layout of vaults written before 2026-12.
//!
//! Basa derives from Morrow (see NOTICE), and vaults written by Morrow or by Basa before 2026-12 use Morrow's
//! names. This module is the one place that knows them, so that such a vault opens with its pages, ids and
//! order intact.
//!
//! - The vault's own folder was `.morrow/`; it is now `.basa/` (`vault_paths::OWN_DIR`). Opening a writable vault
//!   renames the old folder once when it holds nothing but files Basa reads ([`can_adopt`]); a read-only vault, or
//!   one whose old folder Morrow still uses, keeps it: Basa reads from it and writes only to `.basa/`.
//! - Interrupted writes left `<name>.morrow-tmp-<suffix>` files ([`TEMP_MARKER`]); they are never pages and are
//!   skipped like Basa's own `.basa-tmp-` files.
//! - Morrow kept page ids and sibling order in `workspace.json` in that folder ([`Registry`]); it is imported once
//!   into the path index, for pages whose files carry no `id:` of their own.
//! - Morrow's sync named a conflict copy `<stem> (conflict from <device>).md` ([`CONFLICT_COPY_MARKER`]).
//! - The editor kept its per-machine choices under `morrow.` keys in the web view's storage
//!   ([`STORAGE_PREFIX`]); the editor moves them to `basa.` keys on start.

use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::load::PathIndex;
use crate::model::PageId;
use crate::page_file::is_valid_id;
use crate::report::Report;

/// The own folder of a vault written before 2026-12; `vault_paths::OWN_DIR` replaces it.
pub const FOLDER: &str = ".morrow";
/// What an interrupted write of an older version left in a file name.
pub const TEMP_MARKER: &str = ".morrow-tmp-";
/// The hub's git exclusion for those files: the marker anywhere in the name, as in `Page.md.morrow-tmp-1a2b`.
pub const TEMP_GLOB: &str = "*.morrow-tmp-*";
/// The registry file, in the own folder (or in [`FOLDER`] until it is renamed).
pub const REGISTRY_FILE: &str = "workspace.json";
/// The only entries an old folder may hold for the rename to take it over: the registry, the editor's property
/// types, and the folder view file macOS writes. Anything else means another app still uses the folder.
pub const ADOPTABLE: [&str; 3] = [REGISTRY_FILE, "property-types.json", ".DS_Store"];
/// The part of a conflict copy's name that an older sync wrote: `<stem> (conflict from <device>).md`.
pub const CONFLICT_COPY_MARKER: &str = "conflict from ";
/// Who made such a copy, as `vault_paths::conflict_original` names it.
pub const CONFLICT_COPY_SOURCE: &str = "an older sync";
/// The prefix of the editor's storage keys before they became `basa.`.
pub const STORAGE_PREFIX: &str = "morrow.";

/// Whether an old folder holding exactly `entries` (names, in any order) can be renamed to `vault_paths::OWN_DIR`:
/// it holds nothing but [`ADOPTABLE`] files.
pub fn can_adopt<'a>(entries: impl IntoIterator<Item = &'a str>) -> bool {
    entries.into_iter().all(|name| ADOPTABLE.contains(&name))
}

/// A registry an older version wrote: for each vault-relative page path, its id and its sibling order.
pub struct Registry(Map<String, Value>);

impl Registry {
    /// The registry in `bytes`, or `None` with a report when it is not one. The import waits for a readable file:
    /// a failed read does not mark the registry imported.
    pub fn parse(bytes: &[u8], reports: &mut Vec<Report>) -> Option<Registry> {
        let cause = match serde_json::from_slice::<Value>(bytes) {
            Ok(mut decoded) => {
                if let Some(Value::Object(pages)) = decoded
                    .as_object_mut()
                    .and_then(|o| o.shift_remove("pages"))
                {
                    return Some(Registry(pages));
                }
                "has no `pages` object".into()
            }
            Err(e) => format!("is not JSON ({e})"),
        };
        reports.push(Report::Other {
            code: "legacy_registry_unreadable".into(),
            message: format!(
                "{REGISTRY_FILE} of an older workspace {cause}; the import waits for a readable file"
            ),
        });
        None
    }

    /// Every entry: its path and its id when the id is a valid one.
    pub fn ids(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.0.iter().map(|(path, record)| {
            (
                path.as_str(),
                record["id"].as_str().filter(|id| is_valid_id(id)),
            )
        })
    }

    /// The paths of the entries that carry a sibling order.
    pub fn ordered_paths(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(|(_, record)| record["order"].is_number())
            .map(|(path, _)| path.as_str())
    }

    /// The sibling order of the page at `path`.
    pub fn order(&self, path: &str) -> Option<f64> {
        self.0.get(path)?["order"].as_f64()
    }
}

/// The path index as it is stored. Before 2026-12 the flag that the registry was imported had Morrow's name;
/// both names load.
#[derive(Deserialize)]
pub(crate) struct StoredPathIndex {
    ids: BTreeMap<String, PageId>,
    #[serde(default)]
    file_ids: BTreeMap<String, PageId>,
    #[serde(default)]
    replaces: BTreeMap<String, String>,
    order_keys: BTreeMap<String, String>,
    #[serde(alias = "morrow_imported")]
    legacy_registry_imported: bool,
}

impl From<StoredPathIndex> for PathIndex {
    fn from(stored: StoredPathIndex) -> PathIndex {
        PathIndex {
            ids: stored.ids,
            file_ids: stored.file_ids,
            replaces: stored.replaces,
            order_keys: stored.order_keys,
            legacy_registry_imported: stored.legacy_registry_imported,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_folder_is_adopted_only_when_it_holds_nothing_but_files_basa_reads() {
        assert!(can_adopt([]));
        assert!(can_adopt([
            "workspace.json",
            "property-types.json",
            ".DS_Store"
        ]));
        assert!(!can_adopt(["workspace.json", "history"]));
        assert!(!can_adopt(["recent.json"]));
    }

    #[test]
    fn a_path_index_loads_under_the_old_and_the_new_name_of_the_import_flag() {
        let old = r#"{"ids":{"A.md":"a"},"order_keys":{},"morrow_imported":true}"#;
        let new = r#"{"ids":{"A.md":"a"},"order_keys":{},"legacy_registry_imported":true}"#;
        let old: PathIndex = serde_json::from_str(old).unwrap();
        let new: PathIndex = serde_json::from_str(new).unwrap();
        assert_eq!(old, new);
        assert!(new.legacy_registry_imported);
        assert!(
            serde_json::to_string(&new)
                .unwrap()
                .contains("\"legacy_registry_imported\":true")
        );
        assert!(serde_json::from_str::<PathIndex>(r#"{"ids":{},"order_keys":{}}"#).is_err());
    }

    #[test]
    fn a_registry_that_is_not_one_is_a_report() {
        let mut reports = Vec::new();
        assert!(Registry::parse(b"not json", &mut reports).is_none());
        assert!(Registry::parse(b"{\"version\":1}", &mut reports).is_none());
        assert_eq!(reports.len(), 2);
        let registry = Registry::parse(
            br#"{"pages":{"A.md":{"id":"abcdefgh12345678","order":2},"B.md":{"id":"no!"}}}"#,
            &mut reports,
        )
        .unwrap();
        assert_eq!(
            registry.ids().collect::<Vec<_>>(),
            [("A.md", Some("abcdefgh12345678")), ("B.md", None)]
        );
        assert_eq!(registry.ordered_paths().collect::<Vec<_>>(), ["A.md"]);
        assert_eq!(registry.order("A.md"), Some(2.0));
        assert_eq!(registry.order("B.md"), None);
    }
}
