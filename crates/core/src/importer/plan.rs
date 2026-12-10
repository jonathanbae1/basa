//! Plan the entire import before the caller writes a page or attachment.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{
    database::{database_from_table, new_option, new_view, parse_cell_value},
    envelope::MAX_INPUT_BYTES,
    layout::{Layout, link_targets, place_pages},
    load::{decode_href, is_local},
    markdown::{FileRef, Resolver},
    model::{DocNode, PageId, PageKind, PageMeta, PropDef, PropType, PropValue, WorkspaceState},
    order_key::{between, spread},
    page_file::write_property,
    report::Report,
    tree::compare_siblings,
    vault_paths::{
        ATTACHMENTS_DIR, basename, dirname, extension, is_image_path, join_path, resolve_relative,
        safe_file_name, strip_extension, unique_name,
    },
};

use super::{
    blocks::{self, Draft, relations},
    csv::parse_csv,
    notion_md::{empty_doc, has_icon, read_imported_file},
    notion_meta::{MetaDatabase, MetaRow, MetaTemplate, NotionMeta, id},
    report::{finding, skip},
    schema::{self, Catalog},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    pub path: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct ImportPlan {
    pub pages: Vec<PageMeta>,
    pub docs: BTreeMap<PageId, DocNode>,
    pub files: Vec<PlannedFile>,
    pub reports: Vec<Report>,
}

/// The name of a zip entry. A name that is valid UTF-8 is read as UTF-8 whether or not the entry sets the UTF-8 flag
/// (general purpose bit 11), so an archive that leaves the flag off keeps its UTF-8 names; any other name is CP437.
pub fn decode_zip_name(raw: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.into();
    }
    const HIGH: &str = concat!(
        "ÇüéâäàåçêëèïîìÄÅ",
        "ÉæÆôöòûùÿÖÜ¢£¥₧ƒ",
        "áíóúñÑªº¿⌐¬½¼¡«»",
        "░▒▓│┤╡╢╖╕╣║╗╝╜╛┐",
        "└┴┬├─┼╞╟╚╔╩╦╠═╬╧",
        "╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀",
        "αßΓπΣσµτΦΘΩδ∞φε∩",
        "≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ",
    );
    let mut table = ['\0'; 128];
    for (slot, c) in table.iter_mut().zip(HIGH.chars()) {
        *slot = c;
    }
    raw.iter()
        .map(|&b| {
            if b < 128 {
                char::from(b)
            } else {
                table[usize::from(b - 128)]
            }
        })
        .collect()
}

pub fn plan_import(
    state: &WorkspaceState,
    entries: &[Entry],
    parent: Option<&PageId>,
    new_id: &mut dyn FnMut() -> PageId,
    now: f64,
) -> ImportPlan {
    plan_import_with_meta(state, entries, parent, new_id, now, None)
}

type Sources<'a> = BTreeMap<String, &'a [u8]>;

fn markdown(path: &str) -> bool {
    matches!(extension(path).as_str(), "md" | "markdown")
}

fn source_paths<'a>(entries: &'a [Entry], reports: &mut Vec<Report>) -> Sources<'a> {
    let mut admitted = BTreeMap::new();
    for entry in entries {
        let normalized = entry.path.replace('\\', "/");
        let path = normalized.trim_start_matches('/');
        if path.is_empty()
            || path
                .split('/')
                .any(|p| p.starts_with('.') || p == "__MACOSX")
        {
            continue;
        }
        if admitted
            .insert(path.to_owned(), entry.data.as_slice())
            .is_some()
        {
            reports.push(skip(
                path,
                "another entry has the same path; the last one was imported",
            ));
        }
    }
    let mut wrapper = admitted.keys().next().map_or("", |p| dirname(p));
    while !wrapper.is_empty()
        && !admitted
            .keys()
            .all(|p| p.strip_prefix(wrapper).is_some_and(|p| p.starts_with('/')))
    {
        wrapper = dirname(wrapper);
    }
    if wrapper.is_empty() {
        return admitted;
    }
    let n = wrapper.len() + 1;
    admitted
        .into_iter()
        .map(|(path, bytes)| (path[n..].to_owned(), bytes))
        .collect()
}

fn split_suffix(stem: &str) -> (&str, Option<String>) {
    if let Some((title, suffix)) = stem.rsplit_once(' ')
        && suffix.len() == 32
        && suffix.bytes().all(|b| b.is_ascii_hexdigit())
    {
        (title.trim(), Some(suffix.to_ascii_lowercase()))
    } else {
        (stem.trim(), None)
    }
}

fn clean_stem(path: &str) -> String {
    let (base, _) = split_suffix(basename(path));
    if let Some((dir, _)) = path.rsplit_once('/') {
        format!("{dir}/{base}")
    } else {
        base.into()
    }
}

fn logical_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "Untitled".into()
    } else {
        trimmed.into()
    }
}

struct DraftPage<'a> {
    page: PageMeta,
    path: String,
    source: Option<&'a str>,
    notion: Option<String>,
    parent: Option<usize>,
    top_level: bool,
    captured: Option<(&'a MetaDatabase, &'a MetaRow)>,
    template: Option<(&'a MetaDatabase, &'a MetaTemplate)>,
    removed: BTreeSet<String>,
}

fn add(
    pages: &mut Vec<DraftPage<'_>>,
    mint: &mut dyn FnMut() -> PageId,
    now: f64,
    path: &str,
    title: &str,
) -> usize {
    let mut page = PageMeta::new(mint(), None, String::new());
    page.title = logical_title(title);
    page.created_at = now;
    page.updated_at = now;
    page.id_stored = true;
    let n = pages.len();
    pages.push(DraftPage {
        page,
        path: path.into(),
        source: None,
        notion: None,
        parent: None,
        top_level: false,
        captured: None,
        template: None,
        removed: BTreeSet::new(),
    });
    n
}

