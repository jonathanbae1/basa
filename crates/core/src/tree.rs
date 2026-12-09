use crate::model::{MAX_TREE_DEPTH, PageId, PageMeta};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet, VecDeque},
};

pub type Pages = BTreeMap<PageId, PageMeta>;

fn run(text: &str) -> (&str, &str) {
    let numeric = text.as_bytes().first().is_some_and(u8::is_ascii_digit);
    let end = text
        .bytes()
        .position(|b| b.is_ascii_digit() != numeric)
        .unwrap_or(text.len());
    text.split_at(end)
}

fn natural(mut a: &str, mut b: &str) -> Ordering {
    while !a.is_empty() && !b.is_empty() {
        let (x, rest_a) = run(a);
        let (y, rest_b) = run(b);
        let order = if x.as_bytes()[0].is_ascii_digit() && y.as_bytes()[0].is_ascii_digit() {
            let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            x.cmp(y)
        };
        if order != Ordering::Equal {
            return order;
        }
        (a, b) = (rest_a, rest_b);
    }
    a.cmp(b)
}

pub fn compare_siblings(a: &PageMeta, b: &PageMeta) -> Ordering {
    let identity = || a.id.cmp(&b.id).then_with(|| a.path.cmp(&b.path));
    match (&a.order_key, &b.order_key) {
        (Some(left), Some(right)) => left.cmp(right).then_with(identity),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => b.daily_date.cmp(&a.daily_date).then_with(|| {
            let (left, right) = (a.display_title(), b.display_title());
            natural(&left.to_lowercase(), &right.to_lowercase())
                .then_with(|| left.cmp(right))
                .then_with(identity)
        }),
    }
}

pub fn effective_parent<'a>(pages: &'a Pages, page: &'a PageMeta) -> Option<&'a PageId> {
    page.parent_id.as_ref().filter(|id| pages.contains_key(*id))
}

pub fn group_by_parent(
    pages: &Pages,
    include_trashed: bool,
) -> BTreeMap<Option<PageId>, Vec<&PageMeta>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for page in pages
        .values()
        .filter(|p| include_trashed || p.trashed_at.is_none())
    {
        groups
            .entry(effective_parent(pages, page).cloned())
            .or_default()
            .push(page);
    }
    for group in groups.values_mut() {
        group.sort_unstable_by(|a, b| compare_siblings(a, b));
    }
    groups
}

pub fn children_of<'a>(
    pages: &'a Pages,
    parent_id: Option<&str>,
    include_trashed: bool,
) -> Vec<&'a PageMeta> {
    let mut children: Vec<_> = pages
        .values()
        .filter(|p| {
            (include_trashed || p.trashed_at.is_none())
                && effective_parent(pages, p).map(String::as_str) == parent_id
        })
        .collect();
    children.sort_unstable_by(|a, b| compare_siblings(a, b));
    children
}

pub(crate) fn ancestry<'a>(pages: &'a Pages, id: &str) -> impl Iterator<Item = &'a PageMeta> {
    let mut seen = HashSet::new();
    let mut next = pages.get(id);
    std::iter::from_fn(move || {
        let page = next?;
        if !seen.insert(page.id.as_str()) {
            return None;
        }
        next = page.parent_id.as_ref().and_then(|parent| pages.get(parent));
        Some(page)
    })
}

pub fn ancestors_of<'a>(pages: &'a Pages, id: &str) -> Vec<&'a PageMeta> {
    ancestry(pages, id).skip(1).collect()
}

pub fn descendants_of<'a>(pages: &'a Pages, id: &str) -> Vec<&'a PageMeta> {
    if !pages.contains_key(id) {
        return Vec::new();
    }
    let children = group_by_parent(pages, true);
    let mut seen = HashSet::from([id]);
    let mut queue = VecDeque::from([id]);
    let mut found = Vec::new();
    while let Some(parent) = queue.pop_front() {
        if let Some(group) = children.get(&Some(parent.to_owned())) {
            for &page in group {
                if seen.insert(page.id.as_str()) {
                    found.push(page);
                    queue.push_back(&page.id);
                }
            }
        }
    }
    found
}

pub fn is_descendant_of(pages: &Pages, id: &str, ancestor_id: &str) -> bool {
    ancestry(pages, id).skip(1).any(|p| p.id == ancestor_id)
}

pub fn is_effectively_trashed(pages: &Pages, id: &str) -> bool {
    !pages.contains_key(id) || ancestry(pages, id).any(|p| p.trashed_at.is_some())
}

pub fn compare_by_path(a: &PageMeta, b: &PageMeta) -> Ordering {
    a.path.cmp(&b.path).then_with(|| a.id.cmp(&b.id))
}

fn visible(pages: &Pages, active: bool) -> Vec<&PageMeta> {
    let mut result: Vec<_> = pages
        .values()
        .filter(|p| {
            !ancestry(pages, &p.id)
                .any(|a| a.trashed_at.is_some() || (active && a.archived_at.is_some()))
        })
        .collect();
    result.sort_unstable_by(|a, b| compare_by_path(a, b));
    result
}

pub fn live_pages(pages: &Pages) -> Vec<&PageMeta> {
    visible(pages, false)
}

pub fn active_pages(pages: &Pages) -> Vec<&PageMeta> {
    visible(pages, true)
}

fn newest(
    pages: &Pages,
    timestamp: impl Fn(&PageMeta) -> Option<f64>,
    live: bool,
) -> Vec<&PageMeta> {
    let mut found: Vec<_> = pages
        .values()
        .filter_map(|p| {
            let time = timestamp(p)?;
            (!live || !is_effectively_trashed(pages, &p.id)).then_some((time, p))
        })
        .collect();
    found.sort_by(|(left, _), (right, _)| right.total_cmp(left));
    found.into_iter().map(|(_, page)| page).collect()
}

pub fn trashed_pages(pages: &Pages) -> Vec<&PageMeta> {
    newest(pages, |p| p.trashed_at, false)
}

pub fn archived_pages(pages: &Pages) -> Vec<&PageMeta> {
    newest(pages, |p| p.archived_at, true)
}

pub fn flatten_tree(pages: &Pages) -> Vec<(&PageMeta, usize)> {
    let children = group_by_parent(pages, false);
    let mut stack: Vec<_> = children
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .map(|p| (*p, 0))
        .collect();
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    while let Some((page, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || !seen.insert(&page.id) {
            continue;
        }
        result.push((page, depth));
        if let Some(group) = children.get(&Some(page.id.clone())) {
            stack.extend(group.iter().rev().map(|p| (*p, depth + 1)));
        }
    }
    result
}
