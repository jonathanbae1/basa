//! The template commands of the bridge's `Command` union: `page.createFromTemplate`,
//! `page.saveAsTemplate`, `page.createTemplate` and `page.createFromFolder`.
//! Coordinated template and starter operations copy or fill pages and expand their date, time
//! and title fields. The planner identifies the vault operation; the reducer
//! projects its index effect into the editor’s overlay.
//!
//! A template with `templateFor: <database id>` in its frontmatter belongs to that database. Its other
//! frontmatter keys, named like the database's properties, are the values a row made from it gets: the
//! row is a copy of the file and the index reads those keys as properties once the file is in the
//! database's folder. `{{title}}`, `{{date}}` and `{{time}}` (`templates::fill_bytes`) are filled in
//! the body and in the strings of the frontmatter of every copied page.

use crate::commands::{Command, PageFiles, Planned, normalize_title};
use crate::database::row_ids;
use crate::model::{DatabaseDef, PageId, PageKind, PageMeta, PropType, WorkspaceState};
use crate::ops::{RejectCode, Rejection, WriteRequest};
use crate::page_file::{read_page_text, take_properties};
use crate::starter::{Starter, expand_day_offsets, read_starter, read_starter_for_copy};
use crate::templates::{
    TEMPLATES_TITLE, TemplateValues, fill_bytes, fill_template, local_date_time,
};
use crate::tree::{Pages, children_of, is_descendant_of, live_pages};
use crate::vault_paths::{
    basename, is_in_trash, is_page_file, join_path, safe_file_name, strip_extension,
};
use serde_json::{Map, Value};

fn reject(code: RejectCode, reason: &str, message: &str) -> Rejection {
    Rejection::new(code, reason, message)
}

fn required<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    pages
        .get(id)
        .ok_or_else(|| reject(RejectCode::NotFound, "not_found", "page not found"))
}

/// The folder of a page's subpages (as `tree_commands::folder_of`).
fn folder_of(page: &PageMeta) -> &str {
    if is_page_file(&page.path) {
        strip_extension(&page.path)
    } else {
        &page.path
    }
}

fn values_at(now: f64, tz_offset_minutes: Option<i32>, title: &str) -> TemplateValues {
    TemplateValues {
        title: title.to_owned(),
        date: local_date_time(now, tz_offset_minutes.unwrap_or(0)),
    }
}

/// A title that is one line, or `Untitled` when nothing is left.
fn title_or_untitled(title: &str) -> String {
    let title = normalize_title(title);
    if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title
    }
}

fn templates_page(pages: &Pages) -> Option<&PageMeta> {
    live_pages(pages)
        .into_iter()
        .find(|p| p.kind == PageKind::Templates && p.parent_id.is_none())
}

fn check_new_id(pages: &Pages, id: &str) -> Result<(), Rejection> {
    if !crate::page_file::is_valid_id(id) {
        return Err(reject(RejectCode::Invalid, "invalid_id", "invalid page id"));
    }
    if pages.contains_key(id) {
        return Err(reject(
            RejectCode::Exists,
            "exists",
            "page id already exists",
        ));
    }
    Ok(())
}

/// A page that may be copied as a template or from one.
fn check_source<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    let page = required(pages, id)?;
    if page.trashed_at.is_some() || is_in_trash(&page.path) {
        return Err(reject(
            RejectCode::Invalid,
            "in_trash",
            "a page in the trash is not copied",
        ));
    }
    match page.kind {
        PageKind::Journal => {
            return Err(reject(
                RejectCode::Invalid,
                "journal",
                "the journal is not copied",
            ));
        }
        PageKind::Canvas => {
            return Err(reject(
                RejectCode::Invalid,
                "canvas",
                "a canvas is not copied",
            ));
        }
        PageKind::Templates => {
            return Err(reject(
                RejectCode::Invalid,
                "templates_page",
                "the Templates page is not copied",
            ));
        }
        PageKind::Page | PageKind::Database => {}
    }
    if page.daily_date.is_some() {
        return Err(reject(
            RejectCode::Invalid,
            "daily_note",
            "a daily note is not copied",
        ));
    }
    Ok(page)
}

/// The page a copy goes under; `None` is the top level. Not a page in the trash, not a canvas and not
/// the page being copied or anything below it.
fn check_parent<'a>(
    pages: &'a Pages,
    parent: Option<&PageId>,
    copying: Option<&PageId>,
) -> Result<Option<&'a PageMeta>, Rejection> {
    let Some(parent) = parent else {
        return Ok(None);
    };
    let page = required(pages, parent)?;
    if page.trashed_at.is_some()
        || is_in_trash(&page.path)
        || crate::tree::is_effectively_trashed(pages, parent)
    {
        return Err(reject(
            RejectCode::Invalid,
            "in_trash",
            "a page in the trash takes no subpages",
        ));
    }
    if page.kind == PageKind::Canvas {
        return Err(reject(
            RejectCode::Invalid,
            "canvas",
            "a canvas has no subpages",
        ));
    }
    if let Some(copying) = copying
        && (parent == copying || is_descendant_of(pages, parent, copying))
    {
        return Err(reject(
            RejectCode::Invalid,
            "into_itself",
            "a page is not copied below itself",
        ));
    }
    Ok(Some(page))
}

/// The database `id` names, for `templateFor`.
fn check_database(pages: &Pages, id: &str) -> Result<(), Rejection> {
    let page = required(pages, id)?;
    if page.kind != PageKind::Database || page.database.is_none() {
        return Err(reject(
            RejectCode::Invalid,
            "not_database",
            "templateFor names a page that is not a database",
        ));
    }
    Ok(())
}

/// Whether the file of a page says nothing yet: no body and no frontmatter key but the ones a page made with
/// `page.create` has (`id`, `title`, `order`, `favorite`, and for a row of `row_of` the IDs it was
/// given). `page.applyTemplate` fills only such a page. A file that is not UTF-8 or whose
/// frontmatter cannot be read is not blank.
pub fn is_blank_page(bytes: &[u8], row_of: Option<&DatabaseDef>) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let read = read_page_text(text);
    let assigned = |key: &str| {
        row_of.is_some_and(|database| {
            database
                .properties
                .iter()
                .any(|p| p.kind == PropType::Id && p.name.eq_ignore_ascii_case(key))
        })
    };
    read.error.is_none()
        && read.body.trim().is_empty()
        && read.data.keys().all(|key| {
            matches!(key.as_str(), "id" | "title" | "order" | "favorite") || assigned(key)
        })
}

/// A title nobody chose: what New page gives, `Untitled`, or `Untitled 2` when the name was taken.
fn is_default_title(title: &str) -> bool {
    let title = title.trim();
    title == "Untitled"
        || title
            .strip_prefix("Untitled ")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn not_empty() -> Rejection {
    reject(
        RejectCode::Invalid,
        "not_empty",
        "a template fills an empty page: this page has a body, properties or subpages",
    )
}

/// The page `page.applyTemplate` fills, as the index knows it: a live page (not a journal, canvas, Templates page,
/// daily note or database) with no subpages. Whether its file is blank is `is_blank_page`'s, which needs the file.
fn check_target<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    let page = check_source(pages, id)?;
    if page.kind == PageKind::Database || !children_of(pages, Some(id), true).is_empty() {
        return Err(not_empty());
    }
    Ok(page)
}

/// The template of `page.applyTemplate` is a page that may be copied and is not the page itself or a page that
/// contains it.
fn check_applied_source<'a>(
    pages: &'a Pages,
    id: &str,
    template_id: &str,
) -> Result<&'a PageMeta, Rejection> {
    let template = check_source(pages, template_id)?;
    if template_id == id || is_descendant_of(pages, id, template_id) {
        return Err(reject(
            RejectCode::Invalid,
            "into_itself",
            "a page is not filled with a page that contains it",
        ));
    }
    Ok(template)
}

/// The title of a page a template fills and the values its placeholders take: the title the user gave the page, else
/// the template's (`template_title`, its placeholders filled with `blank`).
fn applied_title(
    page: &PageMeta,
    template_title: &str,
    blank: TemplateValues,
) -> (String, TemplateValues) {
    let title = if is_default_title(page.display_title()) {
        title_or_untitled(template_title)
    } else {
        page.display_title().to_owned()
    };
    let values = TemplateValues {
        title: title.clone(),
        ..blank
    };
    (title, values)
}

/// Exactly one source: the vault's template or a starter's files.
fn one_source(
    template_id: Option<&PageId>,
    files: Option<&Vec<crate::starter::StarterFile>>,
) -> Result<(), Rejection> {
    if template_id.is_some() == files.is_some() {
        return Err(reject(
            RejectCode::Invalid,
            "invalid",
            "page.applyTemplate takes either templateId or folderFiles",
        ));
    }
    Ok(())
}

/// The title of a page made from `template`: the caller's, else the template's with its placeholders
/// filled (`{{title}}` there is empty), and the values the placeholders of the copy take.
fn instance_title(
    template: &PageMeta,
    given: Option<&str>,
    now: f64,
    tz: Option<i32>,
) -> (String, TemplateValues) {
    let blank = values_at(now, tz, "");
    let given = given.map(normalize_title).filter(|t| !t.is_empty());
    let title = title_or_untitled(
        &given.unwrap_or_else(|| fill_template(template.display_title(), &blank)),
    );
    let values = TemplateValues {
        title: title.clone(),
        ..blank
    };
    (title, values)
}

/// A path in `dir` that no page of `pages` has (ignoring case), `<title>.md`, then `<title> 2.md`, ...
fn free_path(pages: &Pages, dir: &str, title: &str) -> Result<String, Rejection> {
    let name = safe_file_name(title, 120);
    let name = if name.is_empty() {
        "Untitled".to_owned()
    } else {
        name
    };
    if name.len() + ".md".len() > 255 {
        return Err(reject(
            RejectCode::Invalid,
            "invalid",
            "the file name would be over 255 bytes",
        ));
    }
    let mut path = join_path(&[dir, &format!("{name}.md")]);
    let mut n = 2;
    while pages.values().any(|p| p.path.eq_ignore_ascii_case(&path)) {
        path = join_path(&[dir, &format!("{name} {n}.md")]);
        n += 1;
    }
    Ok(path)
}

/// Reads a database row's values out of the page's `extra`, as the index does when it scans the file.
fn adopt_properties(parent: Option<&PageMeta>, page: &mut PageMeta) {
    let Some(mut database) = parent
        .filter(|p| p.kind == PageKind::Database)
        .and_then(|p| p.database.clone())
    else {
        return;
    };
    let mut n = 0;
    let mut option_id = move || {
        n += 1;
        format!("option-{n}")
    };
    take_properties(
        &mut database,
        &mut page.extra,
        &mut page.properties,
        &mut option_id,
    );
}