struct Sheet<'a> {
    node: usize,
    input: &'a str,
    capture: Option<&'a MetaDatabase>,
    files: Vec<&'a str>,
}

fn csv_source(path: &str) -> (&str, bool) {
    let stem = strip_extension(path);
    if let Some(base) = stem.strip_suffix("_all")
        && split_suffix(basename(base)).1.is_some()
    {
        (base, true)
    } else {
        (stem, false)
    }
}

fn destinations(
    entries: &Sources<'_>,
    groups: &BTreeMap<String, Sheet<'_>>,
    plan: &mut ImportPlan,
) -> BTreeMap<String, String> {
    let consumed: BTreeSet<_> = groups
        .values()
        .flat_map(|s| s.files.iter().copied())
        .collect();
    let mut used_by_ext: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut files = BTreeMap::new();
    for (path, bytes) in entries {
        if markdown(path) || consumed.contains(path.as_str()) {
            continue;
        }
        let ext = extension(path);
        let used = used_by_ext.entry(ext.clone()).or_default();
        let clean = safe_file_name(basename(strip_extension(path)), 120);
        let name = unique_name(&clean, used, " ");
        let dest = if ext.is_empty() {
            format!("{ATTACHMENTS_DIR}/{name}")
        } else {
            format!("{ATTACHMENTS_DIR}/{name}.{ext}")
        };
        plan.files.push(PlannedFile {
            path: dest.clone(),
            data: bytes.to_vec(),
        });
        files.insert(path.clone(), dest);
    }
    files
}

struct SourceResolver<'a> {
    dir: &'a str,
    pages: &'a BTreeMap<String, PageId>,
    files: &'a BTreeMap<String, String>,
}
impl SourceResolver<'_> {
    fn retarget_files(&self, doc: &mut DocNode) {
        if let Some(marks) = &mut doc.marks {
            for mark in marks.iter_mut().filter(|m| m.kind == "link") {
                if let Some(attrs) = &mut mark.attrs
                    && let Some(path) = attrs
                        .get("href")
                        .and_then(Value::as_str)
                        .and_then(|href| self.path(href))
                    && let Some(dest) = self.files.get(&path)
                {
                    attrs.insert("href".into(), Value::String(dest.clone()));
                }
            }
        }
        if let Some(children) = &mut doc.content {
            for child in children {
                self.retarget_files(child);
            }
        }
    }
    fn path(&self, href: &str) -> Option<String> {
        if !is_local(href) {
            return None;
        }
        let href = decode_href(href.split(['?', '#']).next()?)?;
        let dir = if href.starts_with('/') { "" } else { self.dir };
        resolve_relative(dir, &href)
    }
}
impl Resolver for SourceResolver<'_> {
    fn resolve_page(&self, name: &str) -> Option<PageId> {
        let name = name.trim();
        let relative = resolve_relative(self.dir, name)?;
        self.pages
            .iter()
            .find(|(path, _)| clean_stem(strip_extension(path)) == relative)
            .or_else(|| {
                self.pages
                    .iter()
                    .find(|(path, _)| clean_stem(strip_extension(path)) == name)
            })
            .or_else(|| {
                (!name.contains('/'))
                    .then(|| {
                        self.pages.iter().find(|(path, _)| {
                            split_suffix(basename(strip_extension(path))).0 == name
                        })
                    })
                    .flatten()
            })
            .map(|(_, id)| id.clone())
    }
    fn resolve_link(&self, href: &str) -> Option<PageId> {
        self.pages.get(&self.path(href)?).cloned()
    }
    fn resolve_file(&self, href: &str) -> Option<FileRef> {
        let p = self.files.get(&self.path(href)?)?;
        Some(FileRef {
            file_id: p.clone(),
            name: basename(p).into(),
            image: is_image_path(p),
        })
    }
}

fn ensure_parent(
    dir: &str,
    pages: &mut Vec<DraftPage<'_>>,
    stems: &mut BTreeMap<String, usize>,
    aliases: &BTreeMap<String, Vec<usize>>,
    reports: &mut Vec<Report>,
    mint: &mut dyn FnMut() -> PageId,
    now: f64,
) -> Option<usize> {
    if dir.is_empty() {
        return None;
    }
    if let Some(n) = stems.get(dir) {
        return Some(*n);
    }
    if let Some(hits) = aliases.get(dir) {
        let first = hits[0];
        if hits.len() > 1 {
            let others = hits
                .iter()
                .skip(1)
                .map(|&i| pages[i].path.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            reports.push(finding(
                "ambiguous_folder",
                format!(
                    "folder {dir} fits several pages: its subpages went under {}, not {others}",
                    pages[first].path
                ),
            ));
        }
        stems.insert(dir.into(), first);
        return Some(first);
    }
    let (title, notion) = split_suffix(basename(dir));
    let n = add(pages, mint, now, dir, title);
    pages[n].notion = notion;
    stems.insert(dir.into(), n);
    pages[n].parent = ensure_parent(dirname(dir), pages, stems, aliases, reports, mint, now);
    Some(n)
}

fn matches_property(source: &str, name: &str, expected: &str) -> bool {
    source.lines().any(|line| {
        line.split_once(':').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case(name) && value.trim() == expected.trim()
        })
    })
}

fn mark_columns(page: &mut DraftPage<'_>, names: impl IntoIterator<Item = String>) {
    page.removed
        .extend(names.into_iter().map(|s| s.to_lowercase()));
}

