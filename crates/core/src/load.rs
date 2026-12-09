//! Turn a scan into the vault's in-memory index without changing disk state.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    daily::{date_key, parse_date_key},
    envelope::{self, LIMITS, Page, Span, SpanKind},
    ids::{Claimant, choose_keeper, unused_id},
    layout::{Layout, Placement},
    legacy_layout::{self, Registry},
    markdown::{FileRef, Resolver},
    model::{PageId, PageKind, PageMeta, WorkspaceState},
    order_key::{is_valid_key, spread},
    page_file::{ReadPage, implied_title, read_page_text, take_properties},
    report::{ReadOnlyReason, Report},
    search::fold_text,
    tree::compare_siblings,
    vault_paths::{self as paths, ATTACHMENTS_DIR, TRASH_DIR, basename, dirname, strip_extension},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedFile {
    pub path: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub birthtime_ms: i64,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedFolder {
    pub path: String,
    pub mtime_ms: i64,
    pub empty: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VaultScan {
    pub files: Vec<ScannedFile>,
    pub folders: Vec<ScannedFolder>,
    /// The bytes of an older vault's registry (`legacy_layout`), whatever they hold.
    pub legacy_registry: Option<Vec<u8>>,
    pub reports: Vec<Report>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "legacy_layout::StoredPathIndex")]
pub struct PathIndex {
    pub ids: BTreeMap<String, PageId>,
    #[serde(default)]
    pub file_ids: BTreeMap<String, PageId>,
    #[serde(default)]
    pub replaces: BTreeMap<String, String>,
    pub order_keys: BTreeMap<String, String>,
    /// The older layout's registry was imported; it is not read again.
    pub legacy_registry_imported: bool,
}

#[derive(Default)]
pub struct Loaded {
    pub state: WorkspaceState,
    pub pages: BTreeMap<PageId, Page>,
    pub layout: Layout,
    pub folder_only: BTreeSet<PageId>,
    pub reserved: BTreeSet<String>,
    pub path_index: PathIndex,
    pub reports: Vec<Report>,
    pub links: LinkIndex,
}

struct Candidate<'a> {
    path: &'a str,
    file: Option<&'a ScannedFile>,
    modified: i64,
    metadata: Option<ReadPage>,
}

impl<'a> Candidate<'a> {
    fn stem(&self) -> &'a str {
        self.file.map_or(self.path, |_| strip_extension(self.path))
    }

    fn disk_id(&self) -> Option<&str> {
        self.metadata.as_ref()?.id.as_deref()
    }

    fn token(&self) -> Option<String> {
        let value = self.metadata.as_ref()?.data.get("id")?;
        Some(
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned),
        )
    }

    fn is_note(&self) -> bool {
        self.file.is_some() && paths::is_page_file(self.path)
    }
}

fn discover<'a>(
    scan: &'a VaultScan,
    reserved: &mut BTreeSet<String>,
) -> BTreeMap<&'a str, Candidate<'a>> {
    let folders: BTreeMap<_, _> = scan.folders.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut pages = BTreeMap::new();
    let mut stems = BTreeSet::new();
    let mut parents = BTreeSet::new();
    for file in &scan.files {
        let path = file.path.as_str();
        let ext = paths::extension(path);
        if paths::is_hidden_path(path)
            || path.contains(legacy_layout::TEMP_MARKER)
            || !(paths::is_page_file(path) || ext == "canvas")
        {
            reserved.insert(path.to_lowercase());
            continue;
        }
        // A page over MAX_PAGE_BYTES keeps its frontmatter, and so its id (LIM-1).
        let metadata = file
            .bytes
            .as_deref()
            .filter(|_| ext == "md")
            .and_then(|bytes| {
                let range = crate::frontmatter::split_frontmatter_bytes(bytes)?;
                Some(read_page_text(&String::from_utf8_lossy(&bytes[range])))
            });
        let page = Candidate {
            path,
            file: Some(file),
            modified: file.mtime_ms,
            metadata,
        };
        stems.insert(page.stem().to_lowercase());
        pages.insert(path, page);
        let mut dir = dirname(path);
        while !dir.is_empty() && dir != TRASH_DIR && parents.insert(dir) {
            dir = dirname(dir);
        }
    }
    for (path, folder) in &folders {
        if folder.empty
            && *path != TRASH_DIR
            && !path.eq_ignore_ascii_case(ATTACHMENTS_DIR)
            && !paths::is_hidden_path(path)
        {
            parents.insert(path);
        }
    }
    for path in parents {
        if stems.contains(&path.to_lowercase()) {
            continue;
        }
        pages.entry(path).or_insert(Candidate {
            path,
            file: None,
            modified: folders.get(path).map_or(0, |f| f.mtime_ms),
            metadata: None,
        });
    }
    for path in folders.keys() {
        if !pages.contains_key(path) && !stems.contains(&path.to_lowercase()) {
            reserved.insert(path.to_lowercase());
        }
    }
    pages
}

