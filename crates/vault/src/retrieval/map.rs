//! Where things are in a vault: its pages level by level, and its databases, meetings, open tasks, recent changes and
//! links as lists.
//!
//! An entry names a place and says what kind it is. It quotes nothing and sums nothing up: the text is a passage, the
//! rows are a query. Everything comes from the index as it is; nothing is derived ahead of a call or kept after it.

use std::collections::{HashMap, HashSet};
use std::iter::successors;

use basa_core::doc::walk;
use basa_core::envelope::{LIMITS, parse_page};
use basa_core::links::{LinkOccurrence, backlinks_to, links_in_doc};
use basa_core::load::{decode_href, is_local};
use basa_core::markdown::Resolver;
use basa_core::meetings;
use basa_core::model::{DocNode, PageId, PageKind, PageMeta};
use basa_core::tasks::collect_tasks;
use basa_core::tree::compare_siblings;
use basa_core::vault_paths::{dirname, extension, resolve_relative};
use serde::{Deserialize, Serialize};

use super::budget::{Cut, Fit, Schemas};
use super::error::{Result, RetrievalError};
use super::listing::{Fingerprint, Gap, Listing, PageRequest, Skip, Skipped};
use super::reader::Reader;
use super::source::SourceRef;
use crate::session::PageRef;

#[derive(Debug, Clone)]
pub struct Request {
    /// Where to look. `None` is the top of what the caller may read.
    pub page: Option<PageRef>,
    pub part: Part,
    /// With `Part::Children`: also count what is below each child. It checks every page below them, so a caller asks
    /// for it when it has to choose where to go on.
    pub totals: bool,
    pub paging: PageRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The pages directly below, in the order of the sidebar.
    Children,
    /// Databases at any depth below, by title.
    Databases,
    /// Recorded meetings at any depth below, newest first.
    Meetings,
    /// Pages at any depth below that hold open tasks, those with the most first.
    Tasks,
    /// Pages at any depth below, the last changed first.
    Recent,
    /// The pages that `page` links to, in the order of its text.
    ///
    /// Where a name such as `[[Plan]]` leads depends on every page of the vault. For a caller that was given pages,
    /// links and backlinks therefore take only the references whose own text names the page: by its id, or by the
    /// exact path of its file. The others are left out whether or not there is a page the caller may not see, and
    /// `Gap::Scope`, which every such reply has, stands for them.
    Links,
    /// The pages that link to `page`, by title. The same references count as for `Links`.
    Backlinks,
}

#[derive(Debug, Serialize)]
pub struct Reply {
    /// The page that was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<About>,
    /// The columns of that page, when it is a database.
    #[serde(skip_serializing_if = "Schemas::is_empty")]
    pub schemas: Schemas,
    pub entries: Listing<Entry>,
}

impl Fit for Reply {
    type Item = Entry;

    fn listing(&mut self) -> &mut Listing<Entry> {
        &mut self.entries
    }
}

#[derive(Debug, Serialize)]
pub struct About {
    #[serde(flatten)]
    pub entry: Entry,
    /// The page above, when the caller may read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<SourceRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    #[serde(flatten)]
    pub source: SourceRef,
    pub kind: Kind,
    /// When the file last changed, in milliseconds since 1970. Not for a folder: its time would tell of changes to
    /// pages the caller may not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting: Option<Meeting>,
    /// Open tasks on the page itself, with `Part::Tasks`, `Part::Meetings` and `totals`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_tasks: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<Totals>,
}