/// The refusals of `page.saveAsTemplate`; the database the copy is the template of: the caller's, else the
/// database a row belongs to, else none.
fn check_save(
    pages: &Pages,
    page_id: &PageId,
    id: &PageId,
    template_for: Option<&PageId>,
) -> Result<Option<PageId>, Rejection> {
    check_new_id(pages, id)?;
    let source = check_source(pages, page_id)?;
    if let Some(templates) = templates_page(pages)
        && (templates.id == *page_id || is_descendant_of(pages, page_id, &templates.id))
    {
        return Err(reject(
            RejectCode::Invalid,
            "already_template",
            "the page is a template already",
        ));
    }
    match template_for {
        Some(database) => {
            check_database(pages, database)?;
            Ok(Some(database.clone()))
        }
        None => Ok(source
            .parent_id
            .as_ref()
            .filter(|parent| {
                pages
                    .get(*parent)
                    .is_some_and(|p| p.kind == PageKind::Database)
            })
            .cloned()),
    }
}

/// The refusals of `page.createTemplate`; the template's title, empty when the caller gave none. A template
/// with no title is untitled, as a page made with `page.create` and no title is, and a row made from it is
/// untitled too (`instance_title`); the screens that list templates give it a name of their own.
fn check_new_template(
    pages: &Pages,
    id: &PageId,
    template_for: &PageId,
    title: Option<&str>,
) -> Result<String, Rejection> {
    check_new_id(pages, id)?;
    check_database(pages, template_for)?;
    Ok(title.map(normalize_title).unwrap_or_default())
}

// ---------------------------------------------------------------------------------------------
// plan

/// The steps of one of this file's commands, or `None` when the command is not one of them.
pub(crate) fn plan(
    state: &WorkspaceState,
    files: &PageFiles,
    command: &Command,
) -> Option<Result<Vec<Planned>, Rejection>> {
    let pages = &state.pages;
    Some(match command {
        Command::PageCreateFromTemplate {
            id,
            template_id,
            parent_id,
            now,
            title,
            tz_offset_minutes,
        } => (|| {
            check_new_id(pages, id)?;
            let template = check_source(pages, template_id)?;
            check_parent(pages, parent_id.as_ref(), Some(template_id))?;
            let (title, values) =
                instance_title(template, title.as_deref(), *now, *tz_offset_minutes);
            Ok(vec![Planned::CreateFromTemplate {
                template_id: template_id.clone(),
                new_id: id.clone(),
                parent_id: parent_id.clone(),
                title,
                values,
            }])
        })(),
        Command::PageSaveAsTemplate {
            page_id,
            id,
            template_for,
            ..
        } => (|| {
            let template_for = check_save(pages, page_id, id, template_for.as_ref())?;
            let title = required(pages, page_id)?.display_title().to_owned();
            Ok(vec![Planned::SaveAsTemplate {
                id: page_id.clone(),
                new_id: id.clone(),
                title,
                template_for,
            }])
        })(),
        Command::PageCreateTemplate {
            id,
            template_for,
            title,
            ..
        } => (|| {
            let title = check_new_template(pages, id, template_for, title.as_deref())?;
            // the vault stores a title only when it differs from the file name, and reads a blank one as the file
            // name, which would turn `Untitled 2.md` into a template titled "Untitled 2": it gets `Untitled`, the
            // title of every page made with no title
            Ok(vec![Planned::CreateTemplate {
                new_id: id.clone(),
                title: title_or_untitled(&title),
                template_for: template_for.clone(),
            }])
        })(),
        Command::PageCreateFromFolder {
            id,
            parent_id,
            now,
            files,
            title,
            tz_offset_minutes,
            literal,
        } => (|| {
            check_new_id(pages, id)?;
            check_parent(pages, parent_id.as_ref(), None)?;
            let starter = read_starter_for_copy(files, literal.unwrap_or(false))?;
            let (title, values) =
                starter_title(&starter, title.as_deref(), *now, *tz_offset_minutes);
            Ok(vec![Planned::CreateFromFolder {
                new_id: id.clone(),
                parent_id: parent_id.clone(),
                title,
                values,
                starter,
            }])
        })(),
        Command::TemplatesRunDue {
            today,
            now,
            tz_offset_minutes,
        } => run_due(state, files, today, *now, *tz_offset_minutes)
            .map(|run| vec![Planned::RunDue(Box::new(run))]),
        Command::PageApplyTemplate {
            id,
            template_id,
            folder_files,
            now,
            tz_offset_minutes,
        } => (|| {
            one_source(template_id.as_ref(), folder_files.as_ref())?;
            let page = check_target(pages, id)?;
            let file = files
                .get(id)
                .ok_or_else(|| reject(RejectCode::NotFound, "not_found", "page file not found"))?;
            let row_of = page
                .parent_id
                .as_ref()
                .and_then(|parent| pages.get(parent)?.database.as_ref());
            if !is_blank_page(&file.bytes, row_of) {
                return Err(not_empty());
            }
            let blank = values_at(*now, *tz_offset_minutes, "");
            if let Some(template_id) = template_id {
                let template = check_applied_source(pages, id, template_id)?;
                let (title, values) = applied_title(
                    page,
                    &fill_template(template.display_title(), &blank),
                    blank,
                );
                return Ok(vec![Planned::ApplyTemplate {
                    id: id.clone(),
                    template_id: template_id.clone(),
                    title,
                    values,
                }]);
            }
            let starter = read_starter(folder_files.as_deref().unwrap_or_default())?;
            let (own, _) = starter_title(&starter, None, *now, *tz_offset_minutes);
            let (title, values) = applied_title(page, &own, blank);
            Ok(vec![Planned::ApplyFromFolder {
                id: id.clone(),
                title,
                values,
                starter,
            }])
        })(),
        _ => return None,
    })
}

/// The title of the root of a starter made now, and the values the placeholders of its pages take: the caller's title,
/// else the root's `title:` with its placeholders filled, else the name of its file.
fn starter_title(
    starter: &Starter,
    given: Option<&str>,
    now: f64,
    tz: Option<i32>,
) -> (String, TemplateValues) {
    let blank = values_at(now, tz, "");
    let title = match given.map(normalize_title).filter(|t| !t.is_empty()) {
        Some(title) => title,
        None => match starter.root().title.as_deref() {
            Some(own) if starter.literal => title_or_untitled(own),
            Some(own) => title_or_untitled(&fill_template(own, &blank)),
            None => title_or_untitled(&starter.root_stem),
        },
    };
    let values = TemplateValues {
        title: title.clone(),
        ..blank
    };
    (title, values)
}

/// The index entry of the root of a starter: the page its file makes, as it would read once written.
fn starter_root(
    pages: &Pages,
    parent: Option<&PageMeta>,
    id: &PageId,
    starter: &Starter,
    title: &str,
    values: &TemplateValues,
    now: f64,
) -> Result<PageMeta, Rejection> {
    let path = free_path(pages, parent.map_or("", folder_of), title)?;
    let filled = if starter.literal {
        starter.root().text.clone().into_bytes()
    } else {
        fill_bytes(
            expand_day_offsets(&starter.root().text, values.date.date).as_bytes(),
            values,
        )
    };
    let name = strip_extension(basename(&path)).to_owned();
    let mut set = Map::new();
    set.insert("id".into(), Value::String(id.clone()));
    set.insert(
        "title".into(),
        if title == name {
            Value::Null
        } else {
            Value::String(title.to_owned())
        },
    );
    set.insert("favorite".into(), Value::Null);
    set.insert("hideTasks".into(), Value::Null);
    set.insert("order".into(), Value::Null);
    let bytes = crate::frontmatter_patch::patch_frontmatter(&filled, &set).bytes;
    let made = read_page_text(&String::from_utf8_lossy(&bytes));
    let mut page = PageMeta::new(id.clone(), parent.map(|p| p.id.clone()), path);
    made.apply_to(&mut page, &name);
    page.id.clone_from(id);
    page.id_stored = true;
    page.created_at = now;
    page.updated_at = now;
    adopt_properties(parent, &mut page);
    Ok(page)
}

// ---------------------------------------------------------------------------------------------
// templates.runDue

/// One due template, planned: the page it makes, or the page that already stands for the period, and the write that
/// records the period on the template.
#[derive(Debug, Clone, PartialEq)]
pub struct RepeatStep {
    pub template_id: PageId,
    /// The period key (`recurring::period_key`) the page is made for.
    pub period: String,
    /// A live page that carries the marker of this template and period already: nothing is made, only `last` is written.
    pub existing: Option<PageId>,
    /// The page the new page goes under (`None`: the top level).
    pub parent_id: Option<PageId>,
    pub title: String,
    pub values: TemplateValues,
    /// Frontmatter keys the made page gets: the marker, and the template's own repeat keys and `templateFor` removed.
    pub keys: Map<String, Value>,
    /// `repeat-last` on the template, written after the page: the period is done only then.
    pub last: WriteRequest,
}

/// A due template nothing was made for, and why (`reason`: the refusal `page.createFromTemplate` would give, or
/// `repeat_into_missing`, `template_for_missing`, `no_file`). Its `repeat-last` stays, so the next run tries it again.
#[derive(Debug, Clone, PartialEq)]
pub struct RepeatSkipped {
    pub template_id: PageId,
    pub reason: String,
}