fn other(code: &str, message: String) -> Report {
    Report::Other {
        code: code.into(),
        message,
    }
}

fn skipped(path: &str, cause: impl Into<String>) -> Report {
    Report::NotImported {
        entry: path.into(),
        cause: cause.into(),
    }
}

fn assign_ids(
    candidates: &BTreeMap<&str, Candidate<'_>>,
    previous: &PathIndex,
    registry: Option<&Registry>,
    index: &mut PathIndex,
    reports: &mut Vec<Report>,
    mint: &mut dyn FnMut() -> PageId,
) {
    let mut claims: BTreeMap<&str, Vec<Claimant<'_>>> = BTreeMap::new();
    for (&path, candidate) in candidates {
        if let Some(id) = candidate.disk_id().filter(|id| {
            !(previous.ids.contains_key(path)
                && previous.replaces.get(path).is_some_and(|old| old == id))
        }) {
            claims.entry(id).or_default().push(Claimant {
                path,
                mtime_ms: candidate.modified,
            });
        }
    }
    let keepers: BTreeMap<_, _> = claims
        .into_iter()
        .map(|(id, claimants)| {
            let i = choose_keeper(&claimants, &|c| {
                previous
                    .file_ids
                    .get(c.path)
                    .is_some_and(|prior| prior == id)
            });
            (id, claimants[i].path)
        })
        .collect();
    let mut taken: BTreeSet<String> = keepers.keys().map(|id| (*id).to_owned()).collect();
    let mut legacy = BTreeMap::new();
    if let Some(registry) = registry {
        let mut seen = BTreeSet::new();
        for (path, id) in registry.ids() {
            match id {
                None => reports.push(skipped(path, "its id is missing or not a valid id")),
                Some(id) if !seen.insert(id) => {
                    reports.push(skipped(path, "its id repeats an earlier entry's"));
                }
                Some(_) if !candidates.contains_key(path) => {
                    reports.push(skipped(path, "no page has this path"));
                }
                Some(id) => {
                    legacy.insert(path, id);
                }
            }
        }
    }
    let known: BTreeSet<&str> = candidates
        .keys()
        .filter_map(|path| previous.ids.get(*path).map(String::as_str))
        .chain(legacy.values().copied())
        .collect();
    for (&path, page) in candidates {
        let disk_id = page.disk_id();
        if let Some(id) = disk_id.filter(|id| keepers.get(id) == Some(&path)) {
            index.file_ids.insert(path.into(), id.into());
            continue;
        }
        let token = page.token();
        if let Some(token) = token {
            index.replaces.insert(path.into(), token);
        }
        let prior = previous.ids.get(path).map(String::as_str);
        let id = match (prior, legacy.get(path).copied()) {
            (Some(id), _) if taken.insert(id.to_owned()) => Some(id.to_owned()),
            (Some(id), _) => {
                reports.push(other(
                    "id_collision",
                    format!("{path}: the id `{id}` is already in use; the page gets a new id"),
                ));
                None
            }
            (_, Some(id)) if taken.insert(id.to_owned()) => Some(id.to_owned()),
            (_, Some(id)) => {
                reports.push(skipped(
                    path,
                    format!("its id `{id}` is claimed by a page file; the page gets a new id"),
                ));
                None
            }
            _ => None,
        };
        let id = id.unwrap_or_else(|| {
            let id = unused_id(mint, &|i| taken.contains(i) || known.contains(i));
            taken.insert(id.clone());
            id
        });
        if let Some((old, kept)) = disk_id.and_then(|old| Some((old, *keepers.get(old)?)))
            && !(prior == Some(id.as_str())
                && previous
                    .replaces
                    .get(path)
                    .is_some_and(|token| token == old))
        {
            reports.push(Report::DuplicateId {
                id: old.into(),
                kept: kept.into(),
                reassigned: path.into(),
                new_id: id.clone(),
            });
        }
        index.ids.insert(path.into(), id);
    }
}