impl Cut for Entry {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A folder without a page file.
    Folder,
    #[serde(untagged)]
    Page(PageKind),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Meeting {
    /// When the recording started, in milliseconds since 1970, if the page says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<i64>,
    /// The last clock of the transcript, `m:ss` or `h:mm:ss`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<String>,
}

/// What the caller may read at any depth below a page. They are whole counts only if the listing's `counts_complete`
/// is true.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub pages: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub databases: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub meetings: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub open_tasks: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

pub fn map(reader: &Reader, request: &Request) -> Result<Reply> {
    let part = request.part;
    let target = request
        .page
        .as_ref()
        .map(|page| reader.checked(page))
        .transpose()?;
    let within = target.map(|page| page.id.as_str());
    if request.totals && part != Part::Children {
        return Err(RetrievalError::bad_argument(
            "totals",
            "totals goes with part children",
        ));
    }

    let open_tasks = (request.totals || matches!(part, Part::Meetings | Part::Tasks))
        .then(|| open_tasks(reader));
    let open = |page: &PageMeta| {
        open_tasks
            .as_ref()
            .map(|tasks| tasks.get(&page.id).copied().unwrap_or_default())
    };

    let mut walk = Walk::new(reader);
    let mut places = match (part, target) {
        (Part::Children, _) => walk.children(within),
        (Part::Links, Some(page)) => walk.links(page)?,
        (Part::Backlinks, Some(page)) => walk.backlinks(page),
        (Part::Links | Part::Backlinks, None) => {
            return Err(RetrievalError::bad_argument(
                "page",
                "links and backlinks need a page",
            ));
        }
        _ => walk.below(within),
    };
    let by_title =
        |a: &&PageMeta, b: &&PageMeta| (a.display_title(), &a.id).cmp(&(b.display_title(), &b.id));
    match part {
        Part::Children => places.sort_unstable_by(|a, b| compare_siblings(a, b)),
        Part::Links => {}
        Part::Backlinks => places.sort_unstable_by(by_title),
        Part::Databases => {
            places.retain(|page| page.kind == PageKind::Database);
            places.sort_unstable_by(by_title);
        }
        Part::Meetings => {
            places.retain(|page| is_meeting(reader, page));
            places.sort_by_cached_key(|page| {
                let started = meetings::started_ms(page).unwrap_or(page.updated_at as i64);
                (std::cmp::Reverse(started), &page.id)
            });
        }
        Part::Tasks => {
            places.retain(|page| open(page) > Some(0));
            places.sort_unstable_by(|a, b| open(b).cmp(&open(a)).then_with(|| by_title(a, b)));
        }
        Part::Recent => {
            places.retain(|page| reader.revision(page).is_some());
            places.sort_unstable_by(|a, b| {
                b.updated_at
                    .total_cmp(&a.updated_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
    }

    let mut result = Fingerprint::new(&[
        "map",
        &format!("{part:?}"),
        within.unwrap_or_default(),
        if request.totals { "totals" } else { "" },
    ]);
    for page in &places {
        result.record(&page.id, reader.revision(page).map(|r| &**r), "");
    }
    let window = request.paging.window(places.len(), result)?;
    let places = &places[window.range()];

    let entry = |page: &PageMeta| Entry {
        open_tasks: open(page),
        ..describe(reader, page)
    };
    let mut entries: Vec<_> = places.iter().map(|page| entry(page)).collect();
    if request.totals {
        let totals = walk.totals(places, |page| open(page).unwrap_or_default());
        for (entry, below) in entries.iter_mut().zip(totals) {
            entry.below = Some(below);
        }
    }

    let mut schemas = Schemas::default();
    let page = match target {
        None => None,
        Some(page) => {
            if page.kind == PageKind::Database {
                schemas.add(reader, &PageRef::Id(page.id.clone()))?;
            }
            let parent = walk.above(page).next();
            Some(About {
                entry: entry(page),
                parent: parent
                    .and_then(|parent| walk.admit(&parent.id))
                    .map(|parent| reader.source(parent)),
            })
        }
    };
    let covers = match part {
        Part::Links | Part::Backlinks => None,
        _ => within,
    };
    Ok(Reply {
        page,
        schemas,
        entries: Listing::new(window, entries, walk.gaps(covers)),
    })
}

/// How many open tasks each page of the whole vault holds, by the rules of the Tasks list: none on a page that is
/// archived, a template or hidden from it, itself or through a page above. That a page was hidden is never told.
fn open_tasks(reader: &Reader) -> HashMap<String, usize> {
    let mut open = HashMap::new();
    for task in collect_tasks(reader.unchecked_state()) {
        if !task.checked {
            *open.entry(task.page_id).or_default() += 1;
        }
    }
    open
}

fn is_meeting(reader: &Reader, page: &PageMeta) -> bool {
    page.kind == PageKind::Page && reader.doc(&page.id).is_some_and(meetings::is_meeting)
}

fn describe(reader: &Reader, page: &PageMeta) -> Entry {
    let source = reader.source(page);
    let folder = source.revision.is_none();
    Entry {
        kind: if folder {
            Kind::Folder
        } else {
            Kind::Page(page.kind)
        },
        updated_ms: (!folder).then_some(page.updated_at as i64),
        meeting: is_meeting(reader, page).then(|| Meeting {
            started_ms: meetings::started_ms(page),
            length: reader
                .doc(&page.id)
                .and_then(|doc| meetings::outline(doc).length),
        }),
        open_tasks: None,
        below: None,
        source,
    }
}

/// A walk over the hierarchy as the caller may see it. A page whose parent it may not see stands at the top, and
/// nothing says that there is one. The walk counts what it had to leave out.
pub(super) struct Walk<'r, 'v> {
    reader: &'r Reader<'r, 'v>,
    skipped: Skipped,
}

impl<'r, 'v> Walk<'r, 'v> {
    pub(super) fn new(reader: &'r Reader<'r, 'v>) -> Self {
        Self {
            reader,
            skipped: Skipped::default(),
        }
    }

    /// The pages above `page`, the nearest first, up to the first the caller may not read. Their titles still need
    /// `Reader::check`.
    pub(super) fn above(
        &self,
        page: &'v PageMeta,
    ) -> impl Iterator<Item = &'v PageMeta> + use<'v, 'r> {
        let view = self.reader.view();
        let pages = &self.reader.unchecked_state().pages;
        let parent = move |page: &'v PageMeta| {
            let id = page.parent_id.as_deref().filter(|id| view.permits(id))?;
            pages.get(id)
        };
        successors(parent(page), move |page| parent(page))
    }

    /// Every page at any depth below `within`, or every page there is. In no useful order.
    pub(super) fn below(&mut self, within: Option<&str>) -> Vec<&'v PageMeta> {
        let reader = self.reader;
        reader
            .pages()
            .filter_map(|page| {
                within
                    .is_none_or(|id| self.above(page).any(|above| above.id == id))
                    .then(|| self.admit(&page.id))?
            })
            .collect()
    }

    /// The gaps of a result that covers `container`, or the whole vault.
    pub(super) fn gaps(&self, container: Option<&str>) -> Vec<Gap> {
        self.skipped.gaps(self.reader.scope_gap(container))
    }

    fn admit(&mut self, id: &str) -> Option<&'v PageMeta> {
        self.reader
            .check(id)
            .map_err(|skip: Skip| self.skipped.note(skip))
            .ok()
    }

    fn children(&mut self, of: Option<&str>) -> Vec<&'v PageMeta> {
        let reader = self.reader;
        reader
            .pages()
            .filter_map(|page| {
                let parent = self.above(page).next().map(|parent| parent.id.as_str());
                (parent == of).then(|| self.admit(&page.id))?
            })
            .collect()
    }