/// A folder under the destination of a due template that has subpages, named as the template names its pages and
/// without a page file of its own: what a crash leaves after the subpages and before the root, as the subpages are written first.
/// It is reported and never reused.
#[derive(Debug, Clone, PartialEq)]
pub struct RepeatOrphan {
    pub template_id: PageId,
    pub id: PageId,
    pub path: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunDue {
    pub steps: Vec<RepeatStep>,
    pub skipped: Vec<RepeatSkipped>,
    pub orphans: Vec<RepeatOrphan>,
}

/// The destination of the pages a template makes: the page `repeat-into` names, else the database `templateFor` names,
/// else the top level. A destination that is named and not there is a reason to skip, not to fall back to another place.
fn repeat_destination(
    pages: &Pages,
    template: &PageMeta,
    into: Option<&PageId>,
) -> Result<Option<PageId>, &'static str> {
    let text = |key: &str| {
        crate::frontmatter::find_key(&template.extra, key)
            .and_then(|k| template.extra.get(k))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if text(crate::recurring::INTO_KEY).is_some() {
        return into.cloned().map(Some).ok_or("repeat_into_missing");
    }
    match text("templateFor") {
        Some(database) => check_database(pages, database)
            .map(|()| Some(database.to_owned()))
            .map_err(|_| "template_for_missing"),
        None => Ok(None),
    }
}

/// The folders under `parent` that look like the made pages of `template` with no page file (see `RepeatOrphan`).
fn orphans_of(pages: &Pages, template: &PageMeta, parent: Option<&PageId>) -> Vec<RepeatOrphan> {
    if children_of(pages, Some(&template.id), false).is_empty() {
        return Vec::new();
    }
    children_of(pages, parent.map(String::as_str), false)
        .into_iter()
        .filter(|page| {
            !is_page_file(&page.path)
                && crate::recurring::title_matches(template.display_title(), page.display_title())
        })
        .map(|page| RepeatOrphan {
            template_id: template.id.clone(),
            id: page.id.clone(),
            path: page.path.clone(),
            title: page.display_title().to_owned(),
        })
        .collect()
}

/// What `templates.runDue` does on the local day `today`: for each template that is due (`recurring::due_recurrences`),
/// the page for its period, made from the template, unless a live page already carries the marker of that template and
/// period, which only records the period on the template. Pure: the vault draws the ids and runs the steps in order.
pub fn run_due(
    state: &WorkspaceState,
    files: &PageFiles,
    today: &str,
    now: f64,
    tz_offset_minutes: Option<i32>,
) -> Result<RunDue, Rejection> {
    use crate::ops::{Change, Snapshot};
    use crate::recurring::{
        INTO_KEY, LAST_KEY, OF_KEY, PERIOD_KEY, REPEAT_KEY, due_recurrences, marked_page,
    };
    let date = crate::daily::parse_date_key(today)
        .filter(|date| crate::daily::date_key(*date) == today)
        .ok_or_else(|| {
            reject(
                RejectCode::Invalid,
                "invalid_date",
                "today is not a date written YYYY-MM-DD",
            )
        })?;
    let pages = &state.pages;
    let mut run = RunDue::default();
    for due in due_recurrences(state, date) {
        let template = due.template;
        let skip = |reason: &str| RepeatSkipped {
            template_id: template.id.clone(),
            reason: reason.to_owned(),
        };
        if let Err(refusal) = check_source(pages, &template.id) {
            run.skipped
                .push(skip(refusal.reason().unwrap_or("invalid")));
            continue;
        }
        let parent_id = match repeat_destination(pages, template, due.recurrence.into.as_ref()) {
            Ok(parent) => parent,
            Err(reason) => {
                run.skipped.push(skip(reason));
                continue;
            }
        };
        if let Err(refusal) = check_parent(pages, parent_id.as_ref(), Some(&template.id)) {
            run.skipped
                .push(skip(refusal.reason().unwrap_or("invalid")));
            continue;
        }
        run.orphans
            .extend(orphans_of(pages, template, parent_id.as_ref()));
        let Some(file) = files.get(&template.id) else {
            run.skipped.push(skip("no_file"));
            continue;
        };
        let (title, values) = instance_title(template, None, now, tz_offset_minutes);
        let mut keys = Map::new();
        for key in [REPEAT_KEY, INTO_KEY, LAST_KEY, "templateFor"] {
            if let Some(actual) = crate::frontmatter::find_key(&template.extra, key) {
                keys.insert(actual.to_owned(), Value::Null);
            }
        }
        keys.insert(OF_KEY.to_owned(), Value::String(template.id.clone()));
        keys.insert(PERIOD_KEY.to_owned(), Value::String(due.key.clone()));
        let last_key = crate::frontmatter::find_key(&template.extra, LAST_KEY)
            .unwrap_or(LAST_KEY)
            .to_owned();
        run.steps.push(RepeatStep {
            template_id: template.id.clone(),
            existing: marked_page(state, &template.id, &due.key).map(|page| page.id.clone()),
            period: due.key.clone(),
            parent_id,
            title,
            values,
            keys,
            last: WriteRequest {
                path: file.path.clone(),
                base: Some(file.revision.clone()),
                change: Change::FrontmatterPatch {
                    set: Map::from_iter([(last_key, Value::String(due.key))]),
                },
                writer: "app".into(),
                resolves: vec![],
                snapshot: Snapshot::IfDue,
                on_conflict: crate::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            },
        });
    }
    Ok(run)
}

// ---------------------------------------------------------------------------------------------
// reduce

/// A page as a new copy: its times, and none of the marks of the original's place in the vault.
fn fresh(page: &mut PageMeta, now: f64) {
    page.created_at = now;
    page.updated_at = now;
    page.favorite = false;
    page.favorite_key = None;
    page.hide_tasks = false;
    page.order_key = None;
    page.id_stored = true;
    page.trashed_at = None;
    page.archived_at = None;
    page.last_opened_at = None;
}

/// The Templates page a template goes under, with the ids the call added to `pages`: the page itself, or
/// a Templates page shown until the vault makes the real one.
fn under_templates(pages: &mut Pages, new_id: &str) -> Result<(PageMeta, Vec<PageId>), Rejection> {
    if let Some(page) = templates_page(pages) {
        return Ok((page.clone(), vec![]));
    }
    let id = format!("templates-{new_id}");
    let mut page = PageMeta::new(id.clone(), None, free_path(pages, "", TEMPLATES_TITLE)?);
    TEMPLATES_TITLE.clone_into(&mut page.title);
    page.kind = PageKind::Templates;
    page.id_stored = true;
    pages.insert(id.clone(), page.clone());
    Ok((page, vec![id]))
}

/// The index after one of this file's commands: `Some` with the ids it changed, or `None` when the
/// command is not one of them. A copy is shown without its subpages, whose ids the vault draws when
/// it makes them; a Templates page the vault is going to make is shown with the id
/// `templates-<id of the copy>`, which the next mirror replaces.
pub(crate) fn reduce(
    pages: &mut Pages,
    command: &Command,
) -> Option<Result<Vec<PageId>, Rejection>> {
    Some(match command {
        Command::PageCreateFromTemplate {
            id,
            template_id,
            parent_id,
            now,
            title,
            tz_offset_minutes,
        } => (|| {
            check_new_id(pages, id)?;
            let template = check_source(pages, template_id)?.clone();
            let parent = check_parent(pages, parent_id.as_ref(), Some(template_id))?.cloned();
            let (title, _) = instance_title(&template, title.as_deref(), *now, *tz_offset_minutes);
            let mut page = template;
            page.id.clone_from(id);
            page.parent_id.clone_from(parent_id);
            page.path = free_path(pages, parent.as_ref().map_or("", folder_of), &title)?;
            page.title = title;
            page.extra.shift_remove("templateFor");
            fresh(&mut page, *now);
            adopt_properties(parent.as_ref(), &mut page);
            if let Some(database) = parent.as_ref().and_then(|p| p.database.as_ref()) {
                row_ids::assign(
                    database,
                    pages.values().filter(|row| row.parent_id == page.parent_id),
                    &mut page.properties,
                );
            }
            pages.insert(id.clone(), page);
            Ok(vec![id.clone()])
        })(),
        Command::PageSaveAsTemplate {
            page_id,
            id,
            now,
            template_for,
        } => (|| {
            let template_for = check_save(pages, page_id, id, template_for.as_ref())?;
            let mut page = check_source(pages, page_id)?.clone();
            let (parent, mut changed) = under_templates(pages, id)?;
            page.id.clone_from(id);
            page.parent_id = Some(parent.id.clone());
            page.path = free_path(pages, folder_of(&parent), page.display_title())?;
            match template_for {
                Some(database) => page
                    .extra
                    .insert("templateFor".into(), Value::String(database)),
                None => page.extra.shift_remove("templateFor"),
            };
            fresh(&mut page, *now);
            pages.insert(id.clone(), page);
            changed.push(id.clone());
            Ok(changed)
        })(),
        Command::PageCreateTemplate {
            id,
            template_for,
            now,
            title,
        } => (|| {
            let title = check_new_template(pages, id, template_for, title.as_deref())?;
            let (parent, mut changed) = under_templates(pages, id)?;
            let mut page = PageMeta::new(
                id.clone(),
                Some(parent.id.clone()),
                free_path(pages, folder_of(&parent), &title)?,
            );
            page.title = title;
            page.extra
                .insert("templateFor".into(), Value::String(template_for.clone()));
            fresh(&mut page, *now);
            pages.insert(id.clone(), page);
            changed.push(id.clone());
            Ok(changed)
        })(),
        Command::PageCreateFromFolder {
            id,
            parent_id,
            now,
            files,
            title,
            tz_offset_minutes,
            literal,
        } => (|| {
            check_new_id(pages, id)?;
            let parent = check_parent(pages, parent_id.as_ref(), None)?.cloned();
            let starter = read_starter_for_copy(files, literal.unwrap_or(false))?;
            let (title, values) =
                starter_title(&starter, title.as_deref(), *now, *tz_offset_minutes);
            let page = starter_root(pages, parent.as_ref(), id, &starter, &title, &values, *now)?;
            pages.insert(id.clone(), page);
            Ok(vec![id.clone()])
        })(),
        Command::PageApplyTemplate {
            id,
            template_id,
            folder_files,
            now,
            tz_offset_minutes,
        } => (|| {
            one_source(template_id.as_ref(), folder_files.as_ref())?;
            let page = check_target(pages, id)?;
            let blank = values_at(*now, *tz_offset_minutes, "");
            let (title, source) = if let Some(template_id) = template_id {
                let template = check_applied_source(pages, id, template_id)?;
                let (title, _) = applied_title(
                    page,
                    &fill_template(template.display_title(), &blank),
                    blank,
                );
                (title, template.clone())
            } else {
                let starter = read_starter(folder_files.as_deref().unwrap_or_default())?;
                let (own, _) = starter_title(&starter, None, *now, *tz_offset_minutes);
                let (title, values) = applied_title(page, &own, blank);
                (
                    title.clone(),
                    starter_root(pages, None, id, &starter, &title, &values, *now)?,
                )
            };
            let parent = page
                .parent_id
                .as_ref()
                .and_then(|parent| pages.get(parent))
                .cloned();
            let mut filled = page.clone();
            filled.title = title;
            filled.icon = source.icon;
            filled.cover = source.cover;
            filled.tags = source.tags;
            filled.kind = source.kind;
            filled.database = source.database;
            filled.extra = source.extra;
            filled.extra.shift_remove("templateFor");
            filled.properties = std::collections::BTreeMap::default();
            filled.updated_at = *now;
            adopt_properties(parent.as_ref(), &mut filled);
            // a row keeps the IDs it already has
            if let Some(database) = parent.as_ref().and_then(|p| p.database.as_ref()) {
                for prop in database
                    .properties
                    .iter()
                    .filter(|p| p.kind == PropType::Id)
                {
                    if let Some(value) = page.properties.get(&prop.id) {
                        filled.properties.insert(prop.id.clone(), value.clone());
                    }
                }
            }
            pages.insert(id.clone(), filled);
            Ok(vec![id.clone()])
        })(),
        // the pages it makes get their ids from the vault, so the overlay cannot show them: the host runs it, the editor does not
        Command::TemplatesRunDue { .. } => Err(reject(
            RejectCode::Invalid,
            "host_only",
            "templates.runDue is run by the host",
        )),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DatabaseDef;
    use serde_json::json;

    /// 2026-11-14 23:30 UTC, which is 2026-11-15 08:30 in Seoul (+540 minutes).
    const NOW: f64 = 1_794_699_000_000.0;

    fn page(id: &str, parent: Option<&str>, path: &str, title: &str) -> PageMeta {
        let mut page = PageMeta::new(id.into(), parent.map(Into::into), path.into());
        page.title = title.into();
        page.id_stored = true;
        page
    }

    fn database() -> DatabaseDef {
        serde_json::from_value(json!({
            "properties": [
                {"id": "p1", "name": "Status", "type": "select", "options": [{"id": "o1", "name": "Applied", "color": "blue"}]},
                {"id": "p2", "name": "Due", "type": "date"}
            ],
            "views": []
        })).unwrap()
    }

    /// Templates page, a page template, a template of the database `db` with row values, the database, a plain page.
    fn state() -> WorkspaceState {
        let mut templates = page("tpls", None, "Templates.md", "Templates");
        templates.kind = PageKind::Templates;
        let mut meeting = page(
            "meeting",
            Some("tpls"),
            "Templates/Meeting.md",
            "Meeting {{date}}",
        );
        meeting.extra.insert("note".into(), json!("kept"));
        let mut row_template = page(
            "rowt",
            Some("tpls"),
            "Templates/Application.md",
            "Application",
        );
        row_template.extra.insert("templateFor".into(), json!("db"));
        row_template.extra.insert("Status".into(), json!("Applied"));
        row_template.extra.insert("Due".into(), json!("2026-12-01"));
        let mut db = page("db", None, "Tracker.md", "Tracker");
        db.kind = PageKind::Database;
        db.database = Some(database());
        let plain = page("plain", None, "Plain.md", "Plain");
        let mut state = WorkspaceState::default();
        for p in [templates, meeting, row_template, db, plain] {
            state.pages.insert(p.id.clone(), p);
        }
        state
    }

    fn planned(state: &WorkspaceState, command: &Command) -> Result<Vec<Planned>, Rejection> {
        plan(state, &PageFiles::default(), command).expect("a template command")
    }

    fn planned_one_in(state: &WorkspaceState, command: &Command) -> Planned {
        planned(state, command).unwrap().remove(0)
    }

    fn planned_one(command: &Command) -> Planned {
        planned_one_in(&state(), command)
    }

    fn from_template(
        id: &str,
        template: &str,
        parent: Option<&str>,
        title: Option<&str>,
    ) -> Command {
        Command::PageCreateFromTemplate {
            id: id.into(),
            template_id: template.into(),
            parent_id: parent.map(Into::into),
            now: NOW,
            title: title.map(Into::into),
            tz_offset_minutes: Some(540),
        }
    }

    #[test]
    fn commands_read_the_bridge_json() {
        let command: Command = serde_json::from_value(json!({
            "type": "page.createFromTemplate", "id": "n", "templateId": "t", "parentId": null, "now": 5, "title": "T", "tzOffsetMinutes": 540
        })).unwrap();
        assert_eq!(
            command,
            Command::PageCreateFromTemplate {
                id: "n".into(),
                template_id: "t".into(),
                parent_id: None,
                now: 5.0,
                title: Some("T".into()),
                tz_offset_minutes: Some(540),
            }
        );
        let save: Command = serde_json::from_value(
            json!({"type": "page.saveAsTemplate", "pageId": "p", "id": "n", "now": 5}),
        )
        .unwrap();
        assert_eq!(
            save,
            Command::PageSaveAsTemplate {
                page_id: "p".into(),
                id: "n".into(),
                now: 5.0,
                template_for: None
            }
        );
        let create: Command = serde_json::from_value(
            json!({"type": "page.createTemplate", "id": "n", "templateFor": "db", "now": 5}),
        )
        .unwrap();
        assert_eq!(
            create,
            Command::PageCreateTemplate {
                id: "n".into(),
                template_for: "db".into(),
                now: 5.0,
                title: None
            }
        );
        assert_eq!(save.page_id().map(String::as_str), Some("n"));
        assert_eq!(
            serde_json::to_value(&create).unwrap(),
            json!({"type": "page.createTemplate", "id": "n", "templateFor": "db", "now": 5.0})
        );
    }

    #[test]
    fn a_page_from_a_template_takes_the_filled_title_of_the_template_in_the_local_day() {
        let planned = planned(&state(), &from_template("n", "meeting", None, None)).unwrap();
        let [
            Planned::CreateFromTemplate {
                template_id,
                new_id,
                parent_id,
                title,
                values,
            },
        ] = planned.as_slice()
        else {
            panic!("{planned:?}");
        };
        assert_eq!(
            (template_id.as_str(), new_id.as_str(), parent_id.as_ref()),
            ("meeting", "n", None)
        );
        // 23:30 UTC is already the 15th in Seoul
        assert_eq!(title, "Meeting 2026-11-15");
        assert_eq!(
            fill_template("{{title}} {{date}} {{time}}", values),
            "Meeting 2026-11-15 2026-11-15 08:30"
        );
        // UTC when the caller says nothing about its zone
        let utc = Command::PageCreateFromTemplate {
            id: "n".into(),
            template_id: "meeting".into(),
            parent_id: None,
            now: NOW,
            title: None,
            tz_offset_minutes: None,
        };
        let Planned::CreateFromTemplate { title, .. } = &planned_one(&utc) else {
            panic!()
        };
        assert_eq!(title, "Meeting 2026-11-14");
    }

    #[test]
    fn a_given_title_wins_and_is_one_line() {
        let Planned::CreateFromTemplate { title, values, .. } = planned_one(&from_template(
            "n",
            "meeting",
            None,
            Some("  Weekly\n sync "),
        )) else {
            panic!()
        };
        assert_eq!(title, "Weekly sync");
        assert_eq!(values.title, "Weekly sync");
        let Planned::CreateFromTemplate { title, .. } =
            planned_one(&from_template("n", "meeting", None, Some("   ")))
        else {
            panic!()
        };
        assert_eq!(title, "Meeting 2026-11-15");
    }

    #[test]
    fn a_page_from_a_template_is_refused_for_what_the_index_can_see() {
        let state = state();
        let refused = |command: Command| planned(&state, &command).unwrap_err();
        assert_eq!(
            refused(from_template("bad id", "meeting", None, None)).reason(),
            Some("invalid_id")
        );
        assert_eq!(
            refused(from_template("plain", "meeting", None, None)).reason(),
            Some("exists")
        );
        assert_eq!(
            refused(from_template("n", "nope", None, None)).reason(),
            Some("not_found")
        );
        assert_eq!(
            refused(from_template("n", "meeting", Some("nope"), None)).reason(),
            Some("not_found")
        );
        // the Templates page is not a template, and nothing is copied below itself
        assert_eq!(
            refused(from_template("n", "tpls", None, None)).reason(),
            Some("templates_page")
        );
        assert_eq!(
            refused(from_template("n", "plain", Some("plain"), None)).reason(),
            Some("into_itself")
        );
        let mut trashed = state.clone();
        trashed.pages.get_mut("plain").unwrap().trashed_at = Some(1.0);
        assert_eq!(
            planned(
                &trashed,
                &from_template("n", "meeting", Some("plain"), None)
            )
            .unwrap_err()
            .reason(),
            Some("in_trash")
        );
        assert_eq!(
            planned(&trashed, &from_template("n", "plain", None, None))
                .unwrap_err()
                .reason(),
            Some("in_trash")
        );
        let mut journal = state.clone();
        journal.pages.get_mut("plain").unwrap().kind = PageKind::Journal;
        assert_eq!(
            planned(&journal, &from_template("n", "plain", None, None))
                .unwrap_err()
                .reason(),
            Some("journal")
        );
    }

    #[test]
    fn a_row_from_a_template_gets_its_values_and_loses_templatefor() {
        let state = state();
        let command = from_template("row", "rowt", Some("db"), Some("Acme"));
        let mut pages = state.pages.clone();
        let changed = reduce(&mut pages, &command).unwrap().unwrap();
        assert_eq!(changed, ["row"]);
        let row = &pages["row"];
        assert_eq!(
            (
                row.title.as_str(),
                row.path.as_str(),
                row.parent_id.as_deref()
            ),
            ("Acme", "Tracker/Acme.md", Some("db"))
        );
        assert_eq!(
            row.properties.get("p1"),
            Some(&crate::model::PropValue::Text("o1".into()))
        );
        assert_eq!(
            row.properties.get("p2"),
            Some(&crate::model::PropValue::Text("2026-12-01".into()))
        );
        assert!(!row.extra.contains_key("templateFor") && !row.extra.contains_key("Status"));
        assert_eq!(row.created_at, NOW);
        // the template is untouched
        assert_eq!(pages["rowt"], state.pages["rowt"]);
        // a second row of the same name gets a numbered file
        let again = from_template("row2", "rowt", Some("db"), Some("Acme"));
        reduce(&mut pages, &again).unwrap().unwrap();
        assert_eq!(pages["row2"].path, "Tracker/Acme 2.md");
    }

    #[test]
    fn a_page_from_a_template_outside_a_database_keeps_its_other_keys() {
        let mut pages = state().pages;
        reduce(
            &mut pages,
            &from_template("n", "meeting", Some("plain"), None),
        )
        .unwrap()
        .unwrap();
        let page = &pages["n"];
        assert_eq!(
            (page.title.as_str(), page.path.as_str()),
            ("Meeting 2026-11-15", "Plain/Meeting 2026-11-15.md")
        );
        assert_eq!(page.extra.get("note"), Some(&json!("kept")));
        assert!(page.properties.is_empty());
    }

    fn save(page: &str, id: &str, template_for: Option<&str>) -> Command {
        Command::PageSaveAsTemplate {
            page_id: page.into(),
            id: id.into(),
            now: NOW,
            template_for: template_for.map(Into::into),
        }
    }

    #[test]
    fn saving_a_page_as_a_template_copies_it_under_templates() {
        assert_eq!(
            planned_one(&save("plain", "t1", None)),
            Planned::SaveAsTemplate {
                id: "plain".into(),
                new_id: "t1".into(),
                title: "Plain".into(),
                template_for: None
            }
        );
        assert_eq!(
            planned_one(&save("plain", "t1", Some("db"))),
            Planned::SaveAsTemplate {
                id: "plain".into(),
                new_id: "t1".into(),
                title: "Plain".into(),
                template_for: Some("db".into())
            }
        );
        let mut pages = state().pages;
        assert_eq!(
            reduce(&mut pages, &save("plain", "t1", Some("db")))
                .unwrap()
                .unwrap(),
            ["t1"]
        );
        assert_eq!(pages["t1"].parent_id.as_deref(), Some("tpls"));
        assert_eq!(pages["t1"].path, "Templates/Plain.md");
        assert_eq!(pages["t1"].extra.get("templateFor"), Some(&json!("db")));
        assert_eq!(pages["plain"].extra.get("templateFor"), None);
    }

    #[test]
    fn a_row_saved_as_a_template_belongs_to_its_database() {
        let mut state = state();
        let mut row = page("row", Some("db"), "Tracker/Row.md", "Row");
        row.properties
            .insert("p1".into(), crate::model::PropValue::Text("o1".into()));
        state.pages.insert("row".into(), row);
        let Planned::SaveAsTemplate { template_for, .. } =
            planned_one_in(&state, &save("row", "t1", None))
        else {
            panic!()
        };
        assert_eq!(template_for.as_deref(), Some("db"));
    }

    #[test]
    fn saving_as_a_template_is_refused_for_a_template_a_bad_id_or_a_non_database() {
        let state = state();
        let refused = |command: Command| planned(&state, &command).unwrap_err();
        assert_eq!(
            refused(save("meeting", "t1", None)).reason(),
            Some("already_template")
        );
        assert_eq!(
            refused(save("tpls", "t1", None)).reason(),
            Some("templates_page")
        );
        assert_eq!(
            refused(save("plain", "t1", Some("plain"))).reason(),
            Some("not_database")
        );
        assert_eq!(
            refused(save("plain", "t1", Some("nope"))).reason(),
            Some("not_found")
        );
        assert_eq!(
            refused(save("plain", "plain", None)).reason(),
            Some("exists")
        );
        assert_eq!(
            refused(save("nope", "t1", None)).reason(),
            Some("not_found")
        );
    }

    #[test]
    fn without_a_templates_page_the_overlay_shows_one_beside_the_copy() {
        let mut pages = state().pages;
        for id in ["tpls", "meeting", "rowt"] {
            pages.remove(id);
        }
        let changed = reduce(&mut pages, &save("plain", "t1", None))
            .unwrap()
            .unwrap();
        assert_eq!(changed, ["templates-t1", "t1"]);
        assert_eq!(
            (
                pages["templates-t1"].kind,
                pages["templates-t1"].path.as_str()
            ),
            (PageKind::Templates, "Templates.md")
        );
        assert_eq!(pages["t1"].path, "Templates/Plain.md");
    }

    #[test]
    fn an_empty_template_of_a_database() {
        let create = |title: Option<&str>| Command::PageCreateTemplate {
            id: "t1".into(),
            template_for: "db".into(),
            now: NOW,
            title: title.map(Into::into),
        };
        let mut pages = state().pages;
        reduce(&mut pages, &create(Some("Interview")))
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                pages["t1"].path.as_str(),
                pages["t1"].extra.get("templateFor")
            ),
            ("Templates/Interview.md", Some(&json!("db")))
        );
        assert_eq!(
            planned_one(&create(Some("  Interview\n"))),
            Planned::CreateTemplate {
                new_id: "t1".into(),
                title: "Interview".into(),
                template_for: "db".into()
            }
        );
        let state = state();
        let not_database = Command::PageCreateTemplate {
            id: "t1".into(),
            template_for: "plain".into(),
            now: NOW,
            title: None,
        };
        assert_eq!(
            planned(&state, &not_database).unwrap_err().reason(),
            Some("not_database")
        );
        let taken = Command::PageCreateTemplate {
            id: "plain".into(),
            template_for: "db".into(),
            now: NOW,
            title: None,
        };
        assert_eq!(
            planned(&state, &taken).unwrap_err().reason(),
            Some("exists")
        );
    }

    #[test]
    fn a_template_made_with_no_title_has_an_empty_title_and_is_filed_as_untitled() {
        for title in [None, Some(""), Some("  \n ")] {
            let create = Command::PageCreateTemplate {
                id: "t1".into(),
                template_for: "db".into(),
                now: NOW,
                title: title.map(Into::into),
            };
            let mut pages = state().pages;
            assert_eq!(reduce(&mut pages, &create).unwrap().unwrap(), ["t1"]);
            // the overlay holds no title, as a page made with `page.create` and none does, not "Untitled template"
            assert_eq!(pages["t1"].title, "", "{title:?}");
            assert_eq!(
                (pages["t1"].path.as_str(), pages["t1"].display_title()),
                ("Templates/Untitled.md", "Untitled")
            );
            // the vault is told `Untitled`, which it stores as no title when the file is `Untitled.md`, and as that
            // title when the file is `Untitled 2.md`; an empty one would read back as "Untitled 2"
            assert_eq!(
                planned_one(&create),
                Planned::CreateTemplate {
                    new_id: "t1".into(),
                    title: "Untitled".into(),
                    template_for: "db".into()
                },
                "{title:?}"
            );
        }
        // a second one is a numbered file with the same title
        let mut pages = state().pages;
        for id in ["t1", "t2"] {
            let create = Command::PageCreateTemplate {
                id: id.into(),
                template_for: "db".into(),
                now: NOW,
                title: None,
            };
            reduce(&mut pages, &create).unwrap().unwrap();
        }
        assert_eq!(
            (pages["t2"].path.as_str(), pages["t2"].title.as_str()),
            ("Templates/Untitled 2.md", "")
        );
    }

    #[test]
    fn a_row_made_from_an_untitled_template_is_untitled_and_one_from_a_titled_template_takes_its_title()
     {
        let mut state = state();
        let create = Command::PageCreateTemplate {
            id: "blank".into(),
            template_for: "db".into(),
            now: NOW,
            title: None,
        };
        reduce(&mut state.pages, &create).unwrap().unwrap();
        let mut titled = page(
            "rowt2",
            Some("tpls"),
            "Templates/Call {{date}}.md",
            "Call {{date}}",
        );
        titled.extra.insert("templateFor".into(), json!("db"));
        state.pages.insert("rowt2".into(), titled);

        // from the empty-titled template, as the overlay holds it, and as the index reads it back (`Untitled`)
        for blank in [None, Some("Untitled")] {
            let mut state = state.clone();
            if let Some(read_back) = blank {
                state.pages.get_mut("blank").unwrap().title = read_back.into();
            }
            let Planned::CreateFromTemplate { title, values, .. } =
                planned_one_in(&state, &from_template("r", "blank", Some("db"), None))
            else {
                panic!()
            };
            assert_eq!(
                (title.as_str(), values.title.as_str()),
                ("Untitled", "Untitled"),
                "{blank:?}"
            );
            let mut pages = state.pages.clone();
            reduce(&mut pages, &from_template("r", "blank", Some("db"), None))
                .unwrap()
                .unwrap();
            assert_eq!(
                (pages["r"].title.as_str(), pages["r"].path.as_str()),
                ("Untitled", "Tracker/Untitled.md"),
                "{blank:?}"
            );
        }
        // a titled template still gives its filled title
        let Planned::CreateFromTemplate { title, .. } =
            planned_one_in(&state, &from_template("r", "rowt2", Some("db"), None))
        else {
            panic!()
        };
        assert_eq!(title, "Call 2026-11-15");
        let mut pages = state.pages.clone();
        reduce(&mut pages, &from_template("r", "rowt2", Some("db"), None))
            .unwrap()
            .unwrap();
        assert_eq!(pages["r"].path, "Tracker/Call 2026-11-15.md");
    }

    #[test]
    fn a_value_with_a_placeholder_survives_the_frontmatter_writer_and_is_filled_in_the_copy() {
        // what the editor's `page.setFields` writes for a text value of a template
        let values = [
            "{{date}}",
            "{{title}}",
            "Due {{date}} at {{time}}",
            "{{date:MMM D}}",
            "{{",
            "[{{date}}]",
        ];
        let mut set = Map::new();
        set.insert("id".into(), json!("t1"));
        set.insert("templateFor".into(), json!("db"));
        for (n, value) in values.iter().enumerate() {
            set.insert(format!("k{n}"), json!(value));
        }
        let bytes = crate::frontmatter_patch::patch_frontmatter(
            b"---\nid: \"t1\"\n---\nBody {{date}}\n",
            &set,
        )
        .bytes;
        let text = String::from_utf8(bytes.clone()).unwrap();
        let read = read_page_text(&text);
        assert!(read.error.is_none(), "{text}");
        for (n, value) in values.iter().enumerate() {
            assert_eq!(
                read.extra.get(&format!("k{n}")),
                Some(&json!(value)),
                "{value} in\n{text}"
            );
        }
        // a placeholder at the start is quoted, or YAML would read `{{date}}` as a mapping
        assert!(text.contains("k0: \"{{date}}\""), "{text}");
        let filled =
            String::from_utf8(fill_bytes(&bytes, &values_at(NOW, Some(540), "Acme"))).unwrap();
        let read = read_page_text(&filled);
        assert_eq!(read.extra.get("k0"), Some(&json!("2026-11-15")));
        assert_eq!(read.extra.get("k1"), Some(&json!("Acme")));
        assert_eq!(
            read.extra.get("k2"),
            Some(&json!("Due 2026-11-15 at 08:30"))
        );
        assert!(filled.ends_with("Body 2026-11-15\n"), "{filled}");
    }

    const STARTER: &str = "---\ntitle: \"Plan {{date:MMM D}}\"\nicon: \"📚\"\nkind: database\ndatabase:\n  properties:\n    - {id: s, name: Status, type: select, options: [{id: a, name: Reading, color: blue}]}\n  views:\n    - {id: v, name: Table, type: table}\n---\nStarted on {{date}}.\n";

    fn file(path: &str, text: &str) -> crate::starter::StarterFile {
        crate::starter::StarterFile {
            path: path.into(),
            text: text.into(),
        }
    }

    fn starter_files() -> Vec<crate::starter::StarterFile> {
        vec![
            file("Plan.md", STARTER),
            file("Plan/Book.md", "---\nStatus: Reading\n---\nA row\n"),
            file(
                "Templates/Next.md",
                "---\ntemplateFor: \"Plan.md\"\n---\nOn {{date}}\n",
            ),
        ]
    }

    fn starter(parent: Option<&str>, title: Option<&str>) -> Command {
        Command::PageCreateFromFolder {
            id: "n".into(),
            parent_id: parent.map(Into::into),
            now: NOW,
            files: starter_files(),
            title: title.map(Into::into),
            tz_offset_minutes: Some(540),
            literal: None,
        }
    }

    #[test]
    fn the_bridge_json_of_create_from_folder_has_a_list_of_files() {
        let command: Command = serde_json::from_value(json!({
            "type": "page.createFromFolder", "id": "n", "parentId": null, "now": 5,
            "files": [{"path": "A.md", "text": "x"}], "tzOffsetMinutes": 540
        }))
        .unwrap();
        assert_eq!(
            command,
            Command::PageCreateFromFolder {
                id: "n".into(),
                parent_id: None,
                now: 5.0,
                files: vec![file("A.md", "x")],
                title: None,
                tz_offset_minutes: Some(540),
                literal: None,
            }
        );
        assert_eq!(command.page_id().map(String::as_str), Some("n"));
        assert_eq!(
            serde_json::to_value(&command).unwrap(),
            json!({"type": "page.createFromFolder", "id": "n", "parentId": null, "now": 5.0, "files": [{"path": "A.md", "text": "x"}], "tzOffsetMinutes": 540})
        );
        // the old single-file command is gone
        assert!(serde_json::from_value::<Command>(json!({"type": "page.createFromFile", "id": "n", "parentId": null, "now": 5, "text": "x"})).is_err());
    }

    #[test]
    fn a_starter_folder_is_one_step_with_the_roots_filled_title_and_the_local_day() {
        let state = state();
        let steps = planned(&state, &starter(None, None)).unwrap();
        let [
            Planned::CreateFromFolder {
                new_id,
                parent_id,
                title,
                values,
                starter: read,
            },
        ] = steps.as_slice()
        else {
            panic!("{steps:?}")
        };
        assert_eq!(
            (new_id.as_str(), parent_id.as_ref(), title.as_str()),
            ("n", None, "Plan Nov 15")
        );
        assert_eq!(values.title, "Plan Nov 15");
        assert_eq!(
            fill_template("{{date}} {{time}}", values),
            "2026-11-15 08:30"
        );
        let paths: Vec<&str> = read.pages.iter().map(|page| page.path.as_str()).collect();
        assert_eq!(paths, ["Plan.md", "Plan/Book.md", "Templates/Next.md"]);
        // a given title wins, in one line
        let Planned::CreateFromFolder { title, values, .. } =
            planned_one_in(&state, &starter(Some("plain"), Some(" Books\n 2 ")))
        else {
            panic!()
        };
        assert_eq!(
            (title.as_str(), values.title.as_str()),
            ("Books 2", "Books 2")
        );
    }

    #[test]
    fn a_starter_folder_is_refused_for_the_index_the_files_and_a_taken_id() {
        let state = state();
        let refused = |command: Command| planned(&state, &command).unwrap_err();
        let with_files = |files: Vec<crate::starter::StarterFile>| Command::PageCreateFromFolder {
            id: "n".into(),
            parent_id: None,
            now: NOW,
            files,
            title: None,
            tz_offset_minutes: None,
            literal: None,
        };
        assert_eq!(
            refused(with_files(vec![file("Plan.md", "---\n: [\n---\nx")])).reason(),
            Some("frontmatter_error")
        );
        assert_eq!(refused(with_files(vec![])).reason(), Some("starter_empty"));
        assert_eq!(
            refused(with_files(vec![file("Plan.md", ""), file("Other.md", "")])).reason(),
            Some("starter_root")
        );
        assert_eq!(
            refused(with_files(vec![
                file("Plan.md", ""),
                file("Templates/T.md", "---\ntemplateFor: \"Plan.md\"\n---\n")
            ]))
            .reason(),
            Some("starter_template_for")
        );
        let mut taken = starter(None, None);
        if let Command::PageCreateFromFolder { id, .. } = &mut taken {
            *id = "plain".into();
        }
        assert_eq!(refused(taken).reason(), Some("exists"));
        let mut bad = starter(None, None);
        if let Command::PageCreateFromFolder { id, .. } = &mut bad {
            *id = "bad id".into();
        }
        assert_eq!(refused(bad).reason(), Some("invalid_id"));
        assert_eq!(
            refused(starter(Some("nope"), None)).reason(),
            Some("not_found")
        );
        let mut trashed = state.clone();
        trashed.pages.get_mut("plain").unwrap().trashed_at = Some(1.0);
        assert_eq!(
            planned(&trashed, &starter(Some("plain"), None))
                .unwrap_err()
                .reason(),
            Some("in_trash")
        );
    }

    #[test]
    fn the_overlay_shows_the_root_of_a_starter_with_its_database() {
        let mut pages = state().pages;
        assert_eq!(
            reduce(&mut pages, &starter(Some("plain"), Some("Books")))
                .unwrap()
                .unwrap(),
            ["n"]
        );
        let made = &pages["n"];
        assert_eq!(
            (made.title.as_str(), made.path.as_str(), made.kind),
            ("Books", "Plain/Books.md", PageKind::Database)
        );
        assert_eq!(made.database.as_ref().map(|d| d.properties.len()), Some(1));
        assert_eq!(made.icon.as_deref(), Some("📚"));
        // its rows and templates are not in the overlay: the vault draws their ids
        assert_eq!(pages.len(), state().pages.len() + 1);
        let mut pages = state().pages;
        reduce(&mut pages, &starter(None, None)).unwrap().unwrap();
        assert_eq!(pages["n"].path, "Plan Nov 15.md");
        assert_eq!(
            reduce(&mut pages, &starter(None, None))
                .unwrap()
                .unwrap_err()
                .reason(),
            Some("exists")
        );
    }

    #[test]
    fn a_literal_starter_keeps_placeholders_in_its_title_and_text() {
        let command = |literal| Command::PageCreateFromFolder {
            id: "n".into(),
            parent_id: None,
            now: NOW,
            files: vec![file(
                "Notes.md",
                "---\ntitle: \"Log {{date}}\"\n---\nHi {{title}} on {{date}}\n",
            )],
            title: None,
            tz_offset_minutes: Some(540),
            literal,
        };
        let state = state();
        let Planned::CreateFromFolder { title, starter, .. } =
            planned_one_in(&state, &command(Some(true)))
        else {
            panic!()
        };
        assert_eq!(title, "Log {{date}}");
        assert!(starter.literal);
        // without the flag the placeholders are filled, as for a starter of the app
        let Planned::CreateFromFolder { title, starter, .. } =
            planned_one_in(&state, &command(None))
        else {
            panic!()
        };
        assert_eq!(title, "Log 2026-11-15");
        assert!(!starter.literal);
        let mut pages = state.pages;
        reduce(&mut pages, &command(Some(true))).unwrap().unwrap();
        assert_eq!(pages["n"].title, "Log {{date}}");
    }

    // ---- page.applyTemplate

    fn blank_file(id: &str, extra: &str) -> crate::commands::PageFile {
        crate::commands::PageFile {
            path: "Draft.md".into(),
            revision: "r1".into(),
            bytes: format!("---\nid: \"{id}\"\n{extra}---\n").into_bytes(),
        }
    }

    /// `state()` and an empty page `draft` (`Untitled`) under `plain`, with its file.
    fn state_with_draft() -> (WorkspaceState, PageFiles) {
        let mut state = state();
        let mut draft = page("draft", Some("plain"), "Plain/Draft.md", "Untitled");
        draft.order_key = None;
        state.pages.insert("draft".into(), draft);
        let mut files = PageFiles::default();
        files.files.insert("draft".into(), blank_file("draft", ""));
        (state, files)
    }

    fn apply(template: Option<&str>, files: Option<Vec<crate::starter::StarterFile>>) -> Command {
        apply_command("draft", template, files, NOW)
    }

    fn apply_command(
        id: &str,
        template: Option<&str>,
        files: Option<Vec<crate::starter::StarterFile>>,
        now: f64,
    ) -> Command {
        Command::PageApplyTemplate {
            id: id.into(),
            template_id: template.map(Into::into),
            folder_files: files,
            now,
            tz_offset_minutes: Some(540),
        }
    }

    fn plan_apply(
        state: &WorkspaceState,
        files: &PageFiles,
        command: &Command,
    ) -> Result<Vec<Planned>, Rejection> {
        plan(state, files, command).expect("a template command")
    }

    #[test]
    fn the_bridge_json_of_apply_template_names_one_source() {
        let command: Command = serde_json::from_value(json!({
            "type": "page.applyTemplate", "id": "p", "templateId": "t", "now": 5, "tzOffsetMinutes": 540
        })).unwrap();
        assert_eq!(command, apply_command("p", Some("t"), None, 5.0));
        assert_eq!(command.page_id().map(String::as_str), Some("p"));
        let starter: Command = serde_json::from_value(json!({
            "type": "page.applyTemplate", "id": "p", "folderFiles": [{"path": "A.md", "text": "x"}], "now": 5, "tzOffsetMinutes": 540
        })).unwrap();
        assert_eq!(
            starter,
            apply_command("p", None, Some(vec![file("A.md", "x")]), 5.0)
        );
        // absent sources are left out
        assert_eq!(
            serde_json::to_value(&command).unwrap(),
            json!({"type": "page.applyTemplate", "id": "p", "templateId": "t", "now": 5.0, "tzOffsetMinutes": 540})
        );
    }

    #[test]
    fn an_empty_page_is_planned_to_take_the_template_and_its_title_when_it_has_none_of_its_own() {
        let (state, files) = state_with_draft();
        let planned = plan_apply(&state, &files, &apply(Some("meeting"), None)).unwrap();
        let [
            Planned::ApplyTemplate {
                id,
                template_id,
                title,
                values,
            },
        ] = planned.as_slice()
        else {
            panic!("{planned:?}")
        };
        // the title is the template's with the local day (23:30 UTC is already the 15th in Seoul)
        assert_eq!(
            (id.as_str(), template_id.as_str(), title.as_str()),
            ("draft", "meeting", "Meeting 2026-11-15")
        );
        assert_eq!(values.title, "Meeting 2026-11-15");

        // `Untitled 2` is as default as `Untitled`; a title somebody typed stays
        for (own, expected) in [
            ("Untitled 2", "Meeting 2026-11-15"),
            ("Standup", "Standup"),
            ("Untitled thoughts", "Untitled thoughts"),
        ] {
            let mut state = state.clone();
            state.pages.get_mut("draft").unwrap().title = own.into();
            let planned = plan_apply(&state, &files, &apply(Some("meeting"), None)).unwrap();
            let [Planned::ApplyTemplate { title, values, .. }] = planned.as_slice() else {
                panic!("{planned:?}")
            };
            assert_eq!(
                (title.as_str(), values.title.as_str()),
                (expected, expected),
                "{own}"
            );
        }
    }

    #[test]
    fn a_starter_is_planned_with_the_title_of_its_root() {
        let (state, files) = state_with_draft();
        let planned = plan_apply(&state, &files, &apply(None, Some(starter_files()))).unwrap();
        let [
            Planned::ApplyFromFolder {
                id,
                title,
                values,
                starter,
            },
        ] = planned.as_slice()
        else {
            panic!("{planned:?}")
        };
        assert_eq!(
            (id.as_str(), title.as_str(), values.title.as_str()),
            ("draft", "Plan Nov 15", "Plan Nov 15")
        );
        assert_eq!(starter.pages.len(), 3);
    }

    #[test]
    fn a_page_that_is_not_empty_is_refused_with_not_empty_and_the_same_page_empty_is_planned() {
        let (state, files) = state_with_draft();
        // control: the empty page is planned
        assert!(plan_apply(&state, &files, &apply(Some("meeting"), None)).is_ok());

        let with = |text: &str| {
            let mut files = files.clone();
            files.files.get_mut("draft").unwrap().bytes = text.as_bytes().to_vec();
            files
        };
        let refused = |files: &PageFiles, state: &WorkspaceState| {
            plan_apply(state, files, &apply(Some("meeting"), None))
                .unwrap_err()
                .reason()
                .map(str::to_owned)
        };
        for (what, text) in [
            ("a body", "---\nid: \"draft\"\n---\nHello\n"),
            ("a property", "---\nid: \"draft\"\nStatus: Applied\n---\n"),
            ("an icon", "---\nid: \"draft\"\nicon: \"📝\"\n---\n"),
            ("a cover", "---\nid: \"draft\"\ncover: \"#ff0000\"\n---\n"),
            ("tags", "---\nid: \"draft\"\ntags: [a]\n---\n"),
        ] {
            assert_eq!(
                refused(&with(text), &state).as_deref(),
                Some("not_empty"),
                "{what}"
            );
        }
        // a body of white space only is empty
        assert!(
            plan_apply(
                &state,
                &with("---\nid: \"draft\"\n---\n\n  \n"),
                &apply(Some("meeting"), None)
            )
            .is_ok()
        );
        // a subpage, a database and a page that is not UTF-8
        let mut parent = state.clone();
        parent.pages.insert(
            "sub".into(),
            page("sub", Some("draft"), "Plain/Draft/Sub.md", "Sub"),
        );
        assert_eq!(
            refused(&files, &parent).as_deref(),
            Some("not_empty"),
            "a subpage"
        );
        let mut database = state.clone();
        database.pages.get_mut("draft").unwrap().kind = PageKind::Database;
        assert_eq!(
            refused(&files, &database).as_deref(),
            Some("not_empty"),
            "a database"
        );
        let mut bytes = files.clone();
        bytes.files.get_mut("draft").unwrap().bytes = vec![0xff, 0xfe];
        assert_eq!(
            refused(&bytes, &state).as_deref(),
            Some("not_empty"),
            "bytes"
        );
    }

    #[test]
    fn the_source_page_and_the_target_are_checked() {
        let (state, files) = state_with_draft();
        let reason = |command: &Command| {
            plan_apply(&state, &files, command)
                .unwrap_err()
                .reason()
                .map(str::to_owned)
        };
        assert_eq!(reason(&apply(None, None)).as_deref(), Some("invalid"));
        assert_eq!(
            reason(&apply(Some("meeting"), Some(starter_files()))).as_deref(),
            Some("invalid")
        );
        assert_eq!(
            reason(&apply(Some("nope"), None)).as_deref(),
            Some("not_found")
        );
        assert_eq!(
            reason(&apply(Some("tpls"), None)).as_deref(),
            Some("templates_page")
        );
        assert_eq!(
            reason(&apply(Some("draft"), None)).as_deref(),
            Some("into_itself")
        );
        // a page below the template it is filled with
        let mut below = state.clone();
        below.pages.get_mut("draft").unwrap().parent_id = Some("meeting".into());
        assert_eq!(
            plan_apply(&below, &files, &apply(Some("meeting"), None))
                .unwrap_err()
                .reason(),
            Some("into_itself")
        );
        // an unknown page and a page whose file was not given
        let unknown = apply_command("nope", Some("meeting"), None, NOW);
        assert_eq!(
            plan_apply(&state, &files, &unknown).unwrap_err().reason(),
            Some("not_found")
        );
        assert_eq!(
            plan_apply(&state, &PageFiles::default(), &apply(Some("meeting"), None))
                .unwrap_err()
                .reason(),
            Some("not_found")
        );
        // a bad starter is the starter's refusal
        let bad = vec![file("A.md", "x"), file("B.md", "y")];
        assert_eq!(
            plan_apply(&state, &files, &apply(None, Some(bad)))
                .unwrap_err()
                .code,
            RejectCode::Invalid
        );
    }

    #[test]
    fn the_overlay_shows_the_template_on_the_page_it_fills_and_keeps_its_place() {
        let (mut state, _) = state_with_draft();
        let mut meeting = state.pages["meeting"].clone();
        meeting.icon = Some("📝".into());
        meeting.tags = vec!["weekly".into()];
        meeting.cover = Some("#112233".into());
        state.pages.insert("meeting".into(), meeting);
        let mut pages = state.pages.clone();
        let changed = reduce(&mut pages, &apply(Some("meeting"), None))
            .unwrap()
            .unwrap();
        assert_eq!(changed, vec!["draft".to_owned()]);
        let filled = &pages["draft"];
        assert_eq!(
            (
                filled.id.as_str(),
                filled.parent_id.as_deref(),
                filled.path.as_str()
            ),
            ("draft", Some("plain"), "Plain/Draft.md")
        );
        assert_eq!(filled.title, "Meeting 2026-11-15");
        assert_eq!(
            (
                filled.icon.as_deref(),
                filled.cover.as_deref(),
                filled.tags.clone()
            ),
            (Some("📝"), Some("#112233"), vec!["weekly".to_owned()])
        );
        assert_eq!(filled.extra.get("note"), Some(&json!("kept")));
        assert_eq!(filled.updated_at, NOW);
        // the template is as it was
        assert_eq!(pages["meeting"], state.pages["meeting"]);

        // a database starter turns the page into a database
        let mut pages = state.pages.clone();
        reduce(&mut pages, &apply(None, Some(starter_files())))
            .unwrap()
            .unwrap();
        let filled = &pages["draft"];
        assert_eq!(
            (filled.kind, filled.title.as_str(), filled.path.as_str()),
            (PageKind::Database, "Plan Nov 15", "Plain/Draft.md")
        );
        assert_eq!(filled.database.as_ref().unwrap().views.len(), 1);
        assert_eq!(filled.parent_id.as_deref(), Some("plain"));

        // the overlay refuses what the plan refuses: a page with a subpage
        let mut parent = state.pages.clone();
        parent.insert(
            "sub".into(),
            page("sub", Some("draft"), "Plain/Draft/Sub.md", "Sub"),
        );
        assert_eq!(
            reduce(&mut parent, &apply(Some("meeting"), None))
                .unwrap()
                .unwrap_err()
                .reason(),
            Some("not_empty")
        );
        assert_eq!(
            parent["draft"].title, "Untitled",
            "a refused command changes nothing"
        );
    }
}

#[cfg(test)]
mod run_due_tests {
    use super::*;
    use crate::commands::PageFile;
    use crate::ops::Change;
    use serde_json::json;