fn below(pages: &[DraftPage<'_>], parent: usize) -> Vec<usize> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(i, p)| (p.parent == Some(parent)).then_some(i))
        .collect()
}

fn english_date_like(raw: &str) -> bool {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let words: Vec<_> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .take(3)
        .collect();
    let month = |s: &str| {
        s.len() >= 3
            && MONTHS
                .iter()
                .any(|m| m.starts_with(&s.to_ascii_lowercase()))
    };
    words.get(1).is_some_and(|s| {
        month(words[0]) && s.bytes().all(|b| b.is_ascii_digit())
            || month(s) && words[0].len() <= 2 && words[0].bytes().all(|b| b.is_ascii_digit())
    })
}

fn csv_day(raw: &str) -> PropValue {
    let prop = PropDef {
        kind: PropType::Date,
        ..PropDef::default()
    };
    let direct = parse_cell_value(&prop, raw);
    if direct != PropValue::Null || !english_date_like(raw) {
        return direct;
    }
    // In Notion exports a separate clock follows the English day. Its validity is immaterial.
    let mut parts = raw.split_whitespace();
    let Some(clock) = parts.nth(3).filter(|s| s.contains(':')) else {
        return PropValue::Null;
    };
    let end = clock.as_ptr() as usize - raw.as_ptr() as usize;
    parse_cell_value(&prop, &raw[..end])
}

fn csv_rows(
    pages: &mut Vec<DraftPage<'_>>,
    node: usize,
    header: &[String],
    rows: &[Vec<String>],
    mint: &mut dyn FnMut() -> PageId,
    now: f64,
    pending_values: &mut Vec<(usize, String, String)>,
) {
    let mut database = database_from_table(header, rows, mint);
    let mut date_fallback = BTreeSet::new();
    let mut retyped = false;
    for (offset, prop) in database.properties.iter_mut().enumerate() {
        let column = offset + 1;
        let filled: Vec<_> = rows
            .iter()
            .filter_map(|r| r.get(column).map(|v| v.trim()).filter(|v| !v.is_empty()))
            .collect();
        let original = prop.kind;
        if !filled.is_empty() && filled.iter().all(|v| english_date_like(v)) {
            prop.options.clear();
            if filled.iter().all(|v| csv_day(v) != PropValue::Null) {
                prop.kind = PropType::Date;
            } else {
                prop.kind = PropType::Text;
                date_fallback.insert(offset);
            }
        } else if !matches!(
            prop.kind,
            PropType::Number | PropType::Date | PropType::Url | PropType::Checkbox
        ) && filled.iter().any(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .count()
                > 1
        }) {
            if prop.kind != PropType::MultiSelect {
                prop.kind = PropType::MultiSelect;
                prop.options.clear();
                let mut seen = BTreeSet::new();
                for name in filled
                    .iter()
                    .flat_map(|v| v.split(',').map(str::trim))
                    .filter(|s| !s.is_empty())
                {
                    if seen.insert(name.to_lowercase()) {
                        prop.options
                            .push(new_option(name, prop.options.len(), mint));
                    }
                }
            }
        } else if prop.kind == PropType::MultiSelect {
            prop.kind = PropType::Text;
            prop.options.clear();
        }
        retyped |= original != prop.kind;
    }
    if retyped {
        database.views = vec![new_view("table", &database, mint)];
        for (ty, required) in [("board", PropType::Select), ("calendar", PropType::Date)] {
            if database.properties.iter().any(|p| p.kind == required) {
                database.views.push(new_view(ty, &database, mint));
            }
        }
    }
    let mut available = below(pages, node);
    available.sort_by(|&a, &b| pages[a].path.cmp(&pages[b].path));
    for (row, key) in rows.iter().zip(spread(rows.len())) {
        let title = logical_title(row.first().map_or("", String::as_str));
        let matching = available
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                let p = &pages[**i];
                p.page.title.eq_ignore_ascii_case(&title)
                    || split_suffix(basename(&p.path))
                        .0
                        .eq_ignore_ascii_case(&title)
            })
            .max_by_key(|(position, i)| {
                let score = pages[**i].source.map_or(0, |s| {
                    header
                        .iter()
                        .zip(row)
                        .skip(1)
                        .filter(|(name, value)| matches_property(s, name, value))
                        .count()
                });
                (score, std::cmp::Reverse(*position))
            })
            .map(|(position, _)| position);
        let index = if let Some(position) = matching {
            available.remove(position)
        } else {
            let path = join_path(&[&pages[node].path, &title]);
            add(pages, mint, now, &path, &title)
        };
        let p = &mut pages[index];
        p.parent = Some(node);
        p.page.order_key = Some(key);
        if p.source.is_some() {
            mark_columns(p, header.iter().skip(1).cloned());
        }
        for (offset, (col, raw)) in database
            .properties
            .iter()
            .zip(row.iter().skip(1))
            .enumerate()
        {
            if raw.trim().is_empty() {
                continue;
            }
            let value = if col.kind == PropType::Date {
                csv_day(raw)
            } else {
                parse_cell_value(col, raw)
            };
            if value != PropValue::Null {
                p.page.properties.insert(col.id.clone(), value);
            }
            if date_fallback.contains(&offset) && csv_day(raw) == PropValue::Null {
                pending_values.push((index, col.name.clone(), raw.clone()));
            }
        }
    }
    pages[node].page.database = Some(database);
}