pub fn is_valid_date(day: &str) -> bool {
    // The display parser deliberately normalizes out-of-range components; require a round trip.
    parse_date_key(day).is_some_and(|date| date_key(date) == day)
}

pub fn load(scan: &VaultScan, previous: &PathIndex, new_id: &mut dyn FnMut() -> PageId) -> Loaded {
    let mut loaded = Loaded {
        reports: scan.reports.clone(),
        ..Loaded::default()
    };
    let candidates = discover(scan, &mut loaded.reserved);
    for (&path, candidate) in &candidates {
        if let Some(meta) = &candidate.metadata {
            loaded
                .reports
                .extend(meta.reports.iter().filter_map(|item| {
                    let Report::Other { code, message } = item else {
                        return None;
                    };
                    Some(other(code, format!("{path}: {message}")))
                }));
        }
    }
    let registry = match &scan.legacy_registry {
        Some(bytes) if !previous.legacy_registry_imported => {
            Registry::parse(bytes, &mut loaded.reports)
        }
        _ => None,
    };
    loaded.path_index.legacy_registry_imported =
        previous.legacy_registry_imported || registry.is_some();
    assign_ids(
        &candidates,
        previous,
        registry.as_ref(),
        &mut loaded.path_index,
        &mut loaded.reports,
        new_id,
    );

    let id_at = |path: &str| {
        loaded
            .path_index
            .file_ids
            .get(path)
            .or_else(|| loaded.path_index.ids.get(path))
            .expect("each candidate has an id")
    };
    let mut parent_by_stem = BTreeMap::new();
    for c in candidates.values() {
        let key = c.stem().to_lowercase();
        let priority = !c.is_note();
        let option = parent_by_stem.entry(key).or_insert((priority, c.path));
        if !priority && option.0 {
            *option = (priority, c.path);
        }
    }
    let mut pending_keys = BTreeMap::new();
    let mut by_parent: BTreeMap<Option<PageId>, Vec<PageId>> = BTreeMap::new();
    for (&path, candidate) in &candidates {
        let base = basename(candidate.stem());
        let dir = dirname(path);
        let actual_id = id_at(path);
        let parent_id = parent_by_stem
            .get(&dir.to_lowercase())
            .map(|(_, parent)| id_at(parent).clone());
        let mut page = PageMeta::new(actual_id.clone(), parent_id, path.into());
        page.title = base.into();
        page.updated_at = candidate.modified as f64;
        page.created_at = candidate
            .file
            .map(|f| f.birthtime_ms)
            .filter(|&b| b > 0)
            .map_or(page.updated_at, |b| b as f64);
        page.trashed_at = (dir == TRASH_DIR).then_some(page.updated_at);
        if let Some(meta) = &candidate.metadata {
            meta.apply_to(&mut page, base);
        }
        if candidate.file.is_some() && !candidate.is_note() {
            page.kind = PageKind::Canvas;
        }
        page.id.clone_from(actual_id);
        page.id_stored = loaded.path_index.file_ids.contains_key(path);
        if page.order_key.is_none()
            && let Some(key) = previous
                .order_keys
                .get(path)
                .filter(|key| is_valid_key(key))
        {
            page.order_key = Some(key.clone());
            pending_keys.insert(path.into(), key.clone());
        }
        if candidate.file.is_none() {
            loaded.folder_only.insert(actual_id.clone());
        }
        loaded.layout.insert(
            actual_id.clone(),
            Placement {
                file: candidate.file.map(|_| path.into()),
                folder: candidate.stem().into(),
            },
        );
        by_parent
            .entry(page.parent_id.clone())
            .or_default()
            .push(actual_id.clone());
        loaded.state.pages.insert(actual_id.clone(), page);
    }
    loaded.path_index.order_keys = pending_keys;
    let journal = loaded
        .state
        .pages
        .values()
        .filter(|p| p.kind == PageKind::Journal && p.parent_id.is_none() && p.trashed_at.is_none())
        .min_by(|a, b| compare_siblings(a, b))
        .map(|p| p.id.clone());
    if let Some(id) = journal
        && let Some(children) = by_parent.get(&Some(id))
    {
        for child in children {
            let page = loaded.state.pages.get_mut(child).unwrap();
            let c = &candidates[page.path.as_str()];
            let base = basename(c.stem());
            if c.is_note() && is_valid_date(base) {
                page.daily_date = Some(base.into());
                if c.metadata.as_ref().is_none_or(|m| m.title.is_none()) {
                    page.title = implied_title(base, Some(base));
                }
            }
        }
    }
    if let Some(registry) = registry {
        for path in registry.ordered_paths() {
            if !candidates.contains_key(path) {
                loaded.reports.push(skipped(path, "no page has this path"));
            }
        }
        for siblings in by_parent.values() {
            let pages = &loaded.state.pages;
            if siblings.iter().any(|id| {
                candidates[pages[id].path.as_str()]
                    .metadata
                    .as_ref()
                    .is_some_and(|m| m.order_key.is_some())
                    && !paths::is_in_trash(&pages[id].path)
            }) {
                continue;
            }
            let mut members: Vec<_> = siblings
                .iter()
                .filter_map(|id| {
                    let p = &pages[id];
                    if p.daily_date.is_some() || paths::is_in_trash(&p.path) {
                        return None;
                    }
                    Some((id, registry.order(&p.path)?))
                })
                .collect();
            members.sort_by(|(a, x), (b, y)| {
                x.total_cmp(y)
                    .then_with(|| compare_siblings(&pages[*a], &pages[*b]))
            });
            let keys = spread(members.len());
            for ((id, _), key) in members.into_iter().zip(keys) {
                let page = loaded.state.pages.get_mut(id).unwrap();
                loaded
                    .path_index
                    .order_keys
                    .insert(page.path.clone(), key.clone());
                page.order_key = Some(key);
            }
        }
    }
    for siblings in by_parent.values_mut() {
        siblings.sort_by(|a, b| compare_siblings(&loaded.state.pages[a], &loaded.state.pages[b]));
        for (rank, id) in siblings.iter().enumerate() {
            loaded.state.pages.get_mut(id).unwrap().order = rank as f64;
        }
    }
    for &path in candidates.keys() {
        let id = loaded
            .path_index
            .file_ids
            .get(path)
            .unwrap_or_else(|| &loaded.path_index.ids[path])
            .clone();
        let parent = loaded.state.pages[&id].parent_id.clone();
        if let Some(parent) = parent
            && let Some(mut database) = loaded
                .state
                .pages
                .get_mut(&parent)
                .and_then(|p| p.database.take())
        {
            let row = loaded.state.pages.get_mut(&id).unwrap();
            take_properties(&mut database, &mut row.extra, &mut row.properties, new_id);
            loaded.state.pages.get_mut(&parent).unwrap().database = Some(database);
        }
    }
    loaded.links = LinkIndex::collect(&loaded, &candidates, scan);
    for (&path, candidate) in &candidates {
        if !candidate.is_note() {
            continue;
        }
        let file = candidate.file.unwrap();
        let page = if let Some(bytes) = &file.bytes {
            envelope::parse_page(bytes, &IndexResolver::new(&loaded, dirname(path)), LIMITS)
        } else {
            let unread = Span {
                range: 0..usize::try_from(file.size).unwrap_or(usize::MAX),
                kind: SpanKind::Opaque,
            };
            Page {
                read_only: Some(ReadOnlyReason::OverLimit),
                groups: vec![],
                spans: vec![unread],
                frontmatter: None,
                doc: None,
            }
        };
        let id = loaded
            .path_index
            .file_ids
            .get(path)
            .unwrap_or_else(|| &loaded.path_index.ids[path]);
        if let Some(reason) = page.read_only {
            loaded.reports.push(Report::ReadOnly {
                path: path.into(),
                reason,
            });
        }
        if let Some(doc) = &page.doc {
            loaded.state.docs.insert(id.clone(), doc.clone());
        }
        loaded.pages.insert(id.clone(), page);
    }
    loaded
}