    /// 2026-11-18 (a Wednesday) 03:00 UTC; 2026-11-18 12:00 in Seoul.
    const NOW: f64 = 1_794_970_800_000.0;

    fn page(id: &str, parent: Option<&str>, path: &str, title: &str) -> PageMeta {
        let mut page = PageMeta::new(id.into(), parent.map(Into::into), path.into());
        page.title = title.into();
        page.id_stored = true;
        page
    }

    /// A Templates page with the weekly template `review` (into `[[Work]]`, one subpage `agenda`), the page Work, and a
    /// plain page. `Templates/Review.md` is the template's file.
    fn state() -> WorkspaceState {
        let mut templates = page("tpls", None, "Templates.md", "Templates");
        templates.kind = PageKind::Templates;
        let mut review = page(
            "review",
            Some("tpls"),
            "Templates/Review.md",
            "Review {{date}}",
        );
        review.extra.insert("repeat".into(), json!("weekly"));
        review.extra.insert("repeat-into".into(), json!("[[Work]]"));
        let agenda = page(
            "agenda",
            Some("review"),
            "Templates/Review/Agenda.md",
            "Agenda",
        );
        let work = page("work", None, "Work.md", "Work");
        let mut state = WorkspaceState::default();
        for p in [templates, review, agenda, work] {
            state.pages.insert(p.id.clone(), p);
        }
        state
    }