fn captured_rows<'a>(
    pages: &mut Vec<DraftPage<'a>>,
    node: usize,
    db: &'a MetaDatabase,
    mint: &mut dyn FnMut() -> PageId,
    now: f64,
    reports: &mut Vec<Report>,
) {
    let mut available = below(pages, node);
    let order = db.row_order(db.views.first());
    let name = db.name();
    let by_hex: BTreeMap<_, _> = db.rows.iter().map(|row| (row.hex.as_str(), row)).collect();
    for (hex, key) in order.iter().zip(spread(order.len())) {
        let row = by_hex[hex.as_str()];
        let title = schema::row_title(&row.properties);
        let index = if let Some(hit) = available
            .iter()
            .position(|&i| pages[i].notion.as_deref() == Some(hex))
        {
            available.remove(hit)
        } else {
            reports.push(finding("row_not_in_export", format!("{name}: row {title} is in Notion but not in the export: created with an empty body")));
            let path = join_path(&[&pages[node].path, &title]);
            add(pages, mint, now, &path, &title)
        };
        let p = &mut pages[index];
        p.parent = Some(node);
        p.page.title = title;
        p.page.icon.clone_from(&row.icon);
        p.page.created_at = row.created.unwrap_or(now);
        p.page.updated_at = row.edited.unwrap_or(now);
        p.page.order_key = Some(key);
        p.captured = Some((db, row));
        mark_columns(
            p,
            db.collection["schema"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, raw)| raw["name"].as_str().map(str::to_owned)),
        );
    }
    for orphan in available {
        let label = &pages[orphan].page.title;
        reports.push(finding("export_row_not_in_notion", format!("{name}: row page {label} is in the export but not in Notion: kept without property values")));
    }
}

fn strip_row_lines(source: &str, names: &BTreeSet<String>) -> String {
    if names.is_empty() {
        return source.into();
    }
    let parsed = crate::frontmatter::split_frontmatter(source);
    let body = parsed
        .body
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_none_or(|(name, _)| !names.contains(&name.trim().to_lowercase()))
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}{body}", parsed.head)
}

fn rewrite_embeds(doc: &mut DocNode, inline: &BTreeSet<PageId>, seen: &mut BTreeSet<PageId>) {
    if doc.kind == "pageLink"
        && let Some(attrs) = &mut doc.attrs
        && let Some(id) = attrs.get("id").and_then(Value::as_str)
        && inline.contains(id)
    {
        seen.insert(id.into());
        attrs.insert("embed".into(), Value::Bool(true));
    }
    if let Some(children) = &mut doc.content {
        for child in children {
            rewrite_embeds(child, inline, seen);
        }
    }
}

struct PendingTemplate<'a> {
    node: usize,
    db: &'a MetaDatabase,
    source: &'a MetaTemplate,
    block_paths: BTreeMap<String, (String, String)>,
    nodes: Vec<(String, usize)>,
}

fn template_children(
    block: &Value,
    dest: &str,
    parent: usize,
    template: &mut PendingTemplate<'_>,
    pages: &mut Vec<DraftPage<'_>>,
    allocate: &mut (&mut dyn FnMut() -> PageId, f64),
    seen: &mut BTreeSet<String>,
) {
    for key in blocks::children(block) {
        let Some(block) = template
            .source
            .blocks
            .values()
            .find(|b| id(&b["id"]).as_deref() == Some(&key))
            .or_else(|| template.source.blocks.get(&key))
        else {
            continue;
        };
        if !seen.insert(key.clone()) {
            continue;
        }
        if block["type"] == "page" {
            let title = blocks::title(block);
            let dir = join_path(&[dest, &safe_file_name(&title, 120)]);
            let child = add(pages, allocate.0, allocate.1, &dir, &title);
            pages[child].parent = Some(parent);
            let path = format!("{dir}.md");
            template.block_paths.insert(key.clone(), (path, title));
            template.nodes.push((key, child));
            template_children(block, &dir, child, template, pages, allocate, seen);
        } else {
            template_children(block, dest, parent, template, pages, allocate, seen);
        }
    }
}

fn report_template_relations(db: &MetaDatabase, reports: &mut Vec<Report>) {
    for template in &db.templates {
        if template.block["properties"]
            .as_object()
            .is_some_and(|props| {
                props.iter().any(|(key, value)| {
                    db.collection["schema"][key]["type"] == "relation"
                        && relations(value).next().is_some()
                })
            })
        {
            let label = blocks::title(&template.block);
            reports.push(finding(
                "template_relation_not_imported",
                format!(
                    "{}: template {label} sets a relation, which is not imported",
                    db.name()
                ),
            ));
        }
    }
}

fn create_templates<'a>(
    db: &'a MetaDatabase,
    pages: &mut Vec<DraftPage<'a>>,
    mint: &mut dyn FnMut() -> PageId,
    now: f64,
    reports: &mut Vec<Report>,
) -> Vec<PendingTemplate<'a>> {
    let mut list = Vec::new();
    for hex in db.listed_template_hexes() {
        if !db.templates.iter().any(|t| t.hex == hex) {
            reports.push(finding("template_not_captured", format!("{}: Notion lists template {hex} but the capture does not have it (run the capture again): not imported", db.name())));
        }
    }
    for t in &db.templates {
        let title = blocks::title(&t.block);
        let dir = join_path(&["Templates", &safe_file_name(&title, 120)]);
        let n = add(pages, mint, now, &dir, &title);
        pages[n].template = Some((db, t));
        pages[n].page.created_at = t.block["created_time"].as_f64().unwrap_or(now);
        pages[n].page.updated_at = t.block["last_edited_time"].as_f64().unwrap_or(now);
        pages[n].page.icon = t.block["format"]["page_icon"]
            .as_str()
            .filter(|s| has_icon(s))
            .map(str::to_owned);
        let mut pending = PendingTemplate {
            node: n,
            db,
            source: t,
            block_paths: BTreeMap::new(),
            nodes: vec![(t.hex.clone(), n)],
        };
        pending
            .block_paths
            .insert(t.hex.clone(), (format!("{dir}.md"), title));
        template_children(
            &t.block,
            &dir,
            n,
            &mut pending,
            pages,
            &mut (mint, now),
            &mut BTreeSet::new(),
        );
        list.push(pending);
    }
    list
}