#[derive(Default)]
pub struct LinkIndex {
    locations: BTreeMap<String, PageId>,
    virtual_pages: BTreeMap<String, PageId>,
    names: BTreeMap<String, Vec<PageId>>,
    labels: BTreeMap<String, Vec<PageId>>,
    by_id: BTreeMap<PageId, (Vec<String>, Vec<String>)>,
    files: BTreeMap<String, String>,
    filenames: BTreeMap<String, String>,
}

impl LinkIndex {
    fn collect(
        loaded: &Loaded,
        candidates: &BTreeMap<&str, Candidate<'_>>,
        scan: &VaultScan,
    ) -> Self {
        let mut index = Self::default();
        let mut pages: Vec<_> = loaded.state.pages.values().collect();
        pages.sort_by_key(|p| (p.path.bytes().filter(|&b| b == b'/').count(), p.id.as_str()));
        for page in pages {
            let c = &candidates[page.path.as_str()];
            for key in [fold_text(c.path), fold_text(c.stem())] {
                index
                    .locations
                    .entry(key)
                    .or_insert_with(|| page.id.clone());
            }
            if c.file.is_none() {
                index
                    .virtual_pages
                    .entry(fold_text(c.path))
                    .or_insert_with(|| page.id.clone());
            }
            let names: BTreeSet<_> = [fold_text(basename(c.path)), fold_text(basename(c.stem()))]
                .into_iter()
                .collect();
            let labels: BTreeSet<_> = std::iter::once(page.title.as_str())
                .chain(
                    c.metadata
                        .iter()
                        .flat_map(|m| m.source.aliases.iter().map(String::as_str)),
                )
                .map(fold_text)
                .collect();
            for name in &names {
                index
                    .names
                    .entry(name.clone())
                    .or_default()
                    .push(page.id.clone());
            }
            for label in &labels {
                index
                    .labels
                    .entry(label.clone())
                    .or_default()
                    .push(page.id.clone());
            }
            index.by_id.insert(
                page.id.clone(),
                (names.into_iter().collect(), labels.into_iter().collect()),
            );
        }
        for file in &scan.files {
            if candidates.contains_key(file.path.as_str())
                || paths::is_hidden_path(&file.path)
                || paths::is_conflict_copy(&file.path)
            {
                continue;
            }
            index
                .files
                .entry(file.path.to_lowercase())
                .or_insert_with(|| file.path.clone());
            index
                .filenames
                .entry(basename(&file.path).to_lowercase())
                .or_insert_with(|| file.path.clone());
        }
        index
    }

