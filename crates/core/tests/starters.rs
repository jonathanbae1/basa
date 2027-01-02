//! The app starters (`resources/Starters`): every folder is read as the files
//! `page.createFromFolder` takes, and checked as a whole. A starter that fails here would open as a broken database
//! or a page with a dead link once a user chose it, so these checks stand in for opening each one.
//!
//! The checks are functions that return the first problem they find, so the negative controls below can show that a
//! broken starter is refused: a check that nothing fails is no check.

use basa_core::daily::{Date, date_key, parse_date_key};
use basa_core::database::{chart_series, filter_ops_for, visible_rows};
use basa_core::envelope::{self, LIMITS};
use basa_core::formula::{self, Formulas};
use basa_core::markdown::NoResolver;
use basa_core::model::{DatabaseDef, DocNode, PageKind, PageMeta, PropType, PropValue};
use basa_core::page_file::{read_page_text, take_properties};
use basa_core::relink;
use basa_core::starter::{
    Part, Starter, StarterFile, StarterResolver, TEMPLATES_DIR, expand_day_offsets, read_starter,
};
use basa_core::templates::{DateTime, TemplateValues, fill_bytes};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use unicode_normalization::{is_nfc, is_nfd};

const TODAY: &str = "2026-11-15";
const CATEGORIES: &[&str] = &["Personal", "Work", "Home"];
/// Names that belong to the user's own data and never to a shipped starter.
const PERSONAL: &[&str] = &[
    "Korea",
    "Europe",
    "KST",
    "juwon",
    "basa-private",
    "ENHANS",
    "TiDB",
    "OpenAI",
    "Legora",
    "Sierra",
    "Medility",
];

fn starters_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/Starters")
}

struct Folder {
    name: String,
    files: Vec<StarterFile>,
    meta: Value,
}

fn collect(dir: &Path, base: &Path, files: &mut Vec<StarterFile>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let relative = path
            .strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            collect(&path, base, files);
        } else if relative == "starter.json" {
            // The manifest is not a starter file.
        } else if relative.ends_with(".md") {
            files.push(StarterFile {
                path: relative,
                text: std::fs::read_to_string(&path).unwrap(),
            });
        } else {
            panic!("{} is neither a page nor starter.json", path.display());
        }
    }
}

fn folders() -> Vec<Folder> {
    let mut names: Vec<_> = std::fs::read_dir(starters_dir())
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    names.sort_by_key(std::fs::DirEntry::file_name);
    names
        .into_iter()
        .map(|entry| {
            let path = entry.path();
            assert!(
                path.is_dir(),
                "{} is a file: a starter is a folder",
                path.display()
            );
            let mut files = Vec::new();
            collect(&path, &path, &mut files);
            let meta = serde_json::from_str(
                &std::fs::read_to_string(path.join("starter.json"))
                    .unwrap_or_else(|_| panic!("{} has no starter.json", path.display())),
            )
            .unwrap();
            Folder {
                name: entry.file_name().to_string_lossy().into_owned(),
                files,
                meta,
            }
        })
        .collect()
}

fn today() -> Date {
    parse_date_key(TODAY).unwrap()
}

/// A page as the vault writes it for a row: day offsets expanded, then the placeholders filled.
fn filled(text: &str, title: &str) -> String {
    let values = TemplateValues {
        title: title.into(),
        date: DateTime {
            date: today(),
            hour: 9,
            minute: 0,
            second: 0,
        },
    };
    String::from_utf8(fill_bytes(
        expand_day_offsets(text, today()).as_bytes(),
        &values,
    ))
    .unwrap()
}

