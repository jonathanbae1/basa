use crate::{
    model::{PageId, PageMeta, WorkspaceState},
    tree::{compare_siblings, effective_parent},
    vault_paths::{TRASH_DIR, basename, dirname, join_path, safe_file_name},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub file: Option<String>,
    pub folder: String,
}

pub type Layout = BTreeMap<PageId, Placement>;

enum Parent<'a> {
    Root,
    Trash,
    Page(&'a str),
}

impl<'a> Parent<'a> {
    fn of(state: &'a WorkspaceState, page: &'a PageMeta) -> Self {
        if page.trashed_at.is_some() {
            Self::Trash
        } else if let Some(id) = effective_parent(&state.pages, page) {
            Self::Page(id)
        } else {
            Self::Root
        }
    }
}

pub fn page_extension(_page: &PageMeta) -> &'static str {
    ".md"
}

pub fn desired_name(page: &PageMeta) -> String {
    page.daily_date
        .clone()
        .unwrap_or_else(|| safe_file_name(page.display_title(), 120))
}

fn reusable(name: &str, desired: &str) -> bool {
    let name = name.to_lowercase();
    let desired = desired.to_lowercase();
    name == desired
        || name
            .strip_prefix(&desired)
            .and_then(|s| s.strip_prefix(' '))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn place_pages(
    state: &WorkspaceState,
    previous: &Layout,
    folder_only: &BTreeSet<PageId>,
    reserved: &BTreeSet<String>,
) -> Layout {
    let mut roots = Vec::new();
    let mut children = HashMap::<&str, Vec<&PageMeta>>::new();
    for page in state.pages.values() {
        match Parent::of(state, page) {
            Parent::Page(id) => children.entry(id).or_default().push(page),
            Parent::Root | Parent::Trash => roots.push(page),
        }
    }
    let order = |a: &&PageMeta, b: &&PageMeta| compare_siblings(a, b);
    roots.sort_unstable_by(order);
    for siblings in children.values_mut() {
        siblings.sort_unstable_by(order);
    }
    let mut pending: Vec<_> = roots.into_iter().rev().collect();
    let mut result = Layout::new();
    let mut occupied: BTreeSet<_> = reserved.iter().map(|s| s.to_lowercase()).collect();
    while let Some(page) = pending.pop() {
        let dir = match Parent::of(state, page) {
            Parent::Root => "",
            Parent::Trash => TRASH_DIR,
            Parent::Page(id) => result[id].folder.as_str(),
        };
        let desired = desired_name(page);
        let ext = page_extension(page);
        let has_file = !folder_only.contains(&page.id);
        let candidate = |folder: String| {
            let key = folder.to_lowercase();
            if occupied.contains(&key) || (has_file && occupied.contains(&format!("{key}{ext}"))) {
                return None;
            }
            let file = has_file.then(|| format!("{folder}{ext}"));
            Some(Placement { file, folder })
        };
        let old = previous.get(&page.id).filter(|before| {
            dirname(&before.folder) == dir && reusable(basename(&before.folder), &desired)
        });
        let placed = old
            .and_then(|before| candidate(before.folder.clone()))
            .or_else(|| candidate(join_path(&[dir, &desired])))
            .unwrap_or_else(|| {
                (2..)
                    .find_map(|n| candidate(join_path(&[dir, &format!("{desired} {n}")])))
                    .unwrap()
            });
        occupied.insert(placed.folder.to_lowercase());
        if let Some(file) = &placed.file {
            occupied.insert(file.to_lowercase());
        }
        result.insert(page.id.clone(), placed);
        if let Some(siblings) = children.get(page.id.as_str()) {
            pending.extend(siblings.iter().rev().copied());
        }
    }
    result
}

pub fn link_targets(layout: &Layout) -> BTreeMap<PageId, String> {
    let mut frequency = HashMap::new();
    for place in layout.values() {
        *frequency
            .entry(basename(&place.folder).to_lowercase())
            .or_insert(0) += 1;
    }
    layout
        .iter()
        .map(|(id, place)| {
            let name = basename(&place.folder);
            let link = if frequency[&name.to_lowercase()] == 1 {
                name
            } else {
                &place.folder
            };
            (id.clone(), link.to_owned())
        })
        .collect()
}