    fn files(state: &WorkspaceState) -> PageFiles {
        let mut files = PageFiles::default();
        for (id, page) in &state.pages {
            if is_page_file(&page.path) {
                files.files.insert(
                    id.clone(),
                    PageFile {
                        path: page.path.clone(),
                        revision: format!("rev-{id}"),
                        bytes: Vec::new(),
                    },
                );
            }
        }
        files
    }

    fn run(state: &WorkspaceState, today: &str) -> RunDue {
        run_due(state, &files(state), today, NOW, Some(540)).unwrap()
    }

    fn marked(
        id: &str,
        template: &str,
        period: &str,
        parent: Option<&str>,
        path: &str,
    ) -> PageMeta {
        let mut made = page(id, parent, path, "Review 2026-11-18");
        made.extra.insert("repeat-of".into(), json!(template));
        made.extra.insert("repeat-period".into(), json!(period));
        made
    }

    #[test]
    fn recurring_a_due_template_is_planned_into_its_destination_with_the_marker_and_the_period() {
        let run = run(&state(), "2026-11-18");
        let [step] = run.steps.as_slice() else {
            panic!("{run:?}")
        };
        assert_eq!(
            (step.template_id.as_str(), step.period.as_str()),
            ("review", "2026-11-16"),
            "the Monday of the week"
        );
        assert_eq!(
            (step.existing.as_deref(), step.parent_id.as_deref()),
            (None, Some("work"))
        );
        assert_eq!(step.title, "Review 2026-11-18");
        assert_eq!(
            fill_template("{{time}}", &step.values),
            "12:00",
            "the caller's zone fills the placeholders"
        );
        assert_eq!(step.keys.get("repeat-of"), Some(&json!("review")));
        assert_eq!(step.keys.get("repeat-period"), Some(&json!("2026-11-16")));
        // the made page repeats nothing itself
        for key in ["repeat", "repeat-into"] {
            assert_eq!(
                step.keys.get(key),
                Some(&Value::Null),
                "{key} is removed from the copy"
            );
        }
        let Change::FrontmatterPatch { set } = &step.last.change else {
            panic!("{:?}", step.last)
        };
        assert_eq!(
            (step.last.path.as_str(), set),
            (
                "Templates/Review.md",
                &Map::from_iter([("repeat-last".to_owned(), json!("2026-11-16"))])
            )
        );
        assert_eq!(step.last.base.as_deref(), Some("rev-review"));
        assert!(run.skipped.is_empty() && run.orphans.is_empty());
    }