fn kind_name(kind: PropType) -> String {
    serde_json::to_value(kind)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// A database definition's own problems: its views, filters, formulas and options.
fn check_database(db: &DatabaseDef) -> Result<(), String> {
    if db
        .description
        .as_deref()
        .is_none_or(|d| d.trim().is_empty())
    {
        return Err("no description".into());
    }
    if db.views.len() < 2 {
        return Err(format!(
            "{} view(s): a starter has at least two",
            db.views.len()
        ));
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for prop in &db.properties {
        if !ids.insert(prop.id.clone()) {
            return Err(format!("property id {} twice", prop.id));
        }
        if !names.insert(prop.name.to_lowercase()) {
            return Err(format!("property name {} twice", prop.name));
        }
        if [
            "id",
            "order",
            "title",
            "favorite",
            "icon",
            "kind",
            "tags",
            "cover",
            "templateFor",
        ]
        .contains(&prop.name.to_lowercase().as_str())
        {
            return Err(format!("property name {} is a reserved key", prop.name));
        }
        match prop.kind {
            PropType::Select | PropType::MultiSelect => {
                let option_ids: BTreeSet<_> = prop.options.iter().map(|o| &o.id).collect();
                if prop.options.is_empty() || option_ids.len() != prop.options.len() {
                    return Err(format!("{}: options are missing or repeat", prop.name));
                }
            }
            PropType::Formula => {
                let expression = prop.formula.as_deref().unwrap_or("");
                formula::check(expression, db)
                    .map_err(|e| format!("formula of {}: {e:?}", prop.name))?;
                if !["checkbox", "number", "text", "date"]
                    .contains(&prop.result.as_deref().unwrap_or(""))
                {
                    return Err(format!("{}: a formula says what it gives", prop.name));
                }
            }
            _ => {}
        }
    }
    let known = |id: &str| db.properties.iter().any(|p| p.id == id);
    let mut view_ids = BTreeSet::new();
    for view in &db.views {
        let at = |what: &str| format!("view {}: {what}", view.name);
        if !view_ids.insert(&view.id) {
            return Err(at("id twice"));
        }
        if ![
            "table", "board", "calendar", "list", "gallery", "chart", "timeline",
        ]
        .contains(&view.kind.as_str())
        {
            return Err(at("unknown type"));
        }
        if view.kind == "timeline" {
            for (end, id) in [("start", &view.date_prop), ("end", &view.end_prop)] {
                let date = id
                    .as_deref()
                    .and_then(|id| db.properties.iter().find(|p| p.id == id));
                if !date.is_some_and(|p| p.kind == PropType::Date) {
                    return Err(at(&format!(
                        "a timeline needs a date property for its {end}"
                    )));
                }
            }
        }
        for id in view.properties.iter().flatten().chain(&view.hidden) {
            if !known(id) {
                return Err(at(&format!("shows {id}, which is no property")));
            }
        }
        for sort in &view.sorts {
            if !known(&sort.prop) && !["title", "created", "updated"].contains(&sort.prop.as_str())
            {
                return Err(at(&format!("sorts by {}", sort.prop)));
            }
            if !["asc", "desc"].contains(&sort.dir.as_str()) {
                return Err(at("sort direction"));
            }
        }
        if let Some(by) = &view.group_by {
            let Some(prop) = db.properties.iter().find(|p| &p.id == by) else {
                return Err(at(&format!("groupBy {by} is no property")));
            };
            if !matches!(
                prop.kind,
                PropType::Select | PropType::MultiSelect | PropType::Checkbox
            ) {
                return Err(at("groups by a property that has no columns"));
            }
            for option in view.group_order.iter().flatten().chain(&view.group_hidden) {
                if !option.is_empty() && !prop.options.iter().any(|o| &o.id == option) {
                    return Err(at(&format!(
                        "names the column {option}, which is no option of {}",
                        prop.name
                    )));
                }
            }
        }
        if view.kind == "board" && view.group_by.is_none() {
            return Err(at("a board groups by something"));
        }
        if view.kind == "calendar" {
            let date = view
                .date_prop
                .as_deref()
                .and_then(|id| db.properties.iter().find(|p| p.id == id));
            if !date.is_some_and(|p| p.kind == PropType::Date) {
                return Err(at("a calendar needs a date property"));
            }
        }
        if view.filters.len() > 1
            && view
                .filter_mode
                .as_deref()
                .is_some_and(|mode| !["and", "or"].contains(&mode))
        {
            return Err(at("filter mode"));
        }
        for rule in &view.filters {
            let Some(prop) = db.properties.iter().find(|p| p.id == rule.prop) else {
                return Err(at(&format!("filters on {}", rule.prop)));
            };
            // a formula is compared as what it gives
            let effective = match (prop.kind, prop.result.as_deref()) {
                (PropType::Formula, Some(result)) => {
                    if result == "checkbox" {
                        "checkbox".to_owned()
                    } else {
                        result.to_owned()
                    }
                }
                (kind, _) => kind_name(kind),
            };
            if !filter_ops_for(&effective).contains(&rule.op.as_str()) {
                return Err(at(&format!(
                    "{} is not a filter for a {effective}",
                    rule.op
                )));
            }
            if let Some(relative) = &rule.relative
                && ![
                    "today",
                    "tomorrow",
                    "yesterday",
                    "weekAgo",
                    "weekAhead",
                    "monthAgo",
                    "monthAhead",
                ]
                .contains(&relative.as_str())
            {
                return Err(at(&format!("relative {relative}")));
            }
            if matches!(prop.kind, PropType::Select | PropType::MultiSelect)
                && ["is", "isNot"].contains(&rule.op.as_str())
            {
                let PropValue::Text(option) = &rule.value else {
                    return Err(at(&format!("a rule on {} names no option", prop.name)));
                };
                if !prop.options.iter().any(|o| &o.id == option) {
                    return Err(at(&format!("{} has no option {option}", prop.name)));
                }
            }
        }
    }
    Ok(())
}

/// The sample rows of a database starter as the index would hold them. A value that is not an option of its property,
/// a key that is no property and a date that is no date are refused: the index would add an option, keep the key as an
/// unread value or show the text.
fn rows_of(starter: &Starter, db: &DatabaseDef, part: Part) -> Result<Vec<PageMeta>, String> {
    let mut rows = Vec::new();
    for (n, page) in starter
        .pages
        .iter()
        .filter(|page| page.part == part)
        .enumerate()
    {
        let name = Path::new(&page.path)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let text = filled(&page.text, &starter.root_stem);
        let read = read_page_text(&text);
        if read.error.is_some() {
            return Err(format!("{}: frontmatter", page.path));
        }
        let mut meta = PageMeta::new(format!("row{n}"), Some("db".into()), page.path.clone());
        read.apply_to(&mut meta, &name);
        meta.extra.shift_remove("templateFor");
        let mut counter = 0;
        let mut read_db = db.clone();
        take_properties(
            &mut read_db,
            &mut meta.extra,
            &mut meta.properties,
            &mut || {
                counter += 1;
                format!("added-{counter}")
            },
        );
        for (before, after) in db.properties.iter().zip(&read_db.properties) {
            if before.options.len() != after.options.len() {
                let added: Vec<_> = after.options[before.options.len()..]
                    .iter()
                    .map(|o| o.name.as_str())
                    .collect();
                return Err(format!(
                    "{}: {} is not an option of {}",
                    page.path,
                    added.join(", "),
                    before.name
                ));
            }
        }
        if !meta.extra.is_empty() {
            let keys: Vec<_> = meta.extra.keys().collect();
            return Err(format!(
                "{}: {keys:?} are not properties, or hold a value the property cannot read",
                page.path
            ));
        }
        // a day that exists: `parse_date_key` carries an overflow into the next month, so it is compared with itself
        let is_day = |day: &str| parse_date_key(day).is_some_and(|date| date_key(date) == day);
        for prop in db.properties.iter().filter(|p| p.kind == PropType::Date) {
            if let Some(PropValue::Text(value)) = meta.properties.get(&prop.id)
                && !value.split('/').all(is_day)
            {
                return Err(format!(
                    "{}: {value:?} is not a day or a range of days",
                    page.path
                ));
            }
        }
        rows.push(meta);
    }
    Ok(rows)
}

/// Every view shows something, and every formula gives a value, for the rows of the starter.
fn check_rows(db: &DatabaseDef, rows: &[PageMeta]) -> Result<(), String> {
    let fx = Formulas::new(db, TODAY);
    for prop in db.properties.iter().filter(|p| p.kind == PropType::Formula) {
        for row in rows {
            fx.value(row, prop)
                .map_err(|e| format!("formula {} on {}: {e:?}", prop.name, row.title))?;
        }
    }
    for view in &db.views {
        let shown = visible_rows(rows, view, db, TODAY);
        if view.kind == "chart" {
            let series = chart_series(view, db, rows, TODAY)?;
            if series.points.is_empty() {
                return Err(format!("view {} has no chart points", view.name));
            }
        }
        let dated = match (view.kind.as_str(), &view.date_prop) {
            ("calendar", Some(date)) => shown
                .iter()
                .filter(|row| row.properties.contains_key(date))
                .count(),
            _ => shown.len(),
        };
        if dated == 0 {
            return Err(format!("view {} shows no sample row", view.name));
        }
    }
    Ok(())
}

fn node_kinds(node: &DocNode, kinds: &mut BTreeSet<String>) {
    kinds.insert(node.kind.clone());
    for child in node.children() {
        node_kinds(child, kinds);
    }
}

/// A page of a starter parses to a block tree and keeps no raw HTML block (a toggle, a column or a callout that the
/// parser did not recognise would be one).
fn page_kinds(text: &str) -> Result<BTreeSet<String>, String> {
    let page = envelope::parse_page(text.as_bytes(), &NoResolver, LIMITS);
    if let Some(reason) = page.read_only {
        return Err(format!("read-only: {reason:?}"));
    }
    let mut kinds = BTreeSet::new();
    let doc = page.doc.as_ref().ok_or("no block tree")?;
    let warnings = basa_core::rich_blocks::warnings(doc);
    if !warnings.is_empty() {
        return Err(warnings.join("; "));
    }
    node_kinds(doc, &mut kinds);
    if kinds.contains("rawBlock") || kinds.contains("htmlInline") {
        return Err("raw HTML: markup the editor does not know".into());
    }
    Ok(kinds)
}

/// `word` in `text` not inside a longer word ("Korea" is a name, "Korean" a cuisine).
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The links a page's text writes between pages: `[[target|alias]]` and `[label](path.md#anchor)`, by the target as written.
fn written_links(text: &str) -> BTreeSet<String> {
    let mut links = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("[[") {
        let tail = &rest[at + 2..];
        let Some(end) = tail.find("]]") else { break };
        links.insert(format!(
            "wiki:{}",
            tail[..end].split('|').next().unwrap_or("").trim()
        ));
        rest = &tail[end + 2..];
    }
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let tail = &rest[at + 2..];
        let Some(end) = tail.find(')') else { break };
        let destination = &tail[..end];
        if !destination.contains("://")
            && destination
                .split('#')
                .next()
                .is_some_and(|path| path.ends_with(".md"))
        {
            links.insert(format!("path:{destination}"));
        }
        rest = &tail[end + 1..];
    }
    links
}

/// Every link between pages that a page of the starter writes names a page of the starter. A Markdown link with a
/// space in its destination is not a link at all (it needs `%20`), which is how such a mistake shows here.
fn check_links(starter: &Starter) -> Result<(), String> {
    for page in &starter.pages {
        let dir = Path::new(&page.path)
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("");
        let resolver = StarterResolver::new(starter, dir);
        let parsed = envelope::parse_page(page.text.as_bytes(), &resolver, LIMITS);
        let before = relink::capture(&parsed, page.text.as_bytes(), &resolver, None)
            .map_err(|e| format!("{}: {e}", page.path))?;
        let (resolved, written) = (
            before.pages().count(),
            written_links(&read_page_text(&page.text).body).len(),
        );
        if resolved != written {
            return Err(format!(
                "{}: writes {written} link(s) to pages and {resolved} name a page of the starter",
                page.path
            ));
        }
    }
    Ok(())
}

fn check_folder(folder: &Folder) -> Result<Starter, String> {
    let Value::Object(meta) = &folder.meta else {
        return Err("starter.json is not an object".into());
    };
    let category = meta.get("category").and_then(Value::as_str).unwrap_or("");
    if !CATEGORIES.contains(&category) {
        return Err(format!("category {category:?}"));
    }
    let summary = meta.get("summary").and_then(Value::as_str).unwrap_or("");
    if summary.len() < 20 || summary.chars().count() > 190 || !summary.ends_with('.') {
        return Err(format!("summary {summary:?} is one sentence of a card"));
    }
    if meta.get("order").and_then(Value::as_u64).is_none() {
        return Err("order is a whole number".into());
    }
    let starter = read_starter(&folder.files).map_err(|e| format!("{e:?}"))?;
    check_links(&starter)?;
    if starter.root_stem != folder.name {
        return Err(format!(
            "the root {} is not named like its folder",
            starter.root_stem
        ));
    }
    let root = starter.root();
    let read = read_page_text(&root.text);
    if read.icon.is_none() || read.title.is_none() {
        return Err("the root has a title and an icon".into());
    }
    for file in &folder.files {
        // Finder can decompose paths on copy, breaking the Mac app's signed resource seal.
        if !is_nfc(&file.path) || !is_nfd(&file.path) {
            return Err(format!(
                "{} changes under Unicode normalization; keep the display name in title:",
                file.path
            ));
        }
        for personal in PERSONAL {
            if has_word(&file.text, personal) || has_word(&file.path, personal) {
                return Err(format!("{} names {personal}", file.path));
            }
        }
        page_kinds(&filled(&file.text, &folder.name)).map_err(|e| format!("{}: {e}", file.path))?;
    }
    if root.is_database {
        let db = read.database.ok_or("a database without a definition")?;
        check_database(&db)?;
        let rows = rows_of(&starter, &db, Part::Below)?;
        if !(4..=8).contains(&rows.len()) {
            return Err(format!("{} sample rows: four to eight", rows.len()));
        }
        let templates: Vec<_> = starter
            .pages
            .iter()
            .filter(|p| p.part == Part::Template)
            .collect();
        if !(1..=2).contains(&templates.len()) || templates.iter().any(|t| t.template_for.is_none())
        {
            return Err("one or two templates, each of the database".into());
        }
        rows_of(&starter, &db, Part::Template)?;
        check_rows(&db, &rows)?;
    } else {
        // a page starter is made of real blocks
        let mut all = BTreeSet::new();
        for page in &starter.pages {
            all.extend(page_kinds(&filled(&page.text, &folder.name))?);
        }
        let blocks = [
            "callout",
            "details",
            "columns",
            "taskList",
            "horizontalRule",
        ];
        let found: Vec<_> = blocks.iter().filter(|kind| all.contains(**kind)).collect();
        if found.len() < 4 || !all.contains("heading") {
            return Err(format!(
                "a page starter has callouts, toggles, columns, to-dos and dividers; it has {found:?}"
            ));
        }
    }
    Ok(starter)
}

fn load(name: &str) -> Folder {
    folders()
        .into_iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no starter {name}"))
}

fn database_of(folder: &Folder) -> DatabaseDef {
    read_page_text(
        &folder
            .files
            .iter()
            .find(|f| f.path == format!("{0}.md", folder.name))
            .unwrap()
            .text,
    )
    .database
    .unwrap()
}

#[test]
fn every_starter_folder_is_a_valid_starter() {
    let all = folders();
    assert_eq!(
        all.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        [
            "CRM",
            "Daily journal",
            "Habit tracker",
            "Job tracker",
            "Meeting notes",
            "Personal budget",
            "Project brief",
            "Reading list",
            "Recipe book",
            "Roadmap",
            "Travel planner",
        ]
    );
    let mut orders = BTreeSet::new();
    let mut categories = BTreeSet::new();
    let (mut databases, mut pages) = (0, 0);
    for folder in &all {
        let starter = check_folder(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.name));
        let order = folder.meta["order"].as_u64().unwrap();
        assert!(
            orders.insert(order),
            "{}: order {order} is another starter's",
            folder.name
        );
        categories.insert(folder.meta["category"].as_str().unwrap().to_owned());
        if starter.root().is_database {
            databases += 1;
        } else {
            pages += 1;
        }
    }
    assert_eq!(
        categories.len(),
        CATEGORIES.len(),
        "{categories:?}: every category has a starter"
    );
    assert_eq!((databases, pages), (9, 2));
}

