//! Relation links: the rule that turns the `[[link]]` text of a relation
//! cell into a page id, and the lookups built on it. Display, reverse lookup, rollups, filters,
//! the door and the importer all go through here; reverse lookup and rollups compare the resolved
//! ids, never link text.
//!
//! A relation that names its database (`relation.database`) resolves against that database's live
//! rows only: an exact vault path (without `.md`, ignoring case) first, then a title that exactly one
//! of those rows has, ignoring case and accents as `search.rs` does. Two rows with that title make
//! the link ambiguous, and an ambiguous link is never matched. A relation without a database
//! resolves as a link in the body does (`search::resolve_link_target`).

use crate::database::rows_of;
use crate::model::{PageId, PageMeta, PropDef, PropValue, WorkspaceState};
use crate::search::{fold_text, resolve_link_target};
use crate::tree::is_effectively_trashed;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// What a link resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Page(PageId),
    /// Two or more candidates fit; the link is shown broken and matches nothing.
    Ambiguous,
    /// No candidate fits.
    Missing,
}

impl Resolved {
    pub fn page(&self) -> Option<&str> {
        match self {
            Resolved::Page(id) => Some(id),
            _ => None,
        }
    }
}

/// The target text of a link as written: without `[[`, `]]`, an alias, or a `.md` / `.canvas`
/// extension, trimmed.
pub fn clean_target(link: &str) -> String {
    let t = link.trim();
    let t = t.strip_prefix("[[").unwrap_or(t);
    let t = t.strip_suffix("]]").unwrap_or(t);
    let t = t.split('|').next().unwrap_or("").trim();
    for extension in [".md", ".canvas"] {
        if t.len() >= extension.len()
            && t.is_char_boundary(t.len() - extension.len())
            && t[t.len() - extension.len()..].eq_ignore_ascii_case(extension)
        {
            return t[..t.len() - extension.len()].trim().to_string();
        }
    }
    t.to_string()
}

/// The link texts a cell holds, in order.
pub fn links_of(value: &PropValue) -> Vec<&str> {
    match value {
        PropValue::List(items) => items.iter().map(String::as_str).collect(),
        PropValue::Text(text) if !text.is_empty() => vec![text.as_str()],
        _ => Vec::new(),
    }
}

/// The vault path of a page without its `.md`.
fn path_without_extension(page: &PageMeta) -> &str {
    let path = page.path.as_str();
    if path.len() >= 3
        && path.is_char_boundary(path.len() - 3)
        && path[path.len() - 3..].eq_ignore_ascii_case(".md")
    {
        &path[..path.len() - 3]
    } else {
        path
    }
}

/// The live rows of one database, by path and by title.
#[derive(Default)]
struct Candidates {
    /// Lowercased path without `.md`, to the exact path and the page id.
    by_path: HashMap<String, Vec<(String, PageId)>>,
    /// Folded title to page ids.
    by_title: HashMap<String, Vec<PageId>>,
}

impl Candidates {
    fn of(state: &WorkspaceState, database_id: &str) -> Candidates {
        let mut found = Candidates::default();
        for row in rows_of(state, database_id) {
            if is_effectively_trashed(&state.pages, &row.id) {
                continue;
            }
            let path = path_without_extension(row);
            if !path.is_empty() {
                found
                    .by_path
                    .entry(path.to_lowercase())
                    .or_default()
                    .push((path.to_string(), row.id.clone()));
            }
            found
                .by_title
                .entry(fold_text(row.display_title()))
                .or_default()
                .push(row.id.clone());
        }
        found
    }

    fn resolve(&self, clean: &str) -> Resolved {
        if clean.is_empty() {
            return Resolved::Missing;
        }
        if let Some(paths) = self.by_path.get(&clean.to_lowercase()) {
            if paths.len() == 1 {
                return Resolved::Page(paths[0].1.clone());
            }
            let mut exact = paths.iter().filter(|(path, _)| path == clean);
            return match (exact.next(), exact.next()) {
                (Some((_, id)), None) => Resolved::Page(id.clone()),
                _ => Resolved::Ambiguous,
            };
        }
        let by_title = |title: &str| match self.by_title.get(&fold_text(title.trim())) {
            Some(ids) if ids.len() == 1 => Some(Resolved::Page(ids[0].clone())),
            Some(_) => Some(Resolved::Ambiguous),
            None => None,
        };
        if let Some(found) = by_title(clean) {
            return found;
        }
        match clean.rsplit_once('/') {
            Some((_, last)) => by_title(last).unwrap_or(Resolved::Missing),
            None => Resolved::Missing,
        }
    }
}

/// `link`, the text of one link of the relation property `prop`, resolved by the rule above.
/// `prop.relation.database` names the database; without it the body-link rule applies.
pub fn resolve(state: &WorkspaceState, prop: &PropDef, link: &str) -> Resolved {
    let clean = clean_target(link);
    match database_of(prop) {
        Some(database) => Candidates::of(state, database).resolve(&clean),
        None => resolve_global(state, &clean),
    }
}

fn database_of(prop: &PropDef) -> Option<&str> {
    prop.relation
        .as_ref()
        .and_then(|r| r.database.as_deref())
        .filter(|d| !d.is_empty())
}