    #[test]
    fn recurring_the_period_once_made_is_not_due_again_the_same_week_and_is_in_the_next() {
        let mut state = state();
        state
            .pages
            .get_mut("review")
            .unwrap()
            .extra
            .insert("repeat-last".into(), json!("2026-11-16"));
        assert!(
            run(&state, "2026-11-18").steps.is_empty(),
            "run twice on one day: nothing the second time"
        );
        assert!(
            run(&state, "2026-11-22").steps.is_empty(),
            "still that week"
        );
        let next = run(&state, "2026-11-23");
        assert_eq!(next.steps.len(), 1, "the next week makes a second page");
        assert_eq!(next.steps[0].period, "2026-11-23");
    }

    #[test]
    fn recurring_a_marked_page_that_is_there_stops_a_new_one_and_only_records_the_period() {
        // a crash after the root page and before `repeat-last`, or a page another device made that has synced since
        let mut state = state();
        let made = marked(
            "made",
            "review",
            "2026-11-16",
            Some("work"),
            "Work/Review 2026-11-18.md",
        );
        state.pages.insert("made".into(), made);
        let run = run(&state, "2026-11-18");
        let [step] = run.steps.as_slice() else {
            panic!("{run:?}")
        };
        assert_eq!(step.existing.as_deref(), Some("made"));
        assert!(
            matches!(&step.last.change, Change::FrontmatterPatch { set } if set.get("repeat-last") == Some(&json!("2026-11-16")))
        );

        // the marker of another period, or of another template, does not count
        for (template, period) in [("review", "2026-11-09"), ("other", "2026-11-16")] {
            let mut state = state.clone();
            state.pages.insert(
                "made".into(),
                marked(
                    "made",
                    template,
                    period,
                    Some("work"),
                    "Work/Review 2026-11-18.md",
                ),
            );
            assert_eq!(
                self::run(&state, "2026-11-18").steps[0].existing,
                None,
                "{template} {period}"
            );
        }
        // a marked page in the trash is not a page for the period
        let mut trashed = state.clone();
        trashed.pages.get_mut("made").unwrap().trashed_at = Some(1.0);
        assert_eq!(self::run(&trashed, "2026-11-18").steps[0].existing, None);
        let mut inside = state.clone();
        inside.pages.get_mut("work").unwrap().trashed_at = Some(1.0);
        assert!(
            self::run(&inside, "2026-11-18").steps.is_empty(),
            "the destination is in the trash"
        );
        assert_eq!(
            self::run(&inside, "2026-11-18").skipped[0].reason,
            "repeat_into_missing",
            "a trashed destination is not found"
        );
    }