#[test]
fn crm_keeps_the_accent_in_the_contact_name_after_installation() {
    let mut crm = load("CRM");
    let starter = check_folder(&crm).unwrap();
    let rows = rows_of(&starter, &database_of(&crm), Part::Below).unwrap();
    let contact = rows.iter().find(|r| r.title == "Inés Mora").unwrap();
    let index = crm
        .files
        .iter()
        .position(|f| f.path == contact.path)
        .unwrap();
    for name in ["Inés Mora", "Ine\u{301}s Mora"] {
        crm.files[index].path = format!("CRM/{name}.md");
        assert!(matches!(check_folder(&crm), Err(e) if e.contains("Unicode normalization")));
    }
}

#[test]
fn reading_templates_and_project_decisions_belong_to_their_starter() {
    let reading = load("Reading list");
    let starter = read_starter(&reading.files).unwrap();
    let templates: Vec<&str> = starter
        .pages
        .iter()
        .filter(|p| p.part == Part::Template)
        .map(|p| p.path.as_str())
        .collect();
    assert_eq!(
        templates,
        ["Templates/Fiction.md", "Templates/Nonfiction.md"]
    );
    assert!(
        starter
            .pages
            .iter()
            .filter(|p| p.part == Part::Template)
            .all(|p| p.template_for.as_deref() == Some("Reading list.md"))
    );
    // the starters with sub-pages and links between them
    let brief = read_starter(&load("Project brief").files).unwrap();
    assert!(
        brief
            .pages
            .iter()
            .any(|p| p.part == Part::Below && p.path.ends_with("Decision log.md"))
    );
}