    fn links(&mut self, page: &PageMeta) -> Result<Vec<&'v PageMeta>> {
        let links = if self.reader.view().whole_workspace() {
            self.reader.doc(&page.id).map(links_in_doc)
        } else {
            Some(named_links(self.reader, page)?)
        };
        let mut seen = HashSet::from([page.id.clone()]);
        let mut targets = Vec::new();
        for link in links.unwrap_or_default() {
            if !seen.contains(&link.target_id) {
                targets.extend(self.admit(&link.target_id));
                seen.insert(link.target_id);
            }
        }
        Ok(targets)
    }

    /// A page that changed since it was indexed may link to `page` now, so each one there is counts as left out.
    fn backlinks(&mut self, page: &PageMeta) -> Vec<&'v PageMeta> {
        let mut sources = self.below(None);
        if self.reader.view().whole_workspace() {
            let linking: HashSet<_> = backlinks_to(self.reader.unchecked_state(), &page.id)
                .into_iter()
                .map(|link| link.source.id.as_str())
                .collect();
            sources.retain(|source| linking.contains(source.id.as_str()));
            return sources;
        }
        sources.retain(|source| {
            if source.id == page.id || !self.reader.doc(&source.id).is_some_and(may_link) {
                return false;
            }
            // the file changed since `below` checked it
            let links = named_links(self.reader, source)
                .map_err(|_| self.skipped.note(Skip::Stale))
                .unwrap_or_default();
            links.iter().any(|link| link.target_id == page.id)
        });
        sources
    }

    /// What is below each of `places`, none of which is below another.
    fn totals(
        &mut self,
        places: &[&'v PageMeta],
        open_tasks: impl Fn(&PageMeta) -> usize,
    ) -> Vec<Totals> {
        let slots: HashMap<_, _> = places
            .iter()
            .enumerate()
            .map(|(slot, page)| (page.id.as_str(), slot))
            .collect();
        let mut totals = vec![Totals::default(); places.len()];
        let reader = self.reader;
        for page in reader.pages() {
            let slot = self
                .above(page)
                .find_map(|above| slots.get(above.id.as_str()));
            if let Some(&slot) = slot
                && let Some(page) = self.admit(&page.id)
            {
                let below = &mut totals[slot];
                below.pages += 1;
                below.databases += usize::from(page.kind == PageKind::Database);
                below.meetings += usize::from(is_meeting(reader, page));
                below.open_tasks += open_tasks(page);
            }
        }
        totals
    }
}

