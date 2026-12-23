//! The way to a page: every retrieval function takes a `Reader`, and a `Reader` checks before it answers.

use basa_core::envelope::{Page, decode};
use basa_core::model::{DatabaseDef, DocNode, PageMeta, WorkspaceState};
use basa_core::ops::{RejectCode, Revision};
use basa_core::page_file::read_page_text;
use basa_core::report::ReadOnlyReason;

use super::access::View;
use super::error::{Result, RetrievalError};
use super::listing::{Gap, Skip};
use super::source::{SourceRef, evidence_revision};
use crate::read;
use crate::session::{PageRef, Vault};

/// A vault as one request may read it. Lives as long as its `View`, so never past the vault lock.
#[derive(Clone, Copy)]
pub struct Reader<'r, 'v> {
    vault: &'v Vault,
    view: &'r View<'v>,
}

/// A page's file as it is now, which is the file the index was built from.
pub struct PageText<'v> {
    pub meta: &'v PageMeta,
    pub revision: &'v Revision,
    pub bytes: Vec<u8>,
    /// The parse of exactly `bytes`: spans, blocks and frontmatter.
    pub page: &'v Page,
}

impl<'r, 'v> Reader<'r, 'v> {
    pub fn new(view: &'r View<'v>) -> Self {
        Self {
            vault: view.vault,
            view,
        }
    }

    pub fn view(&self) -> &'r View<'v> {
        self.view
    }