#[test]
fn a_database_starter_makes_a_page_of_each_view_kind_the_gallery_promises() {
    let mut kinds = BTreeSet::new();
    let mut types = BTreeSet::new();
    for folder in folders() {
        let root = read_page_text(
            &folder
                .files
                .iter()
                .find(|f| f.path == format!("{}.md", folder.name))
                .unwrap()
                .text,
        );
        if root.kind != Some(PageKind::Database) {
            continue;
        }
        let db = root.database.unwrap();
        kinds.extend(db.views.iter().map(|v| v.kind.clone()));
        types.extend(db.properties.iter().map(|p| kind_name(p.kind)));
    }
    for view in ["table", "board", "calendar", "list", "gallery", "chart"] {
        assert!(kinds.contains(view), "no starter has a {view} view");
    }
    for prop in [
        "text",
        "number",
        "select",
        "multiSelect",
        "date",
        "checkbox",
        "url",
        "relation",
        "formula",
        "created",
        "edited",
    ] {
        assert!(types.contains(prop), "no starter has a {prop} property");
    }
}

#[test]
fn expense_chart_excludes_income_and_pending_bills_and_walks_land_on_the_right_days() {
    let points = |name, kind| {
        let folder = load(name);
        let db = database_of(&folder);
        let starter = read_starter(&folder.files).unwrap();
        let rows = rows_of(&starter, &db, Part::Below).unwrap();
        let view = &db.views[0];
        assert_eq!(view.chart.as_ref().unwrap().kind, kind);
        chart_series(view, &db, &rows, TODAY).unwrap().points
    };
    let spending = points("Personal budget", "donut");
    for (category, total) in [
        ("Food", 35.0),
        ("Home", 420.0),
        ("Transport", 36.0),
        ("Leisure", 12.0),
    ] {
        let point = spending.iter().find(|p| p.label == category).unwrap();
        assert_eq!(point.value, PropValue::Number(total), "{category}");
    }
    assert_eq!(spending.len(), 4);
    let walks = points("Habit tracker", "calendar");
    assert_eq!(walks.len(), 7);
    let today = walks
        .iter()
        .find(|p| p.key.as_deref() == Some(TODAY))
        .unwrap();
    assert_eq!(today.value, PropValue::Number(11.0));
}

