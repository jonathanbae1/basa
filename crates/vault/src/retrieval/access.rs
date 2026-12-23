//! What one caller may see of the vault, checked against the pages as they are now.
//!
//! A scope belongs to one request. It is never kept for the next one, and nothing a model or a tool argument says
//! adds to it. Being let in to the vault at all (a hub token, the schema grant) is decided before this.

use std::cell::RefCell;
use std::collections::HashMap;

use basa_core::cell_values::is_computed_cell;
use basa_core::frontmatter::{BASA_KEYS, MANAGED_KEYS};
use basa_core::model::{PageMeta, PropDef, PropType};
use basa_core::vault_paths::is_in_trash;

use crate::paths;
use crate::session::Vault;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Caller {
    /// The command line and MCP.
    Agent,
    /// The Assistant, over every page.
    Workspace,
    /// The Assistant, over the pages the person included.
    #[default]
    Provided,
}

/// The pages one caller was granted. The default grants nothing.
#[derive(Default)]
pub struct Scope<'a> {
    caller: Caller,
    open: Option<&'a str>,
    connected: Vec<&'a str>,
}

impl<'a> Scope<'a> {
    /// Every live page with all of its metadata, for the command line and MCP.
    pub fn agent() -> Self {
        Self {
            caller: Caller::Agent,
            ..Self::default()
        }
    }

    /// Every live page, for the Assistant.
    pub fn workspace() -> Self {
        Self {
            caller: Caller::Workspace,
            ..Self::default()
        }
    }

    /// Grants one page, without its subpages.
    pub fn open(&mut self, id: &'a str) {
        self.open = Some(id);
    }

    /// Grants a page and everything below it.
    pub fn connect(&mut self, id: &'a str) {
        self.connected.push(id);
    }

    /// Whether the person named this page, or the whole workspace, rather than a page above it.
    pub fn direct(&self, id: &str) -> bool {
        self.whole_workspace() || self.open == Some(id) || self.connected.contains(&id)
    }

    fn whole_workspace(&self) -> bool {
        self.caller != Caller::Provided
    }

    pub fn view<'v>(&'v self, vault: &'v Vault) -> View<'v> {
        View {
            scope: self,
            vault,
            above: RefCell::default(),
            current: RefCell::default(),
        }
    }
}

/// How a page stands with everything above it.
#[derive(Clone, Copy)]
struct Standing {
    available: bool,
    connected: bool,
}

const UNAVAILABLE: Standing = Standing {
    available: false,
    connected: false,
};

/// A scope against the vault as it is now. It lives only as long as the vault lock: a page that moved, went to the
/// trash or changed on disk is judged again by the next view.
pub struct View<'v> {
    scope: &'v Scope<'v>,
    pub(super) vault: &'v Vault,
    /// Pages already judged as the parent of another, so that the rows of a database share one walk to the root.
    above: RefCell<HashMap<&'v str, Standing>>,
    current: RefCell<HashMap<&'v str, bool>>,
}

impl<'v> View<'v> {
    pub fn whole_workspace(&self) -> bool {
        self.scope.whole_workspace()
    }