fn template_docs(
    mut pending: PendingTemplate<'_>,
    source_links: &BTreeMap<String, (String, String)>,
    source_ids: &BTreeMap<String, PageId>,
    draft: &mut [DraftPage<'_>],
    plan: &mut ImportPlan,
) {
    let t = pending.source;
    let blocks: serde_json::Map<_, _> = t
        .blocks
        .iter()
        .filter_map(|(key, value)| super::notion_meta::hex_id(key).map(|hex| (hex, value.clone())))
        .collect();
    let file_targets = BTreeMap::new();
    let mut page_sources = source_ids.clone();
    for (hex, n) in &pending.nodes {
        page_sources.insert(
            pending.block_paths[hex].0.clone(),
            draft[*n].page.id.clone(),
        );
    }
    for (hex, target) in source_links {
        pending
            .block_paths
            .entry(hex.clone())
            .or_insert_with(|| target.clone());
    }
    let mut unsupported = BTreeMap::new();
    let mut count = 0;
    for (hex, i) in &pending.nodes {
        let source = if *i == pending.node {
            &t.block
        } else {
            &blocks[hex]
        };
        let from = &pending.block_paths[hex].0;
        let mut renderer = Draft::new(&blocks, &pending.block_paths, &file_targets, from);
        let body = renderer.body(source);
        count += renderer.count;
        for (k, n) in renderer.unsupported {
            *unsupported.entry(k).or_insert(0) += n;
        }
        let resolver = SourceResolver {
            dir: dirname(from),
            pages: &page_sources,
            files: &file_targets,
        };
        match crate::markdown::parse(&body, &resolver, crate::envelope::LIMITS) {
            Ok(doc) => {
                plan.docs.insert(draft[*i].page.id.clone(), doc);
            }
            Err(report) => {
                plan.reports.push(report);
            }
        }
    }
    let db = pending.db.name();
    let title = &draft[pending.node].page.title;
    for (kind, count) in unsupported {
        let kind = if kind == "missing block" {
            "unreadable"
        } else {
            &kind
        };
        plan.reports.push(finding("template_block_not_converted", format!("{db}: template {title}: {count} block(s) of type {kind} are not converted; the plain text they have is kept")));
    }
    plan.reports.push(finding(
        "template_imported",
        format!(
            "{db}: template {title} imported with {} block(s) and {} subpage(s)",
            count,
            pending.nodes.len() - 1
        ),
    ));
}

pub fn plan_import_with_meta(
    state: &WorkspaceState,
    entries: &[Entry],
    parent: Option<&PageId>,
    new_id: &mut dyn FnMut() -> PageId,
    now: f64,
    meta: Option<&NotionMeta>,
) -> ImportPlan {
    let mut plan = ImportPlan::default();
    let parent = parent.and_then(|id| {
        if state.pages.contains_key(id) {
            Some(id.clone())
        } else {
            plan.reports.push(finding(
                "parent_not_found",
                format!("parent page {id} is not in the index; the import went to the top level"),
            ));
            None
        }
    });
    let sources = source_paths(entries, &mut plan.reports);
    let mut pages = Vec::<DraftPage<'_>>::new();
    let mut stems = BTreeMap::<String, usize>::new();
    let mut source_pages = BTreeMap::<String, PageId>::new();
    for (path, bytes) in &sources {
        if !markdown(path) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            plan.reports.push(skip(path, "not valid UTF-8 text"));
            continue;
        };
        if bytes.len() > MAX_INPUT_BYTES {
            plan.reports.push(Report::InputTooLarge {
                source: path.clone(),
                limit: MAX_INPUT_BYTES as u64,
                actual: bytes.len() as u64,
            });
            continue;
        }
        let stem = strip_extension(path);
        let (title, notion) = split_suffix(basename(stem));
        let n = if let Some(n) = stems.get(stem).copied() {
            if extension(path) == "md" {
                let old_id = std::mem::replace(&mut pages[n].page.id, new_id());
                for id in source_pages.values_mut().filter(|id| **id == old_id) {
                    id.clone_from(&pages[n].page.id);
                }
            }
            n
        } else {
            add(&mut pages, new_id, now, stem, title)
        };
        let page: &mut DraftPage<'_> = &mut pages[n];
        if page.source.is_none() || extension(path) == "md" {
            page.source = Some(text);
        }
        page.notion = notion;
        stems.insert(stem.into(), n);
        source_pages.insert(path.clone(), page.page.id.clone());
    }
    let markdown_stems: Vec<_> = stems.keys().cloned().collect();
    let mut sheets = BTreeMap::new();
    for path in sources.keys().filter(|p| extension(p) == "csv") {
        let (stem, all) = csv_source(path);
        let (title, hex) = split_suffix(basename(stem));
        let clean = clean_stem(stem);
        let has_rows = markdown_stems
            .iter()
            .any(|p| dirname(p) == stem || dirname(p) == clean);
        if hex.is_none() && !has_rows {
            continue;
        }
        let capture = meta.and_then(|m| {
            hex.as_ref().and_then(|hex| {
                m.databases
                    .iter()
                    .find(|db| db.block_hex() == *hex || db.collection_hex() == *hex)
            })
        });
        let sheet = sheets.entry(stem.to_owned()).or_insert_with(|| {
            let i = stems
                .get(stem)
                .or_else(|| stems.get(&clean))
                .copied()
                .unwrap_or_else(|| add(&mut pages, new_id, now, stem, title));
            pages[i].page.kind = PageKind::Database;
            pages[i].notion = hex;
            stems.insert(stem.to_owned(), i);
            Sheet {
                node: i,
                input: path,
                capture,
                files: Vec::new(),
            }
        });
        sheet.files.push(path);
        if all {
            sheet.input = path;
        }
        if !all {
            source_pages.insert(path.clone(), pages[sheet.node].page.id.clone());
        }
    }
    let mut aliases: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (path, &n) in &stems {
        let alias = clean_stem(path);
        if alias != *path {
            let ids = aliases.entry(alias).or_default();
            if !ids.contains(&n) {
                ids.push(n);
            }
        }
    }
    for i in 0..pages.len() {
        let dir = dirname(&pages[i].path).to_owned();
        pages[i].parent = ensure_parent(
            &dir,
            &mut pages,
            &mut stems,
            &aliases,
            &mut plan.reports,
            new_id,
            now,
        );
    }
    let files = destinations(&sources, &sheets, &mut plan);
    for p in &mut pages {
        let Some(source) = p.source else {
            continue;
        };
        let resolver = SourceResolver {
            dir: dirname(&p.path),
            pages: &source_pages,
            files: &files,
        };
        match read_imported_file(source, &p.page.title, &resolver) {
            Ok(mut file) => {
                resolver.retarget_files(&mut file.doc);
                p.page.title = logical_title(&file.title);
                p.page.extra = file.fields.extra.unwrap_or_default();
                p.page.tags = file.fields.tags.unwrap_or_default();
                p.page.icon = file.fields.icon;
                if p.page.kind != PageKind::Database
                    && let Some(kind) = file.fields.kind
                {
                    p.page.kind = kind;
                    p.page.database = file.fields.database;
                }
                plan.docs.insert(p.page.id.clone(), file.doc);
            }
            Err(report) => plan.reports.push(report),
        }
    }
    let catalog: Catalog<'_> = sheets
        .values()
        .filter_map(|s| {
            Some((
                s.capture?.collection_hex(),
                (s.capture?, pages[s.node].page.id.clone()),
            ))
        })
        .collect();
    let mut slots = BTreeMap::new();
    let mut pending_values = Vec::new();
    let mut pending = Vec::new();
    let mut large = Vec::new();
    let inline: BTreeSet<_> = sheets
        .values()
        .filter(|s| s.capture.is_some_and(MetaDatabase::is_inline))
        .map(|s| pages[s.node].page.id.clone())
        .collect();
    for sheet in sheets.values() {
        let i = sheet.node;
        if let Some(db) = sheet.capture {
            let built = schema::build(db, &catalog, new_id, &mut plan.reports);
            slots.insert(db.collection_hex(), built.slots);
            pages[i].page.database = Some(built.database);
            report_template_relations(db, &mut plan.reports);
            captured_rows(&mut pages, i, db, new_id, now, &mut plan.reports);
            let templates = create_templates(db, &mut pages, new_id, now, &mut plan.reports);
            for item in templates {
                if db.default_template.as_deref() == Some(&item.source.hex) {
                    let template_id = pages[item.node].page.id.clone();
                    pages[i].page.database.as_mut().unwrap().default_template = Some(template_id);
                }
                pending.push(item);
            }
        } else {
            if meta.is_some() {
                plan.reports.push(finding(
                    "database_without_metadata",
                    format!(
                        "no metadata describes database {}: imported from its CSV alone",
                        pages[i].page.title
                    ),
                ));
            }
            let rows = if let Ok(s) = std::str::from_utf8(sources[sheet.input]) {
                parse_csv(s)
            } else {
                plan.reports.push(skip(sheet.input, "not valid UTF-8 text"));
                Vec::new()
            };
            let Some((header, rows)) = rows.split_first() else {
                pages[i].page.kind = PageKind::Page;
                continue;
            };
            if rows.len() > 1000 {
                large.push((i, rows.len() as u64));
            }
            csv_rows(
                &mut pages,
                i,
                header,
                rows,
                new_id,
                now,
                &mut pending_values,
            );
        }
    }
    if let Some(meta) = meta {
        for db in &meta.databases {
            if !sheets
                .values()
                .any(|sheet| sheet.capture.is_some_and(|used| std::ptr::eq(used, db)))
            {
                plan.reports.push(finding(
                    "metadata_without_export",
                    format!(
                        "captured database {} ({}) has no CSV in the export: not imported",
                        db.name(),
                        db.block_hex()
                    ),
                ));
            }
        }
    }
    for sheet in sheets.values() {
        if let Some(db) = sheet.capture
            && let Some(database) = pages[sheet.node].page.database.as_mut()
        {
            schema::bind_relations(db, database, &slots[&db.collection_hex()], &catalog, &slots);
        }
    }
    if !pending.is_empty() {
        let mut source_links = BTreeMap::new();
        let mut source_ids = BTreeMap::new();
        for page in &pages {
            if let Some(hex) = page.notion.as_ref().filter(|_| page.source.is_some()) {
                let path = format!("{}.md", page.path);
                source_ids.insert(path.clone(), page.page.id.clone());
                source_links.insert(hex.clone(), (path, page.page.title.clone()));
            }
        }
        let existing = state
            .pages
            .values()
            .filter(|p| {
                p.parent_id.is_none() && p.kind == PageKind::Templates && p.trashed_at.is_none()
            })
            .min_by(|a, b| compare_siblings(a, b));
        let template_root = if let Some(existing) = existing {
            (None, Some(existing.id.clone()))
        } else {
            let n = add(&mut pages, new_id, now, "Templates", "Templates");
            pages[n].page.kind = PageKind::Templates;
            pages[n].top_level = true;
            (Some(n), None)
        };
        for template in pending {
            pages[template.node].parent = template_root.0;
            if let Some(id) = &template_root.1 {
                pages[template.node].page.parent_id = Some(id.clone());
            }
            template_docs(template, &source_links, &source_ids, &mut pages, &mut plan);
        }
    }
    for p in &mut pages {
        let Some(source) = p.source.filter(|_| !p.removed.is_empty()) else {
            continue;
        };
        let body = strip_row_lines(source, &p.removed);
        let resolver = SourceResolver {
            dir: dirname(&p.path),
            pages: &source_pages,
            files: &files,
        };
        if let Ok(mut file) = read_imported_file(&body, &p.page.title, &resolver) {
            resolver.retarget_files(&mut file.doc);
            plan.docs.insert(p.page.id.clone(), file.doc);
        }
    }
    let mut linked = BTreeSet::new();
    for doc in plan.docs.values_mut() {
        rewrite_embeds(doc, &inline, &mut linked);
    }
    for sheet in sheets.values() {
        let p = &pages[sheet.node].page;
        if inline.contains(&p.id) && !linked.contains(&p.id) {
            plan.reports.push(finding("inline_database_unlinked", format!("inline database {}: no page of the export links its CSV, so no embed was placed", p.title)));
        }
    }
    let groups = order_pages(
        &mut pages,
        &plan.docs,
        state,
        parent.as_ref(),
        meta,
        &mut plan.reports,
    );
    let mut combined = WorkspaceState {
        pages: state.pages.clone(),
        docs: BTreeMap::new(),
    };
    combined
        .pages
        .extend(pages.iter().map(|p| (p.page.id.clone(), p.page.clone())));
    let reserved = BTreeSet::from([ATTACHMENTS_DIR.into()]);
    let folders = BTreeSet::new();
    let existing = place_pages(state, &Layout::new(), &folders, &reserved);
    let layout = place_pages(&combined, &existing, &folders, &reserved);
    for p in &mut pages {
        if let Some(path) = layout.get(&p.page.id).and_then(|p| p.file.as_ref()) {
            p.page.path.clone_from(path);
        }
    }
    populate_capture(
        &mut pages,
        &catalog,
        &slots,
        &layout,
        &mut plan.reports,
        &mut pending_values,
    );
    for (i, rows) in large {
        plan.reports.push(Report::LargeTable {
            page: pages[i].page.path.clone(),
            rows,
        });
    }
    for (i, property, value) in pending_values {
        plan.reports.push(Report::ValueKeptAsText {
            page: pages[i].page.path.clone(),
            property,
            value,
        });
    }
    fn output(
        parent: Option<&str>,
        groups: &BTreeMap<Option<PageId>, Vec<usize>>,
        pages: &[DraftPage<'_>],
        plan: &mut ImportPlan,
    ) {
        if let Some(children) = groups.get(&parent.map(str::to_owned)) {
            for &i in children {
                let page = &pages[i].page;
                plan.docs.entry(page.id.clone()).or_insert_with(empty_doc);
                plan.pages.push(page.clone());
                output(Some(&page.id), groups, pages, plan);
            }
        }
    }
    output(parent.as_deref(), &groups, &pages, &mut plan);
    if parent.is_some() {
        output(None, &groups, &pages, &mut plan);
    }
    for (id, group) in &groups {
        if let Some(id) = id
            && Some(id) != parent.as_ref()
            && state.pages.contains_key(id)
            && !group.is_empty()
        {
            output(Some(id), &groups, &pages, &mut plan);
        }
    }
    plan
}

fn order_pages(
    pages: &mut [DraftPage<'_>],
    docs: &BTreeMap<PageId, DocNode>,
    state: &WorkspaceState,
    parent: Option<&PageId>,
    meta: Option<&NotionMeta>,
    reports: &mut Vec<Report>,
) -> BTreeMap<Option<PageId>, Vec<usize>> {
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let by_id: BTreeMap<_, _> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| (p.page.id.clone(), i))
        .collect();
    for i in 0..pages.len() {
        let p = &pages[i];
        let parent_id = p
            .parent
            .map(|n| pages[n].page.id.clone())
            .or_else(|| p.page.parent_id.clone())
            .or_else(|| (!p.top_level).then(|| parent.cloned()).flatten());
        pages[i].page.parent_id.clone_from(&parent_id);
        groups.entry(parent_id).or_default().push(i);
    }
    for (parent_id, members) in &mut groups {
        members.sort_by(|&a, &b| pages[a].path.cmp(&pages[b].path));
        if !members.iter().any(|&i| pages[i].page.order_key.is_some()) {
            if let Some(existing) = state
                .pages
                .values()
                .filter(|p| p.parent_id == *parent_id && p.trashed_at.is_none())
                .filter_map(|p| p.order_key.as_deref())
                .max()
            {
                let mut previous = existing.to_owned();
                for &i in members.iter() {
                    if let Some(key) = between(Some(&previous), None) {
                        previous.clone_from(&key);
                        pages[i].page.order_key = Some(key);
                    } else {
                        reports.push(finding(
                            "key_exhausted",
                            format!(
                                "no order key is left after the greatest sibling key; {} has none",
                                pages[i].page.title
                            ),
                        ));
                    }
                }
            } else if let Some(doc) = parent_id.as_ref().and_then(|p| docs.get(p)) {
                let mut found = Vec::new();
                let set: BTreeSet<_> = members.iter().copied().collect();
                let mut seen = BTreeSet::new();
                crate::doc::walk(doc, &mut |node, _| {
                    if node.kind == "pageLink"
                        && let Some(id) = node.attr("id").and_then(Value::as_str)
                        && let Some(&i) = by_id.get(id)
                        && set.contains(&i)
                        && seen.insert(i)
                    {
                        found.push(i);
                    }
                    true
                });
                if !found.is_empty() {
                    found.extend(members.iter().copied().filter(|i| !seen.contains(i)));
                    for (i, key) in found.into_iter().zip(spread(members.len())) {
                        pages[i].page.order_key = Some(key);
                    }
                }
            } else if parent_id.as_ref() == parent
                && let Some(meta) = meta.filter(|m| !m.page_order.is_empty())
            {
                members.sort_by_key(|&i| {
                    pages[i]
                        .notion
                        .as_ref()
                        .and_then(|hex| meta.position(hex))
                        .unwrap_or(usize::MAX)
                });
                for (&i, key) in members.iter().zip(spread(members.len())) {
                    pages[i].page.order_key = Some(key);
                }
            }
        }
        members.sort_by(
            |&a, &b| match (&pages[a].page.order_key, &pages[b].page.order_key) {
                (Some(x), Some(y)) => x.cmp(y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            },
        );
        let existing = state
            .pages
            .values()
            .filter(|p| p.parent_id == *parent_id && p.trashed_at.is_none())
            .count();
        for (rank, &i) in members.iter().enumerate() {
            pages[i].page.order = (rank + existing) as f64;
        }
    }
    groups
}

fn populate_capture(
    pages: &mut [DraftPage<'_>],
    catalog: &Catalog<'_>,
    slots: &BTreeMap<String, BTreeMap<String, String>>,
    layout: &Layout,
    reports: &mut Vec<Report>,
    pending_values: &mut Vec<(usize, String, String)>,
) {
    let mut rows = BTreeMap::new();
    let mut databases = BTreeMap::new();
    for (i, p) in pages.iter_mut().enumerate() {
        if let Some((_, row)) = p.captured {
            rows.insert(row.hex.as_str(), p.page.id.clone());
        }
        if let Some(database) = p.page.database.take() {
            databases.insert(p.page.id.clone(), (i, database));
        }
    }
    let source_columns: BTreeMap<_, BTreeMap<_, _>> = slots
        .iter()
        .map(|(collection, slots)| {
            (
                collection.as_str(),
                slots
                    .iter()
                    .map(|(key, id)| (id.as_str(), key.as_str()))
                    .collect(),
            )
        })
        .collect();
    let targets = link_targets(layout);
    let mut lost: BTreeMap<_, usize> = BTreeMap::new();
    for (i, p) in pages.iter_mut().enumerate() {
        let (db, raw, template) = if let Some((db, row)) = p.captured {
            (db, &row.properties, false)
        } else if let Some((db, t)) = p.template {
            let coll = db.collection_hex();
            p.page.extra.insert(
                "templateFor".into(),
                Value::String(catalog[&coll].1.clone()),
            );
            let Some(raw) = t.block["properties"].as_object() else {
                continue;
            };
            (db, raw, true)
        } else {
            continue;
        };
        let coll = db.collection_hex();
        let (_, dbid) = &catalog[&coll];
        let (_, definition) = &databases[dbid];
        let columns = &source_columns[coll.as_str()];
        for prop in &definition.properties {
            let id = &prop.id;
            let Some(value) = columns.get(id.as_str()).and_then(|key| raw.get(*key)) else {
                continue;
            };
            if prop.kind == PropType::Relation {
                if !template && !prop.is_reverse_relation() {
                    let mut out = Vec::new();
                    for hex in relations(value) {
                        if let Some(target) = rows.get(hex.as_str()).and_then(|id| targets.get(id))
                        {
                            out.push(target.clone());
                        } else {
                            *lost.entry((db.name(), prop.name.clone())).or_default() += 1;
                        }
                    }
                    if !out.is_empty() {
                        p.page.properties.insert(id.clone(), PropValue::List(out));
                    }
                }
                continue;
            }
            match schema::cell(prop, value) {
                Ok(v) if template => {
                    if let Some(value) = write_property(prop, Some(&v)) {
                        p.page.extra.insert(prop.name.clone(), value);
                    }
                }
                Ok(v) if v != PropValue::Null => {
                    p.page.properties.insert(id.clone(), v);
                }
                Err(value) => {
                    p.page
                        .extra
                        .insert(prop.name.clone(), Value::String(value.clone()));
                    pending_values.push((i, prop.name.clone(), value));
                }
                _ => (),
            }
        }
    }
    for (i, database) in databases.into_values() {
        pages[i].page.database = Some(database);
    }
    for ((db, prop), count) in lost {
        reports.push(finding(
            "relation_link_missing",
            format!(
                "{db}: {count} link(s) of {prop} name rows that are not in this import: left out"
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{self, NoNamer};

    #[test]
    fn import_matches_same_title_rows_by_properties_before_rewriting_links() {
        let source = [
            ("DB.csv", "Name,Score\nSame,1\nSame,2"),
            (
                "DB/Same 22222222222222222222222222222222.md",
                "# Same\n\nScore: 1\n\n![p](../x/p.png)",
            ),
            (
                "DB/Same 11111111111111111111111111111111.md",
                "# Same\n\nScore: 2\n\nSecond row",
            ),
            ("x/p.png", "asset"),
            ("y/P.PNG", "unused"),
        ]
        .map(|(path, text)| Entry {
            path: path.into(),
            data: text.as_bytes().into(),
        });
        let mut next = 0;
        let plan = plan_import(
            &WorkspaceState::default(),
            &source,
            None,
            &mut || {
                next += 1;
                format!("p{next}")
            },
            93.0,
        );
        assert_eq!(
            plan.pages
                .iter()
                .map(|p| p.path.as_str())
                .collect::<Vec<_>>(),
            ["DB.md", "DB/Same.md", "DB/Same 2.md"]
        );
        assert_eq!(
            plan.pages[1].properties.values().next(),
            Some(&PropValue::Number(1.0))
        );
        assert_eq!(
            plan.docs[&plan.pages[1].id].children()[0]
                .attr("fileId")
                .and_then(Value::as_str),
            Some("attachments/p.png")
        );
        assert_eq!(
            markdown::serialize(&plan.docs[&plan.pages[2].id], &NoNamer),
            "Second row\n"
        );
        assert_eq!(plan.files[1].path, "attachments/P 2.png");
    }
}