#[test]
fn saved_shortlists_exclude_unrelated_rows_after_frontmatter_normalization() {
    for (name, view_id, count) in [
        ("Daily journal", "keep", 2),
        ("Personal budget", "bills", 1),
        ("Habit tracker", "short", 2),
        ("Reading list", "reading", 2),
        ("Reading list", "notes", 1),
        ("Recipe book", "quick", 3),
        ("Travel planner", "todo", 2),
        ("Job tracker", "prep", 1),
        ("Job tracker", "open", 5),
        ("CRM", "today", 3),
    ] {
        let folder = load(name);
        let db = database_of(&folder);
        let starter = read_starter(&folder.files).unwrap();
        let rows = rows_of(&starter, &db, Part::Below).unwrap();
        let view = db.views.iter().find(|v| v.id == view_id).unwrap();
        let shown = visible_rows(&rows, view, &db, TODAY);
        assert_eq!(shown.len(), count, "{name}: {}", view.name);
    }
}

// ---- negative controls: the checks above refuse what they are for

fn first_error(result: Result<(), String>) -> String {
    result.expect_err("the check let a broken starter through")
}

#[test]
fn a_database_with_a_broken_view_formula_or_filter_is_refused() {
    let good = database_of(&load("Job tracker"));
    assert_eq!(check_database(&good), Ok(()));
    let mutated = |change: &dyn Fn(&mut DatabaseDef)| {
        let mut db = good.clone();
        change(&mut db);
        first_error(check_database(&db))
    };
    assert!(mutated(&|db| db.views.truncate(1)).contains("at least two"));
    assert!(mutated(&|db| db.views[0].group_by = Some("nope".into())).contains("groupBy nope"));
    assert!(
        mutated(&|db| db.views[0]
            .group_order
            .as_mut()
            .unwrap()
            .push("ghost".into()))
        .contains("ghost")
    );
    assert!(
        mutated(&|db| db.views[1].properties.as_mut().unwrap().push("nope".into()))
            .contains("nope")
    );
    assert!(mutated(&|db| db.views[1].sorts[0].prop = "nope".into()).contains("sorts by nope"));
    assert!(
        mutated(&|db| db.views[2].filters[0].value = PropValue::Text("no-such-option".into()))
            .contains("no-such-option")
    );
    assert!(mutated(&|db| db.views[2].filters[0].prop = "nope".into()).contains("filters on nope"));
    assert!(mutated(&|db| db.views[2].filters[0].op = "checked".into()).contains("not a filter"));
    assert!(
        mutated(&|db| db.views[3].date_prop = Some("status".into()))
            .contains("calendar needs a date")
    );
    assert!(mutated(&|db| db.views[3].date_prop = None).contains("calendar needs a date"));
    assert!(mutated(&|db| db.views[1].id = db.views[0].id.clone()).contains("id twice"));
    assert!(mutated(&|db| db.properties[1].id = db.properties[0].id.clone()).contains("twice"));
    assert!(mutated(&|db| db.properties[1].name = "STATUS".into()).contains("twice"));
    assert!(mutated(&|db| db.properties[0].name = "Title".into()).contains("reserved"));
    assert!(mutated(&|db| db.properties[0].options.clear()).contains("options"));
    assert!(mutated(&|db| db.description = Some("  ".into())).contains("no description"));
    let formula = |expression: &str| {
        mutated(&|db| {
            db.properties
                .iter_mut()
                .find(|p| p.kind == PropType::Formula)
                .unwrap()
                .formula = Some(expression.into());
        })
    };
    assert!(formula("noSuchFunction(1)").contains("formula of Days left"));
    assert!(formula("prop(\"No such column\")").contains("formula of Days left"));
    assert!(formula("if(").contains("formula of Days left"));
    assert!(
        mutated(&|db| db
            .properties
            .iter_mut()
            .find(|p| p.kind == PropType::Formula)
            .unwrap()
            .result = None)
        .contains("what it gives")
    );
}