    fn page(&self, id: &str) -> Option<&'v PageMeta> {
        self.vault.index().state.pages.get(id)
    }

    fn live(page: &PageMeta) -> bool {
        page.trashed_at.is_none() && !is_in_trash(&page.path)
    }

    /// For a caller that was given pages, whether the Assistant can open this one.
    fn readable(&self, page: &PageMeta) -> bool {
        let index = self.vault.index();
        self.whole_workspace()
            || index.folder_only.contains(&page.id)
            || index
                .pages
                .get(&page.id)
                .is_some_and(|parsed| parsed.read_only.is_none())
    }

    fn is_current(&self, page: &'v PageMeta) -> bool {
        *self
            .current
            .borrow_mut()
            .entry(&page.id)
            .or_insert_with(|| {
                if self.vault.index().folder_only.contains(&page.id) {
                    paths::resolve(self.vault.root(), &page.path).is_ok_and(|dir| dir.is_dir())
                } else {
                    self.vault.is_current(&page.path)
                }
            })
    }

    /// How the page `id` stands as the parent of another.
    fn above(&self, id: Option<&'v str>) -> Standing {
        let mut above = self.above.borrow_mut();
        let mut walked = Vec::new();
        let mut next = id;
        let mut standing = loop {
            let Some(id) = next else {
                break Standing {
                    available: true,
                    connected: false,
                };
            };
            if let Some(known) = above.get(id) {
                break *known;
            }
            let Some(page) = self.page(id) else {
                // The app shows a page whose parent is gone at the top level. It proves no connection.
                break Standing {
                    available: self.whole_workspace(),
                    connected: false,
                };
            };
            // A cycle comes back to this entry and has no root.
            above.insert(&page.id, UNAVAILABLE);
            walked.push(page);
            next = page.parent_id.as_deref();
        };
        for page in walked.into_iter().rev() {
            standing.available = standing.available
                && Self::live(page)
                && self.readable(page)
                && (self.whole_workspace() || self.is_current(page));
            standing.connected |= self.scope.connected.contains(&page.id.as_str());
            above.insert(&page.id, standing);
        }
        standing
    }

    /// The page and everything above it, whether or not the page itself is readable.
    fn placed(&self, page: &'v PageMeta) -> Standing {
        if !Self::live(page)
            || (self.vault.index().folder_only.contains(&page.id) && !self.is_current(page))
        {
            return UNAVAILABLE;
        }
        let above = self.above(page.parent_id.as_deref());
        Standing {
            available: above.available,
            connected: above.connected || self.scope.connected.contains(&page.id.as_str()),
        }
    }

    fn standing(&self, id: &str) -> Standing {
        self.page(id)
            .filter(|page| self.readable(page))
            .map_or(UNAVAILABLE, |page| self.placed(page))
    }

    fn granted(&self, id: &str, standing: Standing) -> bool {
        standing.available
            && (self.whole_workspace() || standing.connected || self.scope.open == Some(id))
    }

    /// Whether the page could be granted: it and every page above it are live and, for a caller that was given pages,
    /// readable.
    pub fn available(&self, id: &str) -> bool {
        self.standing(id).available
    }

    pub fn permits(&self, id: &str) -> bool {
        self.granted(id, self.standing(id))
    }

    /// Whether `permits` refuses the page only because it cannot be opened. The grant covers it, so a count says that it
    /// is incomplete instead of leaving the page out without a word.
    pub fn unreadable(&self, id: &str) -> bool {
        self.page(id)
            .is_some_and(|page| !self.readable(page) && self.granted(id, self.placed(page)))
    }

    /// `permits`, and the page's file is still the one the index was built from. Needed before anything from the index
    /// is told or counted: a title, a property, a snippet, a task. It looks at the file once per view.
    pub fn permits_indexed(&self, id: &str) -> bool {
        self.permits(id) && self.page(id).is_some_and(|page| self.is_current(page))
    }

    /// Whether everything below the page is granted too. Without it a count of its rows is not the whole count, and the
    /// reply says so whether or not rows were left out.
    pub fn subtree(&self, id: &str) -> bool {
        let standing = self.standing(id);
        standing.available && (self.whole_workspace() || standing.connected)
    }

    /// Whether the caller is told of a frontmatter key.
    pub fn shows_field(&self, name: &str) -> bool {
        self.scope.caller == Caller::Agent || ordinary_field(name)
    }

    /// Whether the caller is told of a column. The Assistant gets no computed one: its value comes from other columns
    /// and other databases, and would tell what they hold. A relation names pages, which a caller that was given pages
    /// may not see. A column that is not shown must not filter, sort or group either.
    pub fn shows_property(&self, prop: &PropDef) -> bool {
        self.scope.caller == Caller::Agent
            || (ordinary_field(&prop.name)
                && ordinary_field(&prop.id)
                && !is_computed_cell(prop)
                && (self.whole_workspace() || prop.kind != PropType::Relation))
    }
}