/// The links of `page` whose own text names their target. The index cannot tell: it keeps where a link leads, not how
/// it was written, so the page is parsed again.
fn named_links(reader: &Reader, page: &PageMeta) -> Result<Vec<LinkOccurrence>> {
    let resolver = Named {
        reader,
        dir: dirname(&page.path),
    };
    // a folder has no text
    if reader.revision(page).is_none() {
        return Ok(Vec::new());
    }
    let bytes = reader.read(&PageRef::Id(page.id.clone()))?.bytes;
    let doc = parse_page(&bytes, &resolver, LIMITS).doc;
    Ok(doc.as_ref().map(links_in_doc).unwrap_or_default())
}

/// Whether the indexed body has any link at all, wherever it leads. Spares parsing the other pages again.
fn may_link(doc: &DocNode) -> bool {
    let mut found = false;
    walk(doc, &mut |node, _| {
        found |=
            node.kind == "pageLink" || node.marks.iter().flatten().any(|mark| mark.kind == "link");
        !found
    });
    found
}

/// Resolves only a reference that spells the exact path of a file the caller may read, at the first place the
/// reference points to. Never asks the index of names, which holds the pages the caller may not read: neither for a
/// bare name, nor for a path without its extension, which a page of another type could also answer to.
struct Named<'a, 'r, 'v> {
    reader: &'a Reader<'r, 'v>,
    dir: &'a str,
}

impl Named<'_, '_, '_> {
    fn at(&self, dir: &str, path: &str) -> Option<PageId> {
        if !matches!(extension(path).as_str(), "md" | "canvas") {
            return None;
        }
        let path = PageRef::Path(resolve_relative(dir, path)?);
        self.reader.page(&path).ok().map(|page| page.id.clone())
    }
}