#[test]
fn sample_rows_with_an_unknown_option_a_stray_key_or_a_bad_date_are_refused() {
    let tracker = load("Job tracker");
    let db = database_of(&tracker);
    let rows = |change: &dyn Fn(&mut Vec<StarterFile>)| {
        let mut folder = Folder {
            name: tracker.name.clone(),
            files: tracker.files.clone(),
            meta: tracker.meta.clone(),
        };
        change(&mut folder.files);
        let starter = read_starter(&folder.files).unwrap();
        rows_of(&starter, &db, Part::Below)
    };
    assert_eq!(rows(&|_| {}).map(|r| r.len()), Ok(6));
    let edit_row = |files: &mut Vec<StarterFile>, from: &str, to: &str| {
        let row = files
            .iter_mut()
            .find(|f| f.path == "Job tracker/Arc Press.md")
            .unwrap();
        assert!(row.text.contains(from), "{from}");
        row.text = row.text.replace(from, to);
    };
    assert!(
        rows(&|f| edit_row(f, "Status: \"Interview\"", "Status: \"Almost\""))
            .unwrap_err()
            .contains("Almost is not an option of Status")
    );
    assert!(
        rows(&|f| edit_row(f, "Role: ", "Roel: "))
            .unwrap_err()
            .contains("not properties")
    );
    assert!(
        rows(&|f| edit_row(f, "\"{{date+2}}\"", "\"next spring\""))
            .unwrap_err()
            .contains("not properties, or hold a value")
    );
    assert!(rows(&|f| edit_row(f, "\"{{date+2}}\"", "\"2026-13-45\"")).is_err());
}