    /// The whole index, for the engines that take one (`database::rows_of`, `matches_filter`, `sort_rows`). It holds
    /// trashed and out-of-scope pages too: pass what comes out of it through `check` before using it.
    pub fn unchecked_state(&self) -> &'v WorkspaceState {
        &self.vault.index().state
    }

    /// The indexed metadata of a page the caller may read.
    pub fn page(&self, page: &PageRef) -> Result<&'v PageMeta> {
        self.vault
            .resolve(page)
            .filter(|id| self.view.permits(id))
            .and_then(|id| self.vault.index().state.pages.get(&id))
            .ok_or_else(|| RetrievalError::no_page(asked(page)))
    }

    /// Every page the caller may read, in id order, and those of its scope that cannot be read, so that `check` can say
    /// so. Nothing of a page may be told or counted before `check`.
    pub fn pages(&self) -> impl Iterator<Item = &'v PageMeta> {
        let (vault, view) = (self.vault, self.view);
        vault
            .index()
            .state
            .pages
            .values()
            .filter(|page| view.permits(&page.id) || view.unreadable(&page.id))
    }

    /// The indexed metadata of `id`, once it may be told and counted: the caller may read the page, its file is still
    /// the indexed one, and its properties were read. Note every other page in `Skipped`.
    pub fn check(&self, id: &str) -> Result<&'v PageMeta, Skip> {
        let index = self.vault.index();
        let meta = index.state.pages.get(id).ok_or(Skip::Hidden)?;
        if !self.view.permits(id) {
            return Err(if self.view.unreadable(id) {
                Skip::Unreadable
            } else {
                Skip::Hidden
            });
        }
        // the other reasons are about the body
        let unreadable = index.pages.get(id).is_some_and(|page| {
            matches!(
                page.read_only,
                Some(
                    ReadOnlyReason::OverLimit
                        | ReadOnlyReason::InvalidUtf8
                        | ReadOnlyReason::FrontmatterError
                )
            )
        });
        if unreadable {
            return Err(Skip::Unreadable);
        }
        if !self.view.permits_indexed(id) {
            return Err(Skip::Stale);
        }
        Ok(meta)
    }

    /// A page the caller named, once `check` accepts it.
    pub fn checked(&self, page: &PageRef) -> Result<&'v PageMeta> {
        let meta = self.page(page)?;
        self.check(&meta.id).map_err(|skip| match skip {
            Skip::Hidden => RetrievalError::no_page(asked(page)),
            Skip::Stale => RetrievalError::page_changed(asked(page)),
            Skip::Unreadable | Skip::Undetermined => unreadable(page),
        })
    }

    /// The revision the index was built from. `None` for a folder without a page file.
    pub fn revision(&self, meta: &PageMeta) -> Option<&'v Revision> {
        self.vault.scanned_revision(&meta.path)
    }

    /// The indexed body of a page that passes `check`. `None` also for a page without a parsed body.
    pub fn doc(&self, id: &str) -> Option<&'v DocNode> {
        self.check(id).ok()?;
        self.vault.index().state.docs.get(id)
    }

    /// A database's schema as its own file declares it. The indexed schema also has the select options found in its
    /// rows, those out of scope included.
    pub fn schema(&self, database: &PageRef) -> Result<DatabaseDef> {
        let read = self.read(database)?;
        read_page_text(&decode(&read.bytes).0)
            .database
            .ok_or_else(|| {
                let asked = asked(database);
                RetrievalError::new(
                    RejectCode::Invalid,
                    "not_a_database",
                    format!("{asked} is not a database"),
                )
                .with("argument", "database")
                .with("value", asked)
            })
    }

    /// Read a page's file. Unlike `Vault::read_page` it stores nothing: this revision is evidence, not a base to write
    /// on.
    pub fn read(&self, page: &PageRef) -> Result<PageText<'v>> {
        let meta = self.page(page)?;
        let index = self.vault.index();
        let (Some(parsed), Some(revision)) = (index.pages.get(&meta.id), self.revision(meta))
        else {
            return Err(unreadable(page));
        };
        let bytes = read::read_file(self.vault.root(), &meta.path).map_err(|_| unreadable(page))?;
        if read::sha256_hex(&bytes) != *revision {
            return Err(RetrievalError::page_changed(asked(page)));
        }
        Ok(PageText {
            meta,
            revision,
            bytes,
            page: parsed,
        })
    }

    /// The citation of a page that `page`, `read` or `check` allowed.
    pub fn source(&self, meta: &PageMeta) -> SourceRef {
        SourceRef {
            id: meta.id.clone(),
            title: meta.display_title().to_owned(),
            path: self.view.whole_workspace().then(|| meta.path.clone()),
            revision: self.revision(meta).map(evidence_revision),
            spot: None,
        }
    }

    /// `Gap::Scope` unless the caller may read everything below `container` (`None`: the whole workspace).
    pub fn scope_gap(&self, container: Option<&str>) -> Option<Gap> {
        let covered =
            container.map_or_else(|| self.view.whole_workspace(), |id| self.view.subtree(id));
        (!covered).then_some(Gap::Scope)
    }
}

fn asked(page: &PageRef) -> &str {
    match page {
        PageRef::Id(text) | PageRef::Path(text) => text,
    }
}

