//! The relation links in a row's frontmatter when pages are renamed, moved or copied.
//!
//! The values of a database's relation properties are `[[link]]` texts in its rows. They resolve by
//! the property's own rule (`core::relation`: the rows of the database the relation names, an exact
//! path first, then a unique title), not by the body's, so `core::relink` takes that rule as two
//! closures. This module builds them from the vault's state: `RowRelations` for one row, with the
//! resolver shared by every row of one operation, and the capture and rewrite of the rows an
//! operation can change a link of.

use crate::lock::LockGuard;
use crate::move_page::Captured;
use crate::read;
use crate::rename::{Linking, applied, merge_warnings, push_warning, write_page};
use crate::session::{RenameOutcome, Vault};
use basa_core::database::find_database_of;
use basa_core::envelope::{self, LIMITS};
use basa_core::load::IndexResolver;
use basa_core::model::{PageId, PageMeta, PropDef, PropType, WorkspaceState};
use basa_core::ops::{BaseStore, RejectCode, WriteOutcome};
use basa_core::relation::{self, Resolver};
use basa_core::relink::{self, RelationLinks};
use basa_core::tree::is_effectively_trashed;
use basa_core::vault_paths;
use std::collections::BTreeSet;

/// The forward relation properties of the database a row belongs to, which are the ones whose
/// links the row's file holds (a reverse relation is computed and never stored).
pub(crate) struct RowRelations<'r, 'a> {
    state: &'a WorkspaceState,
    resolver: &'r Resolver<'a>,
    props: Vec<&'a PropDef>,
    names: Vec<String>,
}

impl<'r, 'a> RowRelations<'r, 'a> {
    /// `None` when `row` is not a row of a database or its database has no forward relation.
    pub(crate) fn of(
        state: &'a WorkspaceState,
        resolver: &'r Resolver<'a>,
        row: &str,
    ) -> Option<Self> {
        let database = find_database_of(state, state.pages.get(row)?)?;
        let props: Vec<&PropDef> = database
            .database
            .as_ref()?
            .properties
            .iter()
            .filter(|prop| prop.kind == PropType::Relation && !prop.is_reverse_relation())
            .collect();
        if props.is_empty() {
            return None;
        }
        let names = props.iter().map(|prop| prop.name.clone()).collect();
        Some(RowRelations {
            state,
            resolver,
            props,
            names,
        })
    }

    /// Runs `f` with the closures that read and write this row's relation links.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&RelationLinks) -> R) -> R {
        let prop = |name: &str| self.props.iter().copied().find(|prop| prop.name == name);
        let resolve = |name: &str, text: &str| -> Option<PageId> {
            self.resolver
                .resolve(prop(name)?, text)
                .page()
                .map(str::to_owned)
        };
        let link = |name: &str, id: &PageId| relation::link_target(self.state, prop(name)?, id);
        f(&RelationLinks {
            properties: &self.names,
            resolve: &resolve,
            link: &link,
        })
    }

    /// Whether a link of `row` (read from its values in the state) resolves to a page of `watched`.
    fn links_into(&self, row: &PageMeta, watched: &BTreeSet<PageId>) -> bool {
        self.props.iter().any(|prop| {
            row.properties.get(&prop.id).is_some_and(|value| {
                relation::links_of(value).into_iter().any(|link| {
                    self.resolver
                        .resolve(prop, link)
                        .page()
                        .is_some_and(|id| watched.contains(id))
                })
            })
        })
    }
}