    #[test]
    fn recurring_a_template_of_a_database_makes_a_row_unless_it_names_another_destination() {
        let mut state = state();
        let mut db = page("db", None, "Tracker.md", "Tracker");
        db.kind = PageKind::Database;
        db.database = Some(crate::model::DatabaseDef::default());
        state.pages.insert("db".into(), db);
        let review = state.pages.get_mut("review").unwrap();
        review.extra.shift_remove("repeat-into");
        review.extra.insert("templateFor".into(), json!("db"));
        let run_a = run(&state, "2026-11-18");
        assert_eq!(run_a.steps[0].parent_id.as_deref(), Some("db"));
        assert_eq!(
            run_a.steps[0].keys.get("templateFor"),
            Some(&Value::Null),
            "the copy is a row, not a template"
        );

        state
            .pages
            .get_mut("review")
            .unwrap()
            .extra
            .insert("Repeat-Into".into(), json!("Work"));
        assert_eq!(
            run(&state, "2026-11-18").steps[0].parent_id.as_deref(),
            Some("work"),
            "repeat-into wins, found by any case"
        );

        // no destination at all: the top level
        let review = state.pages.get_mut("review").unwrap();
        review.extra.shift_remove("Repeat-Into");
        review.extra.shift_remove("templateFor");
        assert_eq!(run(&state, "2026-11-18").steps[0].parent_id, None);
    }