    pub fn sharing_a_name(&self, ids: &BTreeSet<PageId>) -> BTreeSet<PageId> {
        let mut shared = BTreeSet::new();
        for id in ids {
            if let Some((names, labels)) = self.by_id.get(id) {
                for peers in names
                    .iter()
                    .filter_map(|s| self.names.get(s))
                    .chain(labels.iter().filter_map(|s| self.labels.get(s)))
                {
                    shared.extend(peers.iter().filter(|id| !ids.contains(*id)).cloned());
                }
            }
        }
        shared
    }
}

pub struct IndexResolver<'a> {
    links: &'a LinkIndex,
    dir: &'a str,
}

impl<'a> IndexResolver<'a> {
    pub fn new(loaded: &'a Loaded, dir: &'a str) -> Self {
        Self {
            links: &loaded.links,
            dir,
        }
    }
}

pub(crate) fn decode_href(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    if !text.contains('%') {
        return Some(text.into());
    }
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let high = char::from(rest.next()?).to_digit(16)?;
            let low = char::from(rest.next()?).to_digit(16)?;
            out.push((high * 16 + low) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok().map(Into::into)
}

pub(crate) fn is_local(href: &str) -> bool {
    !href.starts_with("//") && !href.split('/').next().is_some_and(|s| s.contains(':'))
}

fn relative(href: &str) -> bool {
    href.starts_with("./") || href.starts_with("../")
}

fn path_lookup(
    dir: &str,
    href: &str,
    mut lookup: impl FnMut(&str) -> Option<PageId>,
) -> Option<PageId> {
    if href.starts_with('/') {
        return paths::resolve_relative("", href).and_then(|p| lookup(&p));
    }
    paths::resolve_relative(dir, href)
        .and_then(|p| lookup(&p))
        .or_else(|| {
            (!dir.is_empty() && href.contains('/') && !relative(href))
                .then(|| paths::resolve_relative("", href).and_then(|p| lookup(&p)))
                .flatten()
        })
}

impl Resolver for IndexResolver<'_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        let name = target.trim();
        if name.is_empty() || !is_local(name) {
            return None;
        }
        let index = self.links;
        let dir = if relative(name) { self.dir } else { "" };
        let by_path = path_lookup(dir, name, |path| {
            index
                .locations
                .get(&fold_text(path))
                .or_else(|| {
                    matches!(paths::extension(path).as_str(), "md" | "canvas")
                        .then(|| index.virtual_pages.get(&fold_text(strip_extension(path))))
                        .flatten()
                })
                .cloned()
        });
        if by_path.is_some() {
            return by_path;
        }
        if name.contains('/') {
            // As Obsidian does, a path may name only the last folders of the page's path:
            // outside the trash first, then the shallowest, then by id.
            let stem = match paths::extension(name).as_str() {
                "md" | "canvas" => strip_extension(name),
                _ => name,
            };
            let suffix = format!("/{}", fold_text(stem));
            return index
                .locations
                .iter()
                .filter(|(key, _)| key.ends_with(&suffix))
                .min_by_key(|(key, id)| (paths::is_in_trash(key), key.matches('/').count(), *id))
                .map(|(_, id)| id.clone());
        }
        let key = fold_text(name);
        index
            .names
            .get(&key)
            .or_else(|| index.labels.get(&key))
            .and_then(|ids| ids.first())
            .cloned()
    }

    fn resolve_link(&self, href: &str) -> Option<PageId> {
        if !is_local(href) {
            return None;
        }
        let text = decode_href(href.split('#').next()?)?;
        let ext = paths::extension(&text);
        if !matches!(ext.as_str(), "md" | "canvas") {
            return None;
        }
        let index = self.links;
        let lookup = |path: &str| {
            index
                .locations
                .get(&fold_text(path))
                .or_else(|| index.virtual_pages.get(&fold_text(strip_extension(path))))
                .cloned()
        };
        // Markdown's file mapping probes the directory first, even for an initial slash.
        let text = text.trim_start_matches('/');
        paths::resolve_relative(self.dir, text)
            .and_then(|path| lookup(&path))
            .or_else(|| {
                (!self.dir.is_empty() && !relative(text))
                    .then(|| paths::resolve_relative("", text).and_then(|path| lookup(&path)))
                    .flatten()
            })
    }

    fn resolve_file(&self, href: &str) -> Option<FileRef> {
        if !is_local(href) {
            return None;
        }
        let text = decode_href(href.split(['?', '#']).next()?)?;
        let index = self.links;
        let actual = path_lookup(self.dir, &text, |p| {
            index.files.get(&p.to_lowercase()).cloned()
        })
        .or_else(|| {
            if !text.contains('/') {
                return index.filenames.get(&text.to_lowercase()).cloned();
            }
            if text.starts_with('/') {
                return None;
            }
            let resolved = paths::resolve_relative(self.dir, &text)?;
            let ext = paths::extension(&resolved);
            (resolved.starts_with("attachments/")
                && !ext.is_empty()
                && !matches!(ext.as_str(), "md" | "canvas")
                && !paths::is_image_path(&resolved))
            .then_some(resolved)
        })?;
        Some(FileRef {
            name: basename(&actual).into(),
            image: paths::is_image_path(&actual),
            file_id: actual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(path: &str, mtime_ms: i64, bytes: &[u8]) -> ScannedFile {
        ScannedFile {
            path: path.into(),
            mtime_ms,
            birthtime_ms: 0,
            size: bytes.len() as u64,
            bytes: Some(bytes.to_vec()),
        }
    }

    #[test]
    fn repair_remains_provisional_when_the_keeper_disappears() {
        let mut scan = VaultScan {
            files: vec![
                note("B.md", 10, b"---\nid: same\n---\nB"),
                note("A.md", 10, b"---\nid: same\n---\nA"),
            ],
            ..VaultScan::default()
        };
        let first = load(&scan, &PathIndex::default(), &mut || "repair".into());
        assert_eq!(first.path_index.file_ids["A.md"], "same");
        assert!(
            matches!(first.reports.as_slice(), [Report::DuplicateId { kept, reassigned, .. }] if kept == "A.md" && reassigned == "B.md")
        );
        scan.files.pop();
        let reopen = load(&scan, &first.path_index, &mut || {
            panic!("id must be retained")
        });
        assert!(reopen.reports.is_empty());
        assert_eq!(reopen.path_index.replaces["B.md"], "same");
        assert_eq!(reopen.state.pages["repair"].path, "B.md");
    }

    #[test]
    fn missing_bytes_and_link_classes_stay_distinct_across_trash_and_journal() {
        let scan = VaultScan {
            files: vec![
                note("Twin.md", 2, b"---\nid: first\n---\nA"),
                note("Work/Twin.md", 2, b"---\nid: second\n---\nB"),
                note(".trash/Twin.md", 3, b"---\nid: third\n---\nC"),
                note("Journal.md", 2, b"---\nkind: journal\n---\n"),
                note("Journal/2024-02-29.md", 2, b""),
                note("Journal/2023-02-29.md", 2, b""),
                note("A (conflict alice 2026-12-05 123456).md", 5, b""),
                ScannedFile {
                    path: "Opaque.md".into(),
                    size: 18,
                    bytes: None,
                    ..note("", 0, b"")
                },
            ],
            ..VaultScan::default()
        };
        let mut n = 0;
        let result = load(&scan, &PathIndex::default(), &mut || {
            n += 1;
            format!("new{n}")
        });
        let here = IndexResolver::new(&result, "Work");
        assert_eq!(here.resolve_page("Twin").as_deref(), Some("first"));
        assert_eq!(here.resolve_page("./Twin").as_deref(), Some("second"));
        assert_eq!(here.resolve_link("Twin.md#one").as_deref(), Some("second"));
        assert_eq!(here.resolve_link("Twin.md?x"), None);
        assert_eq!(
            here.resolve_file("../attachments/x.pdf").unwrap().file_id,
            "attachments/x.pdf"
        );
        assert_eq!(
            result
                .links
                .sharing_a_name(&BTreeSet::from(["second".into()])),
            BTreeSet::from(["first".into(), "third".into()])
        );
        assert_eq!(result.state.pages["third"].trashed_at, Some(3.0));
        assert!(
            result
                .reserved
                .contains("a (conflict alice 2026-12-05 123456).md")
        );
        assert_eq!(
            result.pages[&result.path_index.ids["Opaque.md"]].spans[0].range,
            0..18
        );
        assert_eq!(
            result.state.pages[&result.path_index.ids["Journal/2024-02-29.md"]]
                .daily_date
                .as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(
            result.state.pages[&result.path_index.ids["Journal/2023-02-29.md"]].daily_date,
            None
        );
    }
}