/// The live rows with a relation link that resolves, in the state as it is, to a page of `watched`.
pub(crate) fn rows_linking_into(
    state: &WorkspaceState,
    resolver: &Resolver,
    watched: &BTreeSet<PageId>,
) -> BTreeSet<PageId> {
    state
        .pages
        .iter()
        .filter(|(id, _)| !is_effectively_trashed(&state.pages, id))
        .filter(|(id, meta)| {
            RowRelations::of(state, resolver, id).is_some_and(|rows| rows.links_into(meta, watched))
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// Reads, as they are on disk now, the rows with a relation link into `watched` and records what each
/// relation link resolves to; nothing of their bodies is captured (`relink::capture_relations`). Each
/// row is stored in the base store so a write over it can merge. Rows that cannot be read are named
/// in the second result with the reason; their links are not rewritten.
pub(crate) fn capture_rows(
    vault: &Vault,
    watched: &BTreeSet<PageId>,
) -> (Vec<Captured>, Vec<(String, RejectCode, String)>) {
    let state = &vault.index.state;
    let resolver = Resolver::new(state);
    let mut captured = Vec::new();
    let mut failed = Vec::new();
    for id in rows_linking_into(state, &resolver, watched) {
        let Some(meta) = state.pages.get(&id) else {
            continue;
        };
        let Some(relations) = RowRelations::of(state, &resolver, &id) else {
            continue;
        };
        let bytes = match read::read_file(&vault.root, &meta.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                failed.push((meta.path.clone(), RejectCode::Io, error.to_string()));
                continue;
            }
        };
        let page = envelope::parse_page(
            &bytes,
            &IndexResolver::new(&vault.index, vault_paths::dirname(&meta.path)),
            LIMITS,
        );
        if let Some(reason) = page.read_only {
            failed.push((
                meta.path.clone(),
                RejectCode::ReadOnly,
                format!("the page is read-only ({reason:?}); its links are not rewritten"),
            ));
            continue;
        }
        let before = relations.with(|links| relink::capture_relations(&page, &bytes, links));
        match vault.base.put(&bytes) {
            Ok(revision) => captured.push(Captured {
                id,
                bytes,
                revision,
                before,
            }),
            Err(error) => failed.push((
                meta.path.clone(),
                RejectCode::Io,
                format!("base store: {error}"),
            )),
        }
    }
    (captured, failed)
}

/// Step 5 of a rename for the rows `capture_rows` read before it: after the files moved and the titles
/// were written, each row whose relation links no longer resolve to the pages they named is written again
/// with only those link targets replaced (`relink::relink_relations`). The index is read again first,
/// because the link a row gets is built from the title and path the pages have now. A write that fails
/// is a `retarget` warning, as for the body links. Returns whether a file changed.
pub(crate) fn relink_rows(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    rows: &[Captured],
    outcome: &mut RenameOutcome,
    warnings: &mut Vec<String>,
) -> bool {
    if rows.is_empty() {
        return false;
    }
    vault.refresh(&[], &[]);
    let mut writes: Vec<Linking> = Vec::new();
    let mut failed: Vec<(String, RejectCode, String)> = Vec::new();
    {
        let state = &vault.index.state;
        let resolver = Resolver::new(state);
        for row in rows {
            let Some(meta) = state.pages.get(&row.id) else {
                continue;
            };
            let Some(relations) = RowRelations::of(state, &resolver, &row.id) else {
                continue;
            };
            // the file as it is now: the rename may have written its title or body links
            let bytes = match read::read_file(&vault.root, &meta.path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    failed.push((meta.path.clone(), RejectCode::Io, error.to_string()));
                    continue;
                }
            };
            let dir = vault_paths::dirname(&meta.path);
            let page = envelope::parse_page(&bytes, &IndexResolver::new(&vault.index, dir), LIMITS);
            if page.read_only.is_some() {
                continue;
            }
            let edits =
                relations.with(|links| relink::relink_relations(&page, &bytes, &row.before, links));
            if edits.is_empty() {
                continue;
            }
            match vault.base.put(&bytes) {
                Ok(base) => writes.push(Linking {
                    id: row.id.clone(),
                    path: meta.path.clone(),
                    base,
                    bytes: relink::apply_edits(&bytes, edits),
                }),
                Err(error) => failed.push((
                    meta.path.clone(),
                    RejectCode::Io,
                    format!("base store: {error}"),
                )),
            }
        }
    }
    writes.sort_by(|a, b| a.path.cmp(&b.path));
    let mut changed = false;
    for write in &writes {
        let done = write_page(vault, guard, writer, write);
        changed |= !done.changed.is_empty();
        merge_warnings(warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = &done.outcome.revision {
                outcome.revisions.insert(write.id.clone(), revision.clone());
            }
        } else {
            push_warning(warnings, "retarget");
        }
        outcome.retargeted.push(done.outcome);
    }
    for (path, code, message) in failed {
        push_warning(warnings, "retarget");
        outcome
            .retargeted
            .push(WriteOutcome::rejected(&path, code, message));
    }
    changed
}

#[cfg(test)]
mod tests {
    use crate::move_page::support::{fixture, id_at, text};
    use crate::session::Vault;
    use basa_core::model::PropType;
    use basa_core::ops::Outcome;
    use basa_core::relation;
    use std::collections::BTreeMap;

    const PROJECTS: &str = "dbprojects000001";
    const ARCHIVE_DB: &str = "dbarchive0000001";
    const TASKS: &str = "dbtasks000000001";

    fn database(id: &str, properties: &str) -> String {
        format!(
            "---\nid: \"{id}\"\nkind: database\ndatabase: {{\"properties\": [{properties}], \"views\": []}}\n---\n"
        )
    }

    fn row(id: &str, extra: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\n{extra}---\n{body}")
    }

    /// Tasks relate to the rows of Projects (`Project`) and of Archive (`Past`).
    fn tasks_database() -> String {
        database(
            TASKS,
            r#"{"id":"project","name":"Project","type":"relation","relation":{"database":"dbprojects000001"}},{"id":"past","name":"Past","type":"relation","relation":{"database":"dbarchive0000001"}}"#,
        )
    }

    /// Every task row's relation targets as page ids, by row path and property.
    fn targets(vault: &Vault) -> BTreeMap<(String, String), Vec<String>> {
        let state = &vault.index.state;
        let tasks = state.pages.get(TASKS).expect("the tasks database");
        let props = &tasks.database.as_ref().unwrap().properties;
        let mut found = BTreeMap::new();
        for meta in state
            .pages
            .values()
            .filter(|meta| meta.parent_id.as_deref() == Some(TASKS))
        {
            for prop in props.iter().filter(|prop| prop.kind == PropType::Relation) {
                found.insert(
                    (meta.path.clone(), prop.name.clone()),
                    relation::targets(state, meta, prop),
                );
            }
        }
        found
    }

    #[test]
    fn renaming_a_row_rewrites_the_relation_link_in_place_and_the_body_link_of_the_same_file() {
        let task = row(
            "task000000000001",
            "# why\nProject:\n  - \"[[Alpha]]\"   # kept comment\n  - '[[Beta]]'\nOther: \"[[Alpha]]\"\nPast: [\"[[Alpha]]\"]\n",
            "Body [[Alpha]] and [[Beta]]\n",
        );
        let (_dir, mut vault) = fixture(
            "relation-rename",
            &[
                ("Projects.md", &database(PROJECTS, "")),
                ("Projects/Alpha.md", &row("alpha0000000001", "", "alpha\n")),
                ("Projects/Beta.md", &row("beta00000000001", "", "beta\n")),
                ("Archive.md", &database(ARCHIVE_DB, "")),
                (
                    "Archive/Alpha.md",
                    &row("oldalpha00000001", "", "same title, other database\n"),
                ),
                ("Tasks.md", &tasks_database()),
                ("Tasks/Task.md", &task),
            ],
        );
        let before = targets(&vault);
        let id = id_at(&vault, "Projects/Alpha.md");
        let out = vault.rename_page(&id, "Gamma", "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        // `Project` follows the renamed row; `Past` names Archive's Alpha, which did not change; `Other` is no
        // relation; the comment, the quoting and the order stay
        assert_eq!(
            text(&vault, "Tasks/Task.md"),
            "---\nid: \"task000000000001\"\n# why\nProject:\n  - \"[[Gamma]]\"   # kept comment\n  - '[[Beta]]'\nOther: \"[[Alpha]]\"\nPast: [\"[[Alpha]]\"]\n---\nBody [[Gamma]] and [[Beta]]\n"
        );
        assert_eq!(
            targets(&vault),
            before,
            "every relation resolves to the same rows"
        );
    }

    #[test]
    fn a_link_that_only_the_database_scoped_rule_resolves_is_rewritten() {
        // `[[Alpha]]` in the body means the page at the root, but in the relation it means the row of Projects
        let task = row(
            "task000000000001",
            "Project:\n  - \"[[Alpha]]\"\n",
            "plain\n",
        );
        let (_dir, mut vault) = fixture(
            "relation-scoped",
            &[
                (
                    "Alpha.md",
                    &row("topalpha00000001", "", "a page at the root\n"),
                ),
                ("Projects.md", &database(PROJECTS, "")),
                (
                    "Projects/Alpha.md",
                    &row("alpha0000000001", "", "the row\n"),
                ),
                ("Archive.md", &database(ARCHIVE_DB, "")),
                ("Tasks.md", &tasks_database()),
                ("Tasks/Task.md", &task),
            ],
        );
        let before = targets(&vault);
        assert_eq!(
            before[&("Tasks/Task.md".to_owned(), "Project".to_owned())],
            ["alpha0000000001"]
        );
        let id = id_at(&vault, "Projects/Alpha.md");
        let out = vault.rename_page(&id, "Delta", "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&vault, "Tasks/Task.md"),
            "---\nid: \"task000000000001\"\nProject:\n  - \"[[Delta]]\"\n---\nplain\n"
        );
        assert_eq!(targets(&vault), before);
    }

    #[test]
    fn a_rename_that_makes_a_title_ambiguous_writes_path_links_for_both_rows() {
        // `Ex` is the stored title of `Why.md`; `Zed` becomes `Ex` too, so a title link means neither
        let tasks = [
            (
                "Tasks/ToZed.md",
                row("tozed0000000001", "Project:\n  - \"[[Zed]]\"\n", ""),
            ),
            (
                "Tasks/ToWhy.md",
                row("towhy0000000001", "Project:\n  - \"[[Ex]]\"\n", ""),
            ),
            (
                "Tasks/ToBeta.md",
                row("tobeta000000001", "Project:\n  - \"[[Beta]]\"\n", ""),
            ),
        ];
        let mut files: Vec<(&str, String)> = vec![
            ("Projects.md", database(PROJECTS, "")),
            ("Projects/Zed.md", row("zed000000000001", "", "")),
            ("Projects/Why.md", row("why000000000001", "title: Ex\n", "")),
            ("Projects/Beta.md", row("beta00000000001", "", "")),
            ("Archive.md", database(ARCHIVE_DB, "")),
            ("Tasks.md", tasks_database()),
        ];
        files.extend(tasks.iter().map(|(path, text)| (*path, text.clone())));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        let (_dir, mut vault) = fixture("relation-ambiguous", &refs);
        let before = targets(&vault);
        let id = id_at(&vault, "Projects/Zed.md");
        let out = vault.rename_page(&id, "Ex", "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert_eq!(
            text(&vault, "Tasks/ToZed.md"),
            "---\nid: \"tozed0000000001\"\nProject:\n  - \"[[Projects/Ex]]\"\n---\n"
        );
        assert_eq!(
            text(&vault, "Tasks/ToWhy.md"),
            "---\nid: \"towhy0000000001\"\nProject:\n  - \"[[Projects/Why]]\"\n---\n"
        );
        // a row that names an unaffected page is not written
        assert_eq!(text(&vault, "Tasks/ToBeta.md"), tasks[2].1);
        assert_eq!(targets(&vault), before);
        assert!(
            !out.retargeted
                .iter()
                .any(|write| write.path == "Tasks/ToBeta.md"),
            "{:?}",
            out.retargeted
        );
    }

    #[test]
    fn moving_a_whole_database_keeps_every_relation_into_it_resolving_to_the_same_rows() {
        // `Beta` and `Beta2` share the title `Dup`, so only their paths name them
        let by_path = row(
            "bypath000000001",
            "Project:\n  - \"[[Projects/Alpha]]\"\nPast: \"[[Archive/Alpha]]\"\n",
            "",
        );
        let by_dup = row(
            "bydup0000000001",
            "Project:\n  - \"[[Projects/Beta]]\"  # c\n  - '[[Projects/Beta2|label]]'\n",
            "",
        );
        let by_title = row("bytitle00000001", "Project:\n  - '[[Solo]]'\n", "");
        let (_dir, mut vault) = fixture(
            "relation-move",
            &[
                ("Parking.md", &row("parking00000001", "", "new parent\n")),
                ("Projects.md", &database(PROJECTS, "")),
                ("Projects/Alpha.md", &row("alpha0000000001", "", "")),
                ("Projects/Solo.md", &row("solo00000000001", "", "")),
                (
                    "Projects/Beta.md",
                    &row("beta00000000001", "title: Dup\n", ""),
                ),
                (
                    "Projects/Beta2.md",
                    &row("beta00000000002", "title: Dup\n", ""),
                ),
                ("Archive.md", &database(ARCHIVE_DB, "")),
                ("Archive/Alpha.md", &row("oldalpha00000001", "", "")),
                ("Tasks.md", &tasks_database()),
                ("Tasks/ByPath.md", &by_path),
                ("Tasks/ByDup.md", &by_dup),
                ("Tasks/ByTitle.md", &by_title),
            ],
        );
        let before = targets(&vault);
        assert_eq!(
            before[&("Tasks/ByDup.md".to_owned(), "Project".to_owned())],
            ["beta00000000001", "beta00000000002"]
        );
        let (projects, parking) = (id_at(&vault, "Projects.md"), id_at(&vault, "Parking.md"));
        let out = vault.move_page(&projects, Some(&parking), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        // the links that still resolve (a path whose last part is a unique title, a title) and the one into the
        // database that stayed are not written; the paths that stopped resolving are written again
        assert_eq!(text(&vault, "Tasks/ByPath.md"), by_path);
        assert_eq!(text(&vault, "Tasks/ByTitle.md"), by_title);
        assert_eq!(
            text(&vault, "Tasks/ByDup.md"),
            "---\nid: \"bydup0000000001\"\nProject:\n  - \"[[Parking/Projects/Beta]]\"  # c\n  - '[[Parking/Projects/Beta2|label]]'\n---\n"
        );
        assert_eq!(
            targets(&vault),
            before,
            "every relation resolves to the same rows"
        );
        assert!(
            !out.retargeted.iter().any(
                |write| write.path.ends_with("ByPath.md") || write.path.ends_with("ByTitle.md")
            ),
            "{:?}",
            out.retargeted
        );
    }

    #[test]
    fn a_duplicated_database_leaves_the_original_rows_and_their_links_as_they_were() {
        // Projects relates to itself (`Parent`): the copy's rows name the copy's rows, the original is not written
        let projects = database(
            PROJECTS,
            r#"{"id":"parent","name":"Parent","type":"relation","relation":{"database":"dbprojects000001"}}"#,
        );
        let child = row("child0000000001", "Parent:\n  - \"[[Root]]\"\n", "");
        let (_dir, mut vault) = fixture(
            "relation-duplicate",
            &[
                ("Projects.md", &projects),
                ("Projects/Root.md", &row("root00000000001", "", "")),
                ("Projects/Child.md", &child),
            ],
        );
        let (original_root, original_db) = (
            text(&vault, "Projects/Root.md"),
            text(&vault, "Projects.md"),
        );
        let id = id_at(&vault, "Projects.md");
        let out = vault.duplicate_page(&id, &"dbcopy0000000001".to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert_eq!(text(&vault, "Projects/Child.md"), child);
        assert_eq!(text(&vault, "Projects/Root.md"), original_root);
        assert_eq!(text(&vault, "Projects.md"), original_db);
        let state = &vault.index.state;
        let copy_child = state
            .pages
            .values()
            .find(|meta| meta.path == "Projects (copy)/Child.md")
            .expect("the copy of Child");
        let copy_root = state
            .pages
            .values()
            .find(|meta| meta.path == "Projects (copy)/Root.md")
            .expect("the copy of Root");
        let prop = &state.pages["dbcopy0000000001"]
            .database
            .as_ref()
            .unwrap()
            .properties[0];
        assert_eq!(
            relation::targets(state, copy_child, prop),
            std::slice::from_ref(&copy_root.id)
        );
    }

    const SELF: &str = "dbself0000000001";
    const COPY: &str = "dbselfcopy000001";

    /// A database with sub-items (`Parent`), dependencies (`Blocked by`) and its reverse (`Blocking`), both on
    /// itself, and a relation to Archive.
    fn self_related() -> String {
        let properties = r#"{"id":"parent","name":"Parent","type":"relation","relation":{"database":"dbself0000000001","limit":1}},{"id":"blockedBy","name":"Blocked by","type":"relation","relation":{"database":"dbself0000000001"}},{"id":"blocking","name":"Blocking","type":"relation","relation":{"database":"dbself0000000001","reverseOf":"blockedBy"}},{"id":"past","name":"Past","type":"relation","relation":{"database":"dbarchive0000001"}}"#;
        format!(
            "---\nid: \"{SELF}\"\nkind: database\ndatabase: {{\"properties\": [{properties}], \"views\": [], \"subItems\": \"parent\", \"dependencies\": \"blockedBy\"}}\n---\n"
        )
    }

    fn self_related_vault(label: &str) -> (crate::paths::test_support::TempDir, Vault) {
        fixture(
            label,
            &[
                ("Work.md", &self_related()),
                ("Work/Root.md", &row("root00000000001", "", "")),
                (
                    "Work/Child.md",
                    &row(
                        "child0000000001",
                        "Parent:\n  - \"[[Root]]\"\nPast: \"[[Old]]\"\n",
                        "",
                    ),
                ),
                ("Work/A.md", &row("a00000000000001", "", "")),
                (
                    "Work/B.md",
                    &row("b00000000000001", "\"Blocked by\":\n  - \"[[A]]\"\n", ""),
                ),
                ("Archive.md", &database(ARCHIVE_DB, "")),
                ("Archive/Old.md", &row("old000000000001", "", "")),
            ],
        )
    }

    #[test]
    fn a_copied_database_nests_and_blocks_among_its_own_rows() {
        use basa_core::database::sub_item_tree;
        use basa_core::formula::Formulas;
        use basa_core::model::{PageKind, PropValue};

        let (_dir, mut vault) = self_related_vault("relation-self-copy");
        let work = id_at(&vault, "Work.md");
        let original_bytes: Vec<(String, String)> = [
            "Work.md",
            "Work/Root.md",
            "Work/Child.md",
            "Work/A.md",
            "Work/B.md",
        ]
        .iter()
        .map(|path| ((*path).to_owned(), text(&vault, path)))
        .collect();
        let out = vault.duplicate_page(&work, &COPY.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);

        let state = &vault.index.state;
        let copy = &state.pages[COPY];
        assert_eq!(copy.kind, PageKind::Database);
        let definition = copy.database.as_ref().unwrap();
        let named = |id: &str| {
            definition
                .properties
                .iter()
                .find(|prop| prop.id == id)
                .and_then(|prop| prop.relation.as_ref())
                .unwrap()
        };
        for id in ["parent", "blockedBy", "blocking"] {
            assert_eq!(
                named(id).database.as_deref(),
                Some(COPY),
                "{id} names the copy"
            );
        }
        // a relation to another database and `reverseOf` are not changed
        assert_eq!(named("past").database.as_deref(), Some(ARCHIVE_DB));
        assert_eq!(named("blocking").reverse_of.as_deref(), Some("blockedBy"));

        // the sub-items nest as they do in the original
        let rows = |database: &str| -> BTreeMap<String, String> {
            state
                .pages
                .values()
                .filter(|meta| meta.parent_id.as_deref() == Some(database))
                .map(|meta| (meta.title.clone(), meta.id.clone()))
                .collect()
        };
        let (then, now) = (rows(&work), rows(COPY));
        let nest =
            |database: &str, rows: &BTreeMap<String, String>| -> Vec<(String, Option<String>)> {
                let by_id: BTreeMap<&String, &String> =
                    rows.iter().map(|(title, id)| (id, title)).collect();
                let definition = state.pages[database].database.as_ref().unwrap();
                sub_item_tree(state, database, definition, None)
                    .into_iter()
                    .map(|node| {
                        (
                            by_id[&node.id].clone(),
                            node.parent.map(|parent| by_id[&parent].clone()),
                        )
                    })
                    .collect()
            };
        let nested = nest(COPY, &now);
        assert_eq!(nested, nest(&work, &then));
        assert!(
            nested.contains(&("Child".to_owned(), Some("Root".to_owned()))),
            "{nested:?}"
        );

        // `Blocking` of the copy's A lists the copy's B only
        let fx = Formulas::in_workspace(state, COPY, definition, "2026-11-16");
        let blocking = definition
            .properties
            .iter()
            .find(|prop| prop.id == "blocking")
            .unwrap();
        assert_eq!(
            fx.computed(&state.pages[&now["A"]], blocking)
                .map_err(|e| e.message),
            Ok(PropValue::List(vec!["B".to_owned()]))
        );
        // the copy's links name the copy's rows, and the one to Archive still names Archive's row
        let copy_child = &state.pages[&now["Child"]];
        let forward = |id: &str| {
            definition
                .properties
                .iter()
                .find(|prop| prop.id == id)
                .unwrap()
        };
        assert_eq!(
            relation::targets(state, copy_child, forward("parent")),
            [now["Root"].clone()]
        );
        assert_eq!(
            relation::targets(state, copy_child, forward("past")),
            ["old000000000001"]
        );

        // the original is as it was
        for (path, before) in &original_bytes {
            assert_eq!(&text(&vault, path), before, "{path}");
        }
    }
}