    #[test]
    fn recurring_a_destination_that_is_named_and_gone_is_skipped_and_not_replaced_by_another_place()
    {
        let mut state = state();
        state.pages.remove("work");
        let run = run(&state, "2026-11-18");
        assert!(run.steps.is_empty());
        assert_eq!(
            run.skipped,
            vec![RepeatSkipped {
                template_id: "review".into(),
                reason: "repeat_into_missing".into()
            }]
        );

        // a database that templateFor names and that is gone
        let mut state = self::state();
        let review = state.pages.get_mut("review").unwrap();
        review.extra.shift_remove("repeat-into");
        review.extra.insert("templateFor".into(), json!("gone"));
        assert_eq!(
            self::run(&state, "2026-11-18").skipped[0].reason,
            "template_for_missing"
        );

        // a template whose file the caller did not give is skipped too
        let state = self::state();
        let run = run_due(&state, &PageFiles::default(), "2026-11-18", NOW, None).unwrap();
        assert_eq!(run.skipped[0].reason, "no_file");
    }

    #[test]
    fn recurring_a_folder_with_no_page_file_named_like_the_made_page_is_an_orphan_of_a_template_with_subpages()
     {
        // the subpages were made, the root was not: a folder page `Review 2026-11-11` under Work with `Agenda` in it
        let mut state = state();
        state.pages.insert(
            "lost".into(),
            page(
                "lost",
                Some("work"),
                "Work/Review 2026-11-11",
                "Review 2026-11-11",
            ),
        );
        state.pages.insert(
            "lost-sub".into(),
            page(
                "lost-sub",
                Some("lost"),
                "Work/Review 2026-11-11/Agenda.md",
                "Agenda",
            ),
        );
        // a page file with that name is a page, and a folder of another name is not an orphan
        state.pages.insert(
            "made".into(),
            page(
                "made",
                Some("work"),
                "Work/Review 2026-11-04.md",
                "Review 2026-11-04",
            ),
        );
        state.pages.insert(
            "other".into(),
            page("other", Some("work"), "Work/Notes", "Notes"),
        );
        let run = run(&state, "2026-11-18");
        assert_eq!(
            run.orphans,
            vec![RepeatOrphan {
                template_id: "review".into(),
                id: "lost".into(),
                path: "Work/Review 2026-11-11".into(),
                title: "Review 2026-11-11".into(),
            }]
        );
        assert_eq!(
            run.steps.len(),
            1,
            "an orphan is reported, never reused: the page is still made"
        );

        // a template with no subpage leaves no orphan behind it
        state.pages.remove("agenda");
        assert!(self::run(&state, "2026-11-18").orphans.is_empty());
    }

    #[test]
    fn recurring_the_title_pattern_of_a_template_matches_what_it_makes() {
        use crate::recurring::title_matches;
        assert!(title_matches("Review {{date}}", "Review 2026-11-11"));
        assert!(
            title_matches("Review {{date}}", "Review "),
            "the placeholder may be empty"
        );
        assert!(
            title_matches("Weekly review", "Weekly review 2"),
            "a numbered file name"
        );
        assert!(title_matches(
            "{{date}} standup {{time}}",
            "2026-11-11 standup 09:00"
        ));
        assert!(!title_matches("Weekly review", "Weekly reviews"));
        assert!(!title_matches("Review {{date}}", "Notes 2026-11-11"));
        assert!(!title_matches(
            "{{date}} standup",
            "2026-11-11 standup extra"
        ));
    }

    #[test]
    fn recurring_a_day_that_is_not_a_date_is_refused_and_the_command_reads_the_bridge_json() {
        let state = state();
        for today in ["tomorrow", "2026-02-30", "2026-11-18T10:00", ""] {
            let refused = run_due(&state, &files(&state), today, NOW, None).unwrap_err();
            assert_eq!(refused.reason(), Some("invalid_date"), "{today}");
        }
        let command: Command = serde_json::from_value(json!({"type": "templates.runDue", "today": "2026-11-18", "now": 5, "tzOffsetMinutes": 540})).unwrap();
        assert_eq!(
            command,
            Command::TemplatesRunDue {
                today: "2026-11-18".into(),
                now: 5.0,
                tz_offset_minutes: Some(540)
            }
        );
        assert!(command.page_id().is_none());
        let Planned::RunDue(plan) = plan(&state, &files(&state), &command)
            .unwrap()
            .unwrap()
            .remove(0)
        else {
            panic!()
        };
        assert_eq!(plan.steps.len(), 1);
        // the editor's overlay cannot show pages the vault names: the command is the host's
        let mut pages = state.pages.clone();
        assert_eq!(
            reduce(&mut pages, &command).unwrap().unwrap_err().reason(),
            Some("host_only")
        );
    }
}