#[test]
fn a_view_that_shows_no_sample_row_and_a_formula_that_cannot_be_computed_are_refused() {
    let tracker = load("Job tracker");
    let db = database_of(&tracker);
    let starter = read_starter(&tracker.files).unwrap();
    let rows = rows_of(&starter, &db, Part::Below).unwrap();
    assert_eq!(check_rows(&db, &rows), Ok(()));
    // The pipeline still has all its cards, but none qualify for the interview list.
    let applied: Vec<PageMeta> = rows
        .iter()
        .cloned()
        .map(|mut row| {
            row.properties
                .insert("status".into(), PropValue::Text("applied".into()));
            row
        })
        .collect();
    assert!(first_error(check_rows(&db, &applied)).contains("view Interviews shows no sample row"));
    // a formula that reads a property the row cannot give is an error on that row
    let mut broken = db.clone();
    broken
        .properties
        .iter_mut()
        .find(|p| p.kind == PropType::Formula)
        .unwrap()
        .formula = Some("dateBetween(prop(\"Deadline\"), now(), 2)".into());
    assert!(first_error(check_rows(&broken, &rows)).contains("formula Days left"));
}

#[test]
fn a_folder_with_a_wrong_template_a_missing_root_a_personal_name_or_plain_text_is_refused() {
    let tracker = load("Job tracker");
    let with = |change: &dyn Fn(&mut Folder)| {
        let mut folder = Folder {
            name: tracker.name.clone(),
            files: tracker.files.clone(),
            meta: tracker.meta.clone(),
        };
        change(&mut folder);
        check_folder(&folder).expect_err("the check let a broken starter through")
    };
    assert!(
        check_folder(&Folder {
            name: tracker.name.clone(),
            files: tracker.files.clone(),
            meta: tracker.meta.clone()
        })
        .is_ok()
    );
    // a template of a row is not a template of the database
    let wrong = with(&|f| {
        let template = f
            .files
            .iter_mut()
            .find(|file| file.path.starts_with("Templates/"))
            .unwrap();
        template.text = template
            .text
            .replace("Job tracker.md", "Job tracker/Arc Press.md");
    });
    assert!(wrong.contains("starter_template_for"), "{wrong}");
    assert!(
        with(&|f| f.files.retain(|file| file.path != "Job tracker.md")).contains("starter_root")
    );
    assert!(with(&|f| f.name = "Other name".into()).contains("not named like its folder"));
    assert!(with(&|f| f.files[1].text.push_str("\nWorks at OpenAI.\n")).contains("OpenAI"));
    assert!(with(&|f| f.meta["category"] = Value::String("Nonsense".into())).contains("category"));
    assert!(with(&|f| f.meta["summary"] = Value::String("Too short".into())).contains("summary"));
    assert!(with(&|f| f.meta["order"] = Value::String("1".into())).contains("order"));
    // more than eight rows, and fewer than four
    let many = with(&|f| {
        for n in 0..4 {
            f.files.push(StarterFile {
                path: format!("Job tracker/Extra {n}.md"),
                text: "x".into(),
            });
        }
    });
    assert!(many.contains("sample rows"), "{many}");
    assert!(
        with(&|f| f
            .files
            .retain(|file| !file.path.starts_with("Job tracker/Arc")
                && !file.path.starts_with("Job tracker/Glasshouse")
                && !file.path.starts_with("Job tracker/Pebble")))
        .contains("sample rows")
    );
    // a third template
    let third = with(&|f| {
        let text = f
            .files
            .iter()
            .find(|file| file.path.starts_with(&format!("{TEMPLATES_DIR}/")))
            .unwrap()
            .text
            .clone();
        for n in 0..2 {
            f.files.push(StarterFile {
                path: format!("Templates/Copy {n}.md"),
                text: text.clone(),
            });
        }
    });
    assert!(third.contains("one or two templates"), "{third}");
}