impl Resolver for Named<'_, '_, '_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        let path = target.trim();
        if !is_local(path) {
            return None;
        }
        let relative = path.starts_with("./") || path.starts_with("../");
        self.at(if relative { self.dir } else { "" }, path)
    }

    fn resolve_link(&self, href: &str) -> Option<PageId> {
        if !is_local(href) {
            return None;
        }
        let path = decode_href(href.split('#').next()?)?;
        // as in the index, a leading slash still starts at the page's folder
        self.at(self.dir, path.trim_start_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::retrieval::access::Scope;
    use crate::session::{OpenOptions, Vault};

    const FILES: &[(&str, &str)] = &[
        (
            "Work.md",
            "---\nid: \"work\"\n---\nSee [[Standup]], [[Secret CANARY]] and [[Standup]] again.\n",
        ),
        (
            "Work/Tracker.md",
            "---\nid: \"tracker\"\nkind: \"database\"\ndatabase: {\"properties\":[{\"id\":\"st\",\"name\":\"Status\",\"type\":\"select\",\"options\":[{\"id\":\"o\",\"name\":\"Open\",\"color\":\"gray\"}]}],\"views\":[]}\n---\n",
        ),
        (
            "Work/Tracker/Row.md",
            "---\nid: \"row\"\nStatus: \"CANARY-option\"\n---\n",
        ),
        (
            "Work/Standup.md",
            "---\nid: \"standup\"\nmeetingStartedMs: 1700000000000\n---\n- [ ] Call back\n- [x] Book\n\n<details>\n<summary>Transcript</summary>\n\n**0:00** Hello.\n\n**1:05** Bye.\n\n</details>\n",
        ),
        (
            "Work/Loose/Note.md",
            "---\nid: \"note\"\n---\n- [ ] One\n- [ ] Two\n\nBack to [[Work]].\n",
        ),
        (
            "Private.md",
            "---\nid: \"private\"\nhideTasks: true\n---\nCANARY top.\n",
        ),
        (
            "Private/Secret CANARY.md",
            "---\nid: \"secret\"\n---\nAbout [[Work]].\n",
        ),
        (
            "Private/Shared.md",
            "---\nid: \"shared\"\n---\n- [ ] Kept out of Tasks\n",
        ),
        (
            ".trash/Gone.md",
            "---\nid: \"gone\"\n---\nCANARY [[Work]]\n- [ ] Trashed\n",
        ),
    ];

    const PARTS: [Part; 7] = [
        Part::Children,
        Part::Databases,
        Part::Meetings,
        Part::Tasks,
        Part::Recent,
        Part::Links,
        Part::Backlinks,
    ];

    fn vault(dir: &TempDir) -> Vault {
        let root = dir.path().join("vault");
        for (path, text) in FILES {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        open(dir)
    }

    fn open(dir: &TempDir) -> Vault {
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&dir.path().join("vault"), options).unwrap()
    }

    fn ask(page: Option<&str>, part: Part) -> Request {
        Request {
            page: page.map(|id| PageRef::Id(id.to_owned())),
            part,
            totals: false,
            paging: PageRequest::new(50, None).unwrap(),
        }
    }

    fn run(vault: &Vault, scope: &Scope, request: &Request) -> Result<Reply> {
        let view = scope.view(vault);
        map(&Reader::new(&view), request)
    }

    fn ids(reply: &Reply) -> Vec<&str> {
        let items = reply.entries.items();
        items.iter().map(|entry| entry.source.id.as_str()).collect()
    }

    #[test]
    fn a_vault_is_walked_level_by_level_and_totals_say_where_things_are() {
        let dir = TempDir::new("map-levels");
        let vault = vault(&dir);
        let scope = Scope::agent();

        let mut top = ask(None, Part::Children);
        assert_eq!(
            ids(&run(&vault, &scope, &top).unwrap()),
            ["private", "work"]
        );
        top.totals = true;
        let reply = serde_json::to_value(run(&vault, &scope, &top).unwrap()).unwrap();
        assert_eq!(reply["entries"]["complete"], true);
        assert_eq!(
            reply["entries"]["items"][1]["below"],
            json!({"pages":5, "databases":1, "meetings":1, "open_tasks":3})
        );
        // Private is hidden from Tasks
        assert_eq!(reply["entries"]["items"][0]["below"], json!({"pages":2}));

        let work = run(&vault, &scope, &ask(Some("work"), Part::Children)).unwrap();
        let shown = serde_json::to_value(&work).unwrap();
        assert_eq!(shown["page"]["id"], "work");
        assert!(shown["page"].get("parent").is_none());
        let items = shown["entries"]["items"].as_array().unwrap();
        let kinds: Vec<_> = items
            .iter()
            .map(|item| {
                (
                    item["title"].as_str().unwrap(),
                    item["kind"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("Loose", "folder"),
                ("Standup", "page"),
                ("Tracker", "database")
            ]
        );
        assert!(items[0].get("updated_ms").is_none());
        assert_eq!(
            items[1]["meeting"],
            json!({"started_ms":1_700_000_000_000_i64, "length":"1:05"})
        );

        let folder = work.entries.items()[0].source.id.clone();
        let loose = run(&vault, &scope, &ask(Some(&folder), Part::Children)).unwrap();
        assert_eq!(ids(&loose), ["note"]);
        assert_eq!(loose.page.unwrap().parent.unwrap().id, "work");
    }

    #[test]
    fn the_lists_find_databases_meetings_tasks_changes_and_links() {
        let dir = TempDir::new("map-lists");
        let vault = vault(&dir);
        let scope = Scope::agent();
        let list = |page, part| {
            let reply = run(&vault, &scope, &ask(page, part)).unwrap();
            assert!(reply.entries.complete());
            ids(&reply).join(" ")
        };

        assert_eq!(list(None, Part::Databases), "tracker");
        assert_eq!(list(None, Part::Meetings), "standup");
        assert_eq!(list(None, Part::Tasks), "note standup");
        assert_eq!(list(Some("tracker"), Part::Tasks), "");
        assert_eq!(list(Some("private"), Part::Tasks), "");
        assert_eq!(list(Some("work"), Part::Links), "standup secret");
        assert_eq!(list(Some("work"), Part::Backlinks), "note secret");
        assert_eq!(list(None, Part::Recent).split(' ').count(), 8);

        for (page, part, totals) in [
            (None, Part::Links, false),
            (None, Part::Backlinks, false),
            (None, Part::Recent, true),
        ] {
            let request = Request {
                totals,
                ..ask(page, part)
            };
            assert_eq!(
                run(&vault, &scope, &request).unwrap_err().reason,
                "bad_argument"
            );
        }
    }

    #[test]
    fn the_last_changed_page_comes_first() {
        let dir = TempDir::new("map-recent");
        drop(vault(&dir));
        for (path, seconds) in [("Work.md", 2_000), ("Work/Standup.md", 3_000)] {
            let time =
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(4_000_000_000 + seconds);
            let file = fs::File::options()
                .write(true)
                .open(dir.path().join("vault").join(path))
                .unwrap();
            file.set_modified(time).unwrap();
        }
        let vault = open(&dir);
        let reply = run(&vault, &Scope::agent(), &ask(None, Part::Recent)).unwrap();
        assert_eq!(ids(&reply)[..2], ["standup", "work"]);
        assert_eq!(reply.entries.items()[0].updated_ms, Some(4_000_003_000_000));
    }

    #[test]
    fn a_caller_that_was_given_pages_learns_nothing_of_the_others() {
        let dir = TempDir::new("map-scope");
        let vault = vault(&dir);
        let mut scope = Scope::default();
        scope.connect("shared");
        scope.open("tracker");
        let mut told = String::new();
        for part in PARTS {
            for page in [None, Some("shared"), Some("tracker")] {
                if page.is_none() && matches!(part, Part::Links | Part::Backlinks) {
                    continue;
                }
                let request = Request {
                    totals: part == Part::Children,
                    ..ask(page, part)
                };
                told += &serde_json::to_string(&run(&vault, &scope, &request).unwrap()).unwrap();
            }
            for page in ["secret", "row", "private", "gone", "work"] {
                let request = ask(Some(page), part);
                assert_eq!(
                    run(&vault, &scope, &request).unwrap_err(),
                    RetrievalError::no_page(page)
                );
            }
        }
        for hidden in ["CANARY", "rivate", "parent", "path", "Work", "Kept out"] {
            assert!(!told.contains(hidden), "{hidden}");
        }
        assert!(told.contains("Status") && told.contains("Open"));

        let top = run(&vault, &scope, &ask(None, Part::Children)).unwrap();
        assert_eq!(ids(&top), ["shared", "tracker"]);
        assert_eq!(top.entries.gaps(), [Gap::Scope]);
        // the page hides its tasks through a page the caller may not see: they are left out, and nothing says so
        let tasks = run(&vault, &scope, &ask(Some("shared"), Part::Tasks)).unwrap();
        assert!(ids(&tasks).is_empty() && tasks.entries.complete());

        let mut work = Scope::default();
        work.connect("work");
        let links = run(&vault, &work, &ask(Some("work"), Part::Links)).unwrap();
        assert!(ids(&links).is_empty());
        assert_eq!(links.entries.gaps(), [Gap::Scope]);
        let backlinks = run(&vault, &work, &ask(Some("work"), Part::Backlinks)).unwrap();
        assert!(ids(&backlinks).is_empty());
        assert_eq!(backlinks.entries.gaps(), [Gap::Scope]);
        assert!(!backlinks.entries.counts_complete());
    }

    #[test]
    fn a_link_never_tells_whether_a_page_the_caller_was_not_given_exists() {
        const GIVEN: &[(&str, &str)] = &[
            (
                "Visits/m1.md",
                "[[m6]] [[Elsewhere]] [[Old name]] [[Visits/m6]] [[m2.md]] [seven](Sub/m7.md)\n\n\
                 [[Visits/m2.md|two]] [three](My%20three.md#part) [four](#/page/m4) [[./Resume.md]]\n\n\
                 [out](https://example.com/m6.md) [out](//Visits/m6.md) [out](//m6.md)\n",
            ),
            ("Visits/m2.md", "[back](m1.md) [[m1]]\n"),
            ("Visits/My three.md", "[[m1]] [[../Visits/m2.md]]\n"),
            ("Visits/m4.md", "[seven](../Sub/m7.md)\n"),
            ("Visits/Resume.md", "[self](Resume.md)\n"),
            ("Visits/m6.md", "Nothing.\n"),
            ("Sub/m7.md", "[[m6]] [[/Visits/m6.md]]\n"),
        ];
        const IDS: [&str; 7] = ["m1", "m2", "m3", "m4", "m5", "m6", "m7"];
        const HIDDEN: &[&str] = &[
            "m1.md",
            "m2.md",
            "m6.md",
            "Elsewhere.md",
            "Old name.md",
            "Visits/m2.canvas",
            "Visits/m6.canvas",
            "Visits/Résumé.md",
            "Visits/Sub/m7.md",
        ];
        let vault = |dir: &TempDir, hidden: &[&str]| {
            let root = dir.path().join("vault");
            let write = |path: &str, text: String| {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, text).unwrap();
                let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
                let file = fs::File::options().write(true).open(&path).unwrap();
                file.set_modified(time).unwrap();
            };
            for ((path, text), id) in GIVEN.iter().zip(IDS) {
                let alias = if id == "m6" {
                    "aliases: [Old name]\n"
                } else {
                    ""
                };
                write(path, format!("---\nid: {id}\n{alias}---\n{text}"));
            }
            for (at, path) in hidden.iter().enumerate() {
                // an id that sorts first, so that it would win a tie
                write(
                    path,
                    format!("---\nid: a{at}\n---\n[[Visits/m2.md]] [[m6]]\n"),
                );
            }
            open(dir)
        };
        let (plain_dir, more_dir) = (TempDir::new("map-links-a"), TempDir::new("map-links-b"));
        let (plain, more) = (vault(&plain_dir, &[]), vault(&more_dir, HIDDEN));
        let mut scope = Scope::default();
        for id in IDS {
            scope.connect(id);
        }

        let mut links = Vec::new();
        let mut backlinks = Vec::new();
        for id in IDS {
            for part in PARTS {
                let request = ask(Some(id), part);
                let reply = run(&plain, &scope, &request).unwrap();
                assert_eq!(
                    serde_json::to_value(&reply).unwrap(),
                    serde_json::to_value(run(&more, &scope, &request).unwrap()).unwrap(),
                    "{id} {part:?}"
                );
                match part {
                    Part::Links => links.extend(ids(&reply).iter().map(|to| format!("{id} {to}"))),
                    Part::Backlinks => {
                        backlinks.extend(ids(&reply).iter().map(|from| format!("{from} {id}")));
                    }
                    _ => continue,
                }
                assert_eq!(reply.entries.gaps(), [Gap::Scope]);
            }
        }
        assert_eq!(
            links,
            [
                "m1 m2", "m1 m3", "m1 m4", "m1 m5", "m2 m1", "m3 m2", "m4 m7", "m7 m6"
            ]
        );
        links.sort();
        backlinks.sort();
        assert_eq!(links, backlinks);

        // a caller that reads every page is told where each name leads, as before
        for scope in [Scope::agent(), Scope::workspace()] {
            let reply = run(&plain, &scope, &ask(Some("m1"), Part::Links)).unwrap();
            assert_eq!(ids(&reply), ["m6", "m2", "m7", "m3", "m4", "m5"]);
            assert!(reply.entries.complete());
        }
    }

    #[test]
    fn a_page_that_changed_is_a_gap_where_it_was_looked_at() {
        let dir = TempDir::new("map-stale");
        let vault = vault(&dir);
        let scope = Scope::agent();
        fs::write(
            dir.path().join("vault/Work/Loose/Note.md"),
            "Now other text.\n",
        )
        .unwrap();

        let stale = [Gap::Stale { records: 1 }];
        for part in [Part::Databases, Part::Meetings, Part::Tasks, Part::Recent] {
            let reply = run(&vault, &scope, &ask(None, part)).unwrap();
            assert_eq!(reply.entries.gaps(), stale, "{part:?}");
            assert!(!ids(&reply).contains(&"note"));
        }
        let backlinks = run(&vault, &scope, &ask(Some("work"), Part::Backlinks)).unwrap();
        assert_eq!(
            (ids(&backlinks), backlinks.entries.gaps()),
            (vec!["secret"], &stale[..])
        );

        // the level itself is whole; what is below it is not
        let mut top = ask(None, Part::Children);
        assert!(run(&vault, &scope, &top).unwrap().entries.complete());
        top.totals = true;
        let totals = run(&vault, &scope, &top).unwrap();
        assert!(!totals.entries.counts_complete());
        assert_eq!(totals.entries.items()[1].below.unwrap().open_tasks, 1);

        let error = run(&vault, &scope, &ask(Some("note"), Part::Children)).unwrap_err();
        assert_eq!(error.reason, "page_changed");
    }

    #[test]
    fn a_page_that_cannot_be_read_is_a_gap_only_inside_the_grant() {
        let dir = TempDir::new("map-broken");
        drop(vault(&dir));
        fs::write(
            dir.path().join("vault/Work/Tracker/Broken.md"),
            "---\nid: [\n---\nText.\n",
        )
        .unwrap();
        let vault = open(&dir);
        let mut granted = Scope::default();
        granted.connect("tracker");
        let mut other = Scope::default();
        other.connect("shared");

        let unreadable = Gap::Unreadable { records: 1 };
        for (scope, page, gaps) in [
            (&Scope::agent(), Some("tracker"), vec![unreadable]),
            (&granted, Some("tracker"), vec![unreadable]),
            (&granted, None, vec![Gap::Scope, unreadable]),
            (&other, None, vec![Gap::Scope]),
        ] {
            let reply = run(&vault, scope, &ask(page, Part::Recent)).unwrap();
            assert_eq!(reply.entries.gaps(), gaps);
        }
        let rows = run(&vault, &granted, &ask(Some("tracker"), Part::Children)).unwrap();
        assert_eq!(
            (ids(&rows), rows.entries.gaps()),
            (vec!["row"], &[unreadable][..])
        );
        let mut top = ask(None, Part::Children);
        top.totals = true;
        let top = run(&vault, &granted, &top).unwrap();
        assert_eq!(top.entries.items()[0].below.unwrap().pages, 1);
        assert_eq!(top.entries.gaps(), [Gap::Scope, unreadable]);
    }

    #[test]
    fn a_cursor_visits_each_entry_once_and_ends_with_its_result() {
        let dir = TempDir::new("map-cursor");
        let vault = vault(&dir);
        let scope = Scope::agent();
        let page = |scope: &Scope, vault: &Vault, cursor: Option<&str>| {
            let request = Request {
                paging: PageRequest::new(3, cursor).unwrap(),
                ..ask(None, Part::Recent)
            };
            run(vault, scope, &request)
        };

        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let reply = page(&scope, &vault, cursor.as_deref()).unwrap();
            assert_eq!(reply.entries.total(), 8);
            seen.extend(ids(&reply).into_iter().map(str::to_owned));
            cursor = reply.entries.next_cursor();
            if cursor.is_none() {
                break;
            }
        }
        let whole = run(&vault, &scope, &ask(None, Part::Recent)).unwrap();
        assert_eq!(seen, ids(&whole));

        let cursor = page(&scope, &vault, None).unwrap().entries.next_cursor();
        let mut fewer = Scope::default();
        fewer.connect("work");
        let error = page(&fewer, &vault, cursor.as_deref()).unwrap_err();
        assert_eq!(error.reason, "cursor_stale");
        fs::remove_file(dir.path().join("vault/Private/Shared.md")).unwrap();
        let error = page(&scope, &vault, cursor.as_deref()).unwrap_err();
        assert_eq!(error.reason, "cursor_stale");
    }

    #[test]
    fn a_reply_leaves_out_what_a_page_does_not_have() {
        let dir = TempDir::new("map-shape");
        let vault = vault(&dir);
        let reply = run(&vault, &Scope::agent(), &ask(Some("row"), Part::Children)).unwrap();
        let shown = serde_json::to_value(reply).unwrap();
        let keys: Vec<_> = shown["page"].as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "id",
                "title",
                "path",
                "revision",
                "kind",
                "updated_ms",
                "parent"
            ]
        );
        assert_eq!(shown["entries"]["items"], Value::Array(Vec::new()));
        assert!(shown.get("schemas").is_none());
    }
}