/// A folder without a page file, a file over the size limit, or a failed read. The cause names a path, so it is not
/// passed on.
fn unreadable(page: &PageRef) -> RetrievalError {
    let asked = asked(page);
    RetrievalError::new(
        RejectCode::Io,
        "page_unreadable",
        format!("{asked} has no page text that can be read"),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use basa_core::database;

    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::retrieval::access::Scope;
    use crate::retrieval::{Fingerprint, Listing, PageRequest, Skipped};
    use crate::session::OpenOptions;

    const OPEN: &str = "---\nid: \"open-id\"\n---\nShared text.\n";

    fn vault(dir: &TempDir) -> Vault {
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Private")).unwrap();
        fs::write(root.join("Open.md"), OPEN).unwrap();
        fs::write(
            root.join("Private.md"),
            "---\nid: \"private-id\"\n---\nTop.\n",
        )
        .unwrap();
        fs::write(
            root.join("Private/Secret.md"),
            "---\nid: \"secret-id\"\n---\nHidden text.\n",
        )
        .unwrap();
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&root, options).unwrap()
    }

    fn id(id: &str) -> PageRef {
        PageRef::Id(id.to_owned())
    }

    #[test]
    fn a_page_out_of_scope_answers_like_one_that_does_not_exist() {
        let dir = TempDir::new("retrieval-scope");
        let vault = vault(&dir);
        let mut scope = Scope::default();
        scope.connect("open-id");
        let view = scope.view(&vault);
        let reader = Reader::new(&view);

        for page in [
            id("secret-id"),
            PageRef::Path("Private/Secret.md".to_owned()),
        ] {
            let hidden = reader.read(&page).err().unwrap();
            assert_eq!(hidden, RetrievalError::no_page(asked(&page)));
        }
        assert_eq!(
            reader.page(&id("none")).unwrap_err(),
            RetrievalError::no_page("none")
        );

        assert_eq!(reader.check("secret-id").unwrap_err(), Skip::Hidden);
        assert_eq!(reader.check("none").unwrap_err(), Skip::Hidden);
        assert_eq!(
            reader.checked(&id("secret-id")).unwrap_err(),
            RetrievalError::no_page("secret-id")
        );
        assert_eq!(reader.doc("secret-id"), None);
        let listed: Vec<_> = reader.pages().map(|page| page.id.as_str()).collect();
        assert_eq!(listed, ["open-id"]);

        let source = reader.source(reader.page(&id("open-id")).unwrap());
        assert_eq!(source.path, None);
        assert_eq!(reader.scope_gap(Some("open-id")), None);
        assert_eq!(reader.scope_gap(None), Some(Gap::Scope));
        // the same answer for a container that exists and one that does not
        assert_eq!(reader.scope_gap(Some("private-id")), Some(Gap::Scope));
        assert_eq!(reader.scope_gap(Some("none")), Some(Gap::Scope));
    }

    #[test]
    fn a_page_whose_properties_were_not_read_is_unreadable_and_a_changed_one_stale() {
        let dir = TempDir::new("retrieval-check");
        let root = dir.path().join("vault");
        drop(vault(&dir));
        fs::write(root.join("Broken.md"), "---\nstatus: [open\n---\nText.\n").unwrap();
        let vault = vault(&dir);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let broken = reader.page(&PageRef::Path("Broken.md".to_owned())).unwrap();
        assert_eq!(reader.check(&broken.id).unwrap_err(), Skip::Unreadable);
        assert_eq!(
            reader.checked(&id(&broken.id)).unwrap_err().reason,
            "page_unreadable"
        );
        assert!(reader.check("open-id").is_ok() && reader.doc("open-id").is_some());
        assert_eq!(
            reader.schema(&id("open-id")).unwrap_err().reason,
            "not_a_database"
        );

        fs::write(root.join("Open.md"), "Other text.\n").unwrap();
        // a view remembers what it saw; the next request makes its own
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        assert_eq!(reader.check("open-id").unwrap_err(), Skip::Stale);
        assert_eq!(
            reader.checked(&id("open-id")).unwrap_err().reason,
            "page_changed"
        );
        assert_eq!(reader.doc("open-id"), None);
    }

    #[test]
    fn a_broken_row_is_missed_out_loud_inside_the_scope_and_never_mentioned_outside_it() {
        let dir = TempDir::new("retrieval-broken-row");
        drop(vault(&dir));
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Private/Records")).unwrap();
        for (path, text) in [
            (
                "Private/Records.md",
                "---\nid: db\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n",
            ),
            ("Private/Records/Good.md", "---\nid: good\n---\n"),
            (
                "Private/Records/Broken.md",
                "---\nstatus: [open\n---\nText.\n",
            ),
        ] {
            fs::write(root.join(path), text).unwrap();
        }
        let vault = vault(&dir);
        let broken = vault
            .resolve(&PageRef::Path("Private/Records/Broken.md".to_owned()))
            .unwrap();

        // what each grant is told of the database's two rows
        let unreadable = Gap::Unreadable { records: 1 };
        for (granted, skip, gaps) in [
            (Some("private-id"), Skip::Unreadable, vec![unreadable]),
            (Some("db"), Skip::Unreadable, vec![unreadable]),
            (Some("good"), Skip::Hidden, vec![Gap::Scope]),
            (None, Skip::Hidden, vec![Gap::Scope]),
        ] {
            let mut scope = Scope::default();
            if let Some(id) = granted {
                scope.connect(id);
            }
            let view = scope.view(&vault);
            let reader = Reader::new(&view);
            assert_eq!(reader.check(&broken).unwrap_err(), skip, "{granted:?}");
            assert_eq!(
                reader.pages().any(|page| page.id == broken),
                skip == Skip::Unreadable,
                "{granted:?}"
            );

            let mut skipped = Skipped::default();
            let rows: Vec<_> = database::rows_of(reader.unchecked_state(), "db")
                .into_iter()
                .filter_map(|row| reader.check(&row.id).map_err(|s| skipped.note(s)).ok())
                .collect();
            let window = PageRequest::new(10, None)
                .unwrap()
                .window(rows.len(), Fingerprint::new(&[]))
                .unwrap();
            let listing = Listing::new(window, rows, skipped.gaps(reader.scope_gap(Some("db"))));
            assert_eq!(listing.gaps(), gaps, "{granted:?}");
            assert_eq!(listing.total(), usize::from(granted.is_some()));
            assert!(!listing.counts_complete());
        }
    }

    #[test]
    fn a_schema_has_only_the_options_its_own_file_declares() {
        let dir = TempDir::new("retrieval-schema");
        drop(vault(&dir));
        let root = dir.path().join("vault");
        fs::create_dir_all(root.join("Tracker")).unwrap();
        fs::write(
            root.join("Tracker.md"),
            "---\nid: tracker-id\nkind: database\ndatabase:\n  properties:\n    - id: stage\n      name: Stage\n      type: select\n      options:\n        - id: open\n          name: Open\n  views: []\n---\n",
        )
        .unwrap();
        fs::write(
            root.join("Tracker/Row.md"),
            "---\nid: \"row-id\"\nStage: Undisclosed\n---\n",
        )
        .unwrap();
        let vault = vault(&dir);
        let mut scope = Scope::default();
        scope.open("tracker-id");
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        assert_eq!(reader.check("row-id").unwrap_err(), Skip::Hidden);

        let schema = reader.schema(&id("tracker-id")).unwrap();
        let schema = serde_json::to_string(&schema).unwrap();
        assert!(schema.contains("Open") && !schema.contains("Undisclosed"));
        let indexed = &reader.unchecked_state().pages["tracker-id"].database;
        let indexed = serde_json::to_string(indexed).unwrap();
        assert!(indexed.contains("Undisclosed"), "the index would tell it");
    }
    #[test]
    fn a_read_gives_the_indexed_file_or_says_that_it_changed_and_stores_nothing() {
        let dir = TempDir::new("retrieval-read");
        let vault = vault(&dir);
        let scope = Scope::agent();
        let view = scope.view(&vault);
        let reader = Reader::new(&view);

        let read = reader.read(&id("open-id")).unwrap();
        assert_eq!(read.bytes, OPEN.as_bytes());
        assert_eq!(reader.source(read.meta).path.as_deref(), Some("Open.md"));
        let revision = read.revision.clone();
        assert_eq!(vault.read_revision(&revision), None);

        fs::write(dir.path().join("vault/Open.md"), "Other text.\n").unwrap();
        assert_eq!(
            reader.read(&id("open-id")).err().unwrap().reason,
            "page_changed"
        );
        fs::remove_file(dir.path().join("vault/Open.md")).unwrap();
        assert_eq!(
            reader.read(&id("open-id")).err().unwrap().reason,
            "page_unreadable"
        );
    }
}