#[test]
fn a_page_starter_without_real_blocks_and_a_raw_html_block_are_refused() {
    let notes = load("Meeting notes");
    assert!(check_folder(&notes).is_ok());
    let plain = Folder {
        name: notes.name.clone(),
        files: vec![StarterFile {
            path: "Meeting notes.md".into(),
            text: "---\ntitle: \"Meeting notes\"\nicon: \"📝\"\n---\n# Heading\n\nJust text.\n"
                .into(),
        }],
        meta: notes.meta.clone(),
    };
    assert!(
        check_folder(&plain)
            .unwrap_err()
            .contains("callouts, toggles, columns")
    );
    // markup the editor does not know is raw HTML, inline or a block
    for html in [
        "<marquee>not a block</marquee>\n\ntext\n",
        "<audio src=\"a.mp3\"></audio>\n\ntext\n",
    ] {
        let raw = page_kinds(html);
        assert!(raw.is_err(), "{html}: {raw:?}");
    }
    // the blocks of the starters themselves are not raw HTML
    assert!(page_kinds("<details>\n<summary>T</summary>\n\nbody\n\n</details>\n\n<div data-columns>\n<div data-column>\n\nx\n\n</div>\n</div>\n").is_ok());
}

#[test]
fn a_link_that_names_no_page_of_the_starter_is_refused() {
    let page = |name: &str, body: &str| StarterFile {
        path: name.into(),
        text: format!("---\nicon: \"x\"\n---\n{body}\n"),
    };
    let starter = |body: &str| {
        read_starter(&[
            page("Hub.md", ""),
            page("Hub/Sub page.md", body),
            page("Hub/Other.md", ""),
        ])
        .unwrap()
    };
    // names that resolve: a bare name, a path from the starter's root, a relative path with the space encoded
    assert_eq!(
        check_links(&starter(
            "[[Other]] [[Hub/Other]] [[Hub]] [a](Other.md) [b](../Hub.md) [c](Sub%20page.md)"
        )),
        Ok(())
    );
    // a space in a Markdown destination is no link; a name that is no page; a path that is no page
    assert!(first_error(check_links(&starter("[a](Hub/Other page.md)"))).contains("writes 1 link"));
    assert!(first_error(check_links(&starter("[a](Sub page.md)"))).contains("writes 1 link"));
    assert!(first_error(check_links(&starter("[[Ghost]]"))).contains("writes 1 link"));
    assert!(first_error(check_links(&starter("[a](Ghost.md)"))).contains("writes 1 link"));
    assert!(
        first_error(check_links(&starter("[[Other]] and [[Ghost]]"))).contains("writes 2 link")
    );
}