fn resolve_global(state: &WorkspaceState, clean: &str) -> Resolved {
    match resolve_link_target(state, clean) {
        Some(id) => Resolved::Page(id),
        None => Resolved::Missing,
    }
}

/// The link text a picker stores for `row_id` in the relation property `prop` (the text inside
/// `[[ ]]`): the row's title when that resolves to this row alone, else its vault path without
/// `.md` (`Database/Row`), which is unique. `None` when the row is not a page of the state.
/// `resolve(state, prop, &link_target(..))` always gives this row, except when no path is known.
pub fn link_target(state: &WorkspaceState, prop: &PropDef, row_id: &str) -> Option<String> {
    Resolver::new(state).link_target(prop, row_id)
}

/// [`link_target`] as the link is written in a file: `[[Database/Row]]`.
pub fn link_for(state: &WorkspaceState, prop: &PropDef, row_id: &str) -> String {
    match link_target(state, prop, row_id) {
        Some(target) => format!("[[{target}]]"),
        None => String::new(),
    }
}

/// For one relation property: each row of the target database, with the rows that link to it.
type ReverseLinks = HashMap<PageId, Vec<PageId>>;

/// Resolution with the candidate sets of each database built once, for many links.
pub struct Resolver<'a> {
    state: &'a WorkspaceState,
    candidates: RefCell<HashMap<String, Rc<Candidates>>>,
    global: RefCell<HashMap<String, Resolved>>,
    reverse: RefCell<HashMap<(String, String), Rc<ReverseLinks>>>,
}

impl<'a> Resolver<'a> {
    pub fn new(state: &'a WorkspaceState) -> Self {
        Resolver {
            state,
            candidates: RefCell::new(HashMap::new()),
            global: RefCell::new(HashMap::new()),
            reverse: RefCell::new(HashMap::new()),
        }
    }

    pub fn state(&self) -> &'a WorkspaceState {
        self.state
    }

    /// Same as [`resolve`].
    pub fn resolve(&self, prop: &PropDef, link: &str) -> Resolved {
        let clean = clean_target(link);
        if let Some(database) = database_of(prop) {
            let found = self.candidates.borrow().get(database).cloned();
            let candidates = found.unwrap_or_else(|| {
                let built = Rc::new(Candidates::of(self.state, database));
                self.candidates
                    .borrow_mut()
                    .insert(database.to_string(), built.clone());
                built
            });
            candidates.resolve(&clean)
        } else {
            if let Some(found) = self.global.borrow().get(&clean) {
                return found.clone();
            }
            let found = resolve_global(self.state, &clean);
            self.global.borrow_mut().insert(clean, found.clone());
            found
        }
    }

    /// Same as [`link_target`].
    pub fn link_target(&self, prop: &PropDef, row_id: &str) -> Option<String> {
        let row = self.state.pages.get(row_id)?;
        let title = row.display_title().to_string();
        if self.resolve(prop, &title) == Resolved::Page(row_id.to_string()) {
            return Some(title);
        }
        let path = path_without_extension(row);
        if !path.is_empty() && self.resolve(prop, path) == Resolved::Page(row_id.to_string()) {
            return Some(path.to_string());
        }
        // no path to name it by: the title is all there is
        Some(title)
    }

    /// The page ids the links of `row`'s forward relation `prop` resolve to, in link order, without
    /// the broken ones and without repeats.
    pub fn targets(&self, row: &PageMeta, prop: &PropDef) -> Vec<PageId> {
        let mut ids: Vec<PageId> = Vec::new();
        if let Some(value) = row.properties.get(&prop.id) {
            for link in links_of(value) {
                if let Resolved::Page(id) = self.resolve(prop, link)
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// The live rows of database `source_database` whose forward property `forward` resolves to
    /// `target_id`, in the source database's row order.
    pub fn reverse(
        &self,
        source_database: &str,
        forward: &PropDef,
        target_id: &str,
    ) -> Vec<PageId> {
        let key = (source_database.to_string(), forward.id.clone());
        let found = self.reverse.borrow().get(&key).cloned();
        let index = found.unwrap_or_else(|| {
            let mut index: HashMap<PageId, Vec<PageId>> = HashMap::new();
            for row in rows_of(self.state, source_database) {
                if is_effectively_trashed(&self.state.pages, &row.id) {
                    continue;
                }
                for target in self.targets(row, forward) {
                    index.entry(target).or_default().push(row.id.clone());
                }
            }
            let built = Rc::new(index);
            self.reverse.borrow_mut().insert(key, built.clone());
            built
        });
        index.get(target_id).cloned().unwrap_or_default()
    }
}

/// The page ids the links of `row`'s forward relation `prop` resolve to (see [`Resolver::targets`]).
pub fn targets(state: &WorkspaceState, row: &PageMeta, prop: &PropDef) -> Vec<PageId> {
    Resolver::new(state).targets(row, prop)
}

/// The rows of database `source_database` whose forward property `forward` resolves to `target_id`.
pub fn reverse_rows(
    state: &WorkspaceState,
    source_database: &str,
    forward: &PropDef,
    target_id: &str,
) -> Vec<PageId> {
    Resolver::new(state).reverse(source_database, forward, target_id)
}