/// A frontmatter key or column that is the person's own content, rather than Basa's bookkeeping or about who may do what.
pub(crate) fn ordinary_field(name: &str) -> bool {
    let key = name.trim().to_ascii_lowercase();
    !key.is_empty()
        && !key.starts_with(['_', '.'])
        && !MANAGED_KEYS
            .iter()
            .chain(BASA_KEYS)
            .any(|k| key.eq_ignore_ascii_case(k))
        && ![
            "basa",
            "repeat",
            "template",
            "automation",
            "collab",
            "permission",
            "share",
            "assignee",
            "source_",
            "comment",
            "webhook",
            "reminder",
            "recurrence",
        ]
        .iter()
        .any(|&prefix| key.starts_with(prefix))
        && !matches!(
            key.as_str(),
            "aliases"
                | "captured"
                | "createdat"
                | "updatedat"
                | "trashedat"
                | "archivedat"
                | "lastopenedat"
                | "parentid"
                | "orderkey"
                | "favoritekey"
                | "dailydate"
                | "encrypted"
                | "path"
                | "members"
                | "owner"
                | "acl"
        )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::session::OpenOptions;

    const DB: &str = "---\nid: db\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n";

    struct Fixture {
        root: tempfile::TempDir,
        vault: Vault,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            for (path, text) in [
                ("Area.md", "---\nid: area\n---\nArea"),
                ("Area/Records.md", DB),
                ("Area/Records/One.md", "---\nid: one\n---\nOne"),
                ("Area/Records/Two.md", "---\nid: two\n---\nTwo"),
                ("Area 2.md", "---\nid: lookalike\n---\nOther"),
                ("Private.md", "---\nid: private\n---\nPrivate"),
                ("Private/Secret.md", "---\nid: secret\n---\nSecret"),
            ] {
                let file = root.path().join("vault").join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let options = OpenOptions {
                state_root: Some(root.path().join("state")),
            };
            let vault = Vault::open(&root.path().join("vault"), options).unwrap();
            Self { root, vault }
        }

        fn path(&self, rel: &str) -> PathBuf {
            self.root.path().join("vault").join(rel)
        }

        fn rename(&mut self, from: &str, to: &str) {
            let to = self.path(to);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::rename(self.path(from), to).unwrap();
            self.vault.refresh(&[], &[]);
        }

        /// The pages of the fixture that the scope is told of.
        fn seen(&self, scope: &Scope) -> Vec<&str> {
            let view = scope.view(&self.vault);
            self.vault
                .index()
                .state
                .pages
                .keys()
                .map(String::as_str)
                .filter(|id| view.permits_indexed(id))
                .collect()
        }
    }

    fn connected(id: &str) -> Scope<'_> {
        let mut scope = Scope::default();
        scope.connect(id);
        scope
    }

    #[test]
    fn a_scope_covers_what_was_granted_and_nothing_beside_or_above_it() {
        let f = Fixture::new();
        assert!(f.seen(&Scope::default()).is_empty());
        assert_eq!(f.seen(&connected("area")), ["area", "db", "one", "two"]);
        assert_eq!(f.seen(&connected("one")), ["one"]);
        assert!(f.seen(&connected("no-such-page")).is_empty());

        let mut open = Scope::default();
        open.open("db");
        assert_eq!(f.seen(&open), ["db"]);
        let view = open.view(&f.vault);
        assert!(!view.subtree("db") && !view.subtree("private"));
        assert!(connected("area").view(&f.vault).subtree("db"));
        assert!(!connected("one").view(&f.vault).subtree("db"));

        for whole in [Scope::agent(), Scope::workspace()] {
            assert_eq!(f.seen(&whole).len(), 7);
            assert!(!whole.view(&f.vault).permits("no-such-page"));
        }
    }

    #[test]
    fn a_page_moved_out_or_into_the_trash_is_gone_and_one_moved_in_is_covered() {
        let mut f = Fixture::new();
        let scope = connected("area");
        f.rename("Area/Records/One.md", "Private/One.md");
        assert_eq!(f.seen(&scope), ["area", "db", "two"]);
        f.rename("Private/Secret.md", "Area/Secret.md");
        assert_eq!(f.seen(&scope), ["area", "db", "secret", "two"]);
        f.rename("Area/Secret.md", ".trash/Secret.md");
        assert_eq!(f.seen(&scope), ["area", "db", "two"]);
        assert!(!f.seen(&Scope::agent()).contains(&"secret"));
        assert!(!f.seen(&Scope::workspace()).contains(&"secret"));

        // The connected page itself in the trash takes everything below it along.
        f.rename("Area", ".trash/Area");
        f.rename("Area.md", ".trash/Area.md");
        assert!(f.seen(&scope).is_empty());
        assert_eq!(f.seen(&Scope::agent()), ["lookalike", "one", "private"]);
    }

    #[test]
    fn an_index_older_than_the_file_is_not_told_and_checking_stores_nothing() {
        let f = Fixture::new();
        let entries = |dir: PathBuf| {
            let mut found = Vec::new();
            let mut folders = vec![dir];
            while let Some(dir) = folders.pop() {
                for entry in fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        folders.push(path);
                    } else {
                        found.push(path);
                    }
                }
            }
            found.sort();
            found
        };
        let before = entries(f.root.path().join("state"));
        let scope = connected("area");
        assert_eq!(f.seen(&scope).len(), 4);
        assert_eq!(entries(f.root.path().join("state")), before);

        // The same size, so only the content or the time stamps tell.
        fs::write(f.path("Area/Records/One.md"), "---\nid: one\n---\nEno").unwrap();
        let view = scope.view(&f.vault);
        assert!(view.permits("one") && !view.permits_indexed("one"));
        assert!(view.permits_indexed("two"));
        fs::remove_file(f.path("Area/Records/Two.md")).unwrap();
        assert_eq!(f.seen(&scope), ["area", "db"]);
        for whole in [Scope::agent(), Scope::workspace()] {
            assert!(!f.seen(&whole).contains(&"one"));
        }
        // A given page is out of reach once a page above it cannot be checked.
        fs::write(f.path("Area.md"), [0xff, 0xff]).unwrap();
        assert!(f.seen(&scope).is_empty());
    }

    /// Every page old enough for the scan to vouch for it.
    #[cfg(unix)]
    fn settled() -> Fixture {
        let mut f = Fixture::new();
        std::thread::sleep(std::time::Duration::from_millis(2_100));
        f.vault.refresh(&[], &[]);
        f
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_scan_vouches_for_is_checked_again_when_its_old_time_is_put_back() {
        let f = settled();
        let path = f.path("Area/Records/One.md");
        let old = fs::metadata(&path).unwrap().modified().unwrap();
        let replace = |text: &str| {
            fs::write(&path, text).unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(old).unwrap();
        };
        assert!(f.vault.is_current("Area/Records/One.md"));
        replace("---\nid: one\n---\nEno");
        assert!(!f.vault.is_current("Area/Records/One.md"));
        // Nothing can vouch for the file now, and its content does.
        replace("---\nid: one\n---\nOne");
        assert!(f.vault.is_current("Area/Records/One.md"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_a_hidden_folder_in_place_of_a_page_ends_the_access() {
        use std::os::unix::fs::symlink;

        // The same files, moved out of the vault behind a link.
        let f = settled();
        let outside = f.root.path().join("outside");
        fs::rename(f.path("Area/Records"), &outside).unwrap();
        symlink(&outside, f.path("Area/Records")).unwrap();
        assert_eq!(f.seen(&connected("area")), ["area", "db"]);
        assert!(!f.seen(&Scope::agent()).contains(&"one"));

        let mut f = settled();
        let outside = f.root.path().join("outside.md");
        fs::rename(f.path("Area/Records/One.md"), &outside).unwrap();
        symlink(&outside, f.path("Area/Records/One.md")).unwrap();
        assert_eq!(f.seen(&connected("area")), ["area", "db", "two"]);

        fs::rename(f.path("Area"), f.path(".Area")).unwrap();
        assert_eq!(f.seen(&connected("area")), ["area"]);
        f.vault.refresh(&[], &[]);
        assert_eq!(f.seen(&connected("area")), ["area"]);
        assert!(!f.seen(&Scope::agent()).contains(&"two"));
    }

    #[test]
    fn a_read_only_page_is_for_the_agent_and_not_given_with_a_connection() {
        let mut f = Fixture::new();
        fs::write(f.path("Area/Records.md"), b"---\nid: db\n---\n\xff\xff").unwrap();
        f.vault.refresh(&[], &[]);
        assert!(f.vault.index().pages["db"].read_only.is_some());
        let view_all = Scope::agent();
        assert!(view_all.view(&f.vault).permits_indexed("one"));
        assert!(view_all.view(&f.vault).permits_indexed("db"));
        assert_eq!(f.seen(&connected("area")), ["area"]);
        assert!(f.seen(&connected("one")).is_empty());
        let unreadable = |scope: &Scope, id: &str| scope.view(&f.vault).unreadable(id);
        assert!(unreadable(&connected("area"), "db") && unreadable(&connected("db"), "db"));
        // Not of a page beyond the grant, nor of one that is hidden for another reason.
        assert!(!unreadable(&connected("one"), "db") && !unreadable(&Scope::default(), "db"));
        assert!(!unreadable(&connected("area"), "one") && !unreadable(&connected("area"), "none"));
        assert!(!unreadable(&view_all, "db"));
    }

    #[test]
    fn no_grant_goes_through_a_missing_parent_or_a_cycle() {
        let mut f = Fixture::new();
        let scope = connected("db");
        assert!(scope.view(&f.vault).permits("one"));
        let parent = |f: &mut Fixture, id: &str, parent: Option<&str>| {
            f.vault
                .index_mut()
                .state
                .pages
                .get_mut(id)
                .unwrap()
                .parent_id = parent.map(str::to_owned);
        };
        parent(&mut f, "area", Some("db"));
        assert!(!scope.view(&f.vault).permits("one"));
        assert!(!scope.view(&f.vault).permits("db"));
        parent(&mut f, "area", Some("gone"));
        assert!(!scope.view(&f.vault).permits("one"));
        assert!(Scope::agent().view(&f.vault).permits("one"));
        parent(&mut f, "area", None);
        assert!(scope.view(&f.vault).permits("one"));
        f.vault
            .index_mut()
            .state
            .pages
            .get_mut("area")
            .unwrap()
            .trashed_at = Some(1.);
        assert!(!scope.view(&f.vault).permits("one"));
        assert!(!Scope::agent().view(&f.vault).permits("one"));
    }

    #[test]
    fn restricted_and_derived_columns_are_only_for_the_agent() {
        let f = Fixture::new();
        let prop = |value| serde_json::from_value::<PropDef>(value).unwrap();
        let plain = prop(json!({"id":"p1","name":"Status","type":"select"}));
        let relation = prop(
            json!({"id":"p2","name":"Project","type":"relation","relation":{"database":"db"}}),
        );
        let refused = [
            prop(json!({"id":"p3","name":"Owner","type":"text"})),
            prop(json!({"id":"_hidden","name":"Note","type":"text"})),
            prop(json!({"id":"p4","name":"Score","type":"formula"})),
            prop(json!({"id":"p5","name":"Total","type":"rollup"})),
            prop(
                json!({"id":"p6","name":"Back","type":"relation","relation":{"database":"db","reverseOf":"p2"}}),
            ),
        ];
        let (agent, workspace, provided) = (Scope::agent(), Scope::workspace(), connected("db"));
        let (agent, workspace, provided) = (
            agent.view(&f.vault),
            workspace.view(&f.vault),
            provided.view(&f.vault),
        );
        for prop in &refused {
            assert!(agent.shows_property(prop), "{}", prop.name);
            assert!(!workspace.shows_property(prop), "{}", prop.name);
            assert!(!provided.shows_property(prop), "{}", prop.name);
        }
        for view in [&agent, &workspace, &provided] {
            assert!(view.shows_property(&plain) && view.shows_field("Region"));
        }
        assert!(workspace.shows_property(&relation) && !provided.shows_property(&relation));
        for name in ["owner", " ACL ", "permission_level", "_private", "id"] {
            assert!(agent.shows_field(name));
            assert!(
                !workspace.shows_field(name) && !provided.shows_field(name),
                "{name}"
            );
        }
    }
}
