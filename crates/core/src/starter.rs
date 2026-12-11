//! A starter is a tiny vault: the files of a folder of the app (`apple/Resources/Starters/<Title>/`), which
//! `page.createFromFolder` copies into the user's vault in one operation.
//!
//! The files are given by their path inside the starter:
//!
//! - `<Title>.md` is the root page, the only file with no folder in its path;
//! - `<Title>/…` are the root's rows (when it is a database) or subpages, in the vault's usual layout;
//! - `Templates/…` are templates, copied under the vault's Templates page. A page there with
//!   `templateFor: "<path of a database page of the starter>"` is a row template of that database, and the
//!   copy's `templateFor` is the id of the database's copy.
//!
//! This module is pure: it checks and orders the files (`read_starter`), fills the day offsets that sample rows
//! use (`expand_day_offsets`) and answers the links between the pages of the starter (`StarterResolver`), so the
//! vault can point them at the copies (`Before::remapped`). Writing is `basa_vault::starter`.

use crate::daily::Date;
use crate::envelope::MAX_PAGE_BYTES;
use crate::markdown::{FileRef, Resolver};
use crate::model::{PageId, PageKind};
use crate::ops::{RejectCode, Rejection};
use crate::page_file::read_page_text;
use crate::templates::{DateTime, format_date};
use crate::vault_paths::{basename, resolve_relative, strip_extension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The folder of a starter whose pages are copied under the vault's Templates page.
pub const TEMPLATES_DIR: &str = "Templates";

/// The most files one starter may have; the starters of the app have a few dozen.
pub const MAX_FILES: usize = 200;

/// One page file of a starter: its path inside the starter and its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarterFile {
    pub path: String,
    pub text: String,
}

/// Where a page of a starter goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The page the user asked for.
    Root,
    /// A row or subpage, below the root's folder.
    Below,
    /// A template, under the vault's Templates page.
    Template,
}

/// A page of a starter, read.
#[derive(Debug, Clone, PartialEq)]
pub struct StarterPage {
    /// Its path inside the starter, which is also its name for `templateFor` and for links.
    pub path: String,
    pub text: String,
    pub part: Part,
    /// The page's own title (`title:`), when it has one.
    pub title: Option<String>,
    pub is_database: bool,
    /// The path inside the starter of the database a template belongs to.
    pub template_for: Option<String>,
}

/// The files of a starter, checked: root first, then every page after the page it sits below.
#[derive(Debug, Clone, PartialEq)]
pub struct Starter {
    /// The file name of the root without its extension; `Below` pages sit in the folder of this name.
    pub root_stem: String,
    pub pages: Vec<StarterPage>,
    /// The pages are copied as they are: no `{{title}}`, `{{date}}`, `{{time}}` or `{{date+N}}` is filled in a title,
    /// a property or a body. A starter of the app is filled; Markdown a person brought in is not.
    pub literal: bool,
}

impl Starter {
    pub fn root(&self) -> &StarterPage {
        &self.pages[0]
    }

    pub fn page(&self, path: &str) -> Option<&StarterPage> {
        self.pages.iter().find(|page| page.path == path)
    }

    pub fn has_templates(&self) -> bool {
        self.pages.iter().any(|page| page.part == Part::Template)
    }
}

fn invalid(reason: &str, message: String) -> Rejection {
    Rejection::new(RejectCode::Invalid, reason, message)
}

/// A path inside a starter: relative, no empty, `.` or `..` part, no backslash or control character, a `.md` file.
fn check_path(path: &str) -> Result<(), Rejection> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with('.'))
        || !path.ends_with(".md")
        || basename(path) == ".md";
    if bad {
        Err(invalid(
            "starter_path",
            format!("{path:?} is not a page file of a starter"),
        ))
    } else {
        Ok(())
    }
}

/// Checks the files of a starter and orders them. Refused (`invalid`): no files or too many, a path that is not a
/// page file inside the starter, two files whose paths differ only in case, no root or more than one, a page below
/// neither the root's folder nor `Templates/`, a page over the size a page is written with, unreadable frontmatter
/// (`frontmatter_error`), and a `templateFor` that is not on a page of `Templates/` or does not name a database
/// page of the starter (`starter_template_for`).
pub fn read_starter(files: &[StarterFile]) -> Result<Starter, Rejection> {
    read_starter_for_copy(files, false)
}

pub(crate) fn read_starter_for_copy(
    files: &[StarterFile],
    literal: bool,
) -> Result<Starter, Rejection> {
    if files.is_empty() {
        return Err(invalid("starter_empty", "the starter has no files".into()));
    }
    if files.len() > MAX_FILES {
        return Err(invalid(
            "starter_too_large",
            format!("a starter has at most {MAX_FILES} files"),
        ));
    }
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for file in files {
        check_path(&file.path)?;
        if let Some(other) = seen.insert(file.path.to_lowercase(), &file.path) {
            return Err(invalid(
                "starter_path",
                format!("{:?} and {other:?} differ only in case", file.path),
            ));
        }
        if file.text.len() > MAX_PAGE_BYTES {
            return Err(invalid(
                "starter_too_large",
                format!("{} is over {MAX_PAGE_BYTES} bytes", file.path),
            ));
        }
    }
    let roots: Vec<&StarterFile> = files
        .iter()
        .filter(|file| !file.path.contains('/'))
        .collect();
    let [root] = roots.as_slice() else {
        return Err(invalid(
            "starter_root",
            format!("a starter has one root page, not {}", roots.len()),
        ));
    };
    let root_stem = strip_extension(&root.path).to_owned();
    if root_stem.eq_ignore_ascii_case(TEMPLATES_DIR) && !(literal && files.len() == 1) {
        return Err(invalid(
            "starter_root",
            format!("the root page cannot be named {TEMPLATES_DIR}"),
        ));
    }
    let mut pages = Vec::with_capacity(files.len());
    for file in files {
        let first = file.path.split('/').next().unwrap_or("");
        let part = if !file.path.contains('/') {
            Part::Root
        } else if first == root_stem {
            Part::Below
        } else if first == TEMPLATES_DIR {
            Part::Template
        } else {
            return Err(invalid(
                "starter_path",
                format!(
                    "{} is below neither {root_stem}/ nor {TEMPLATES_DIR}/",
                    file.path
                ),
            ));
        };
        let read = read_page_text(&file.text);
        if read.error.is_some() {
            return Err(invalid(
                "frontmatter_error",
                format!("the frontmatter of {} is unreadable", file.path),
            ));
        }
        let template_for = match read.data.get("templateFor") {
            None | Some(Value::Null) => None,
            Some(Value::String(target)) if part == Part::Template => Some(target.clone()),
            Some(_) => {
                return Err(invalid(
                    "starter_template_for",
                    format!(
                        "{}: templateFor is the path of a database page and belongs on a page of {TEMPLATES_DIR}/",
                        file.path
                    ),
                ));
            }
        };
        pages.push(StarterPage {
            path: file.path.clone(),
            text: file.text.clone(),
            part,
            title: read.title,
            is_database: read.kind == Some(PageKind::Database),
            template_for,
        });
    }
    // The root first, then by depth, so a page comes after the page it sits below; ties by path, which is deterministic.
    pages.sort_by(|a, b| {
        (a.part != Part::Root)
            .cmp(&(b.part != Part::Root))
            .then_with(|| a.path.split('/').count().cmp(&b.path.split('/').count()))
            .then_with(|| a.path.cmp(&b.path))
    });
    let starter = Starter {
        root_stem,
        pages,
        literal,
    };
    for page in &starter.pages {
        let Some(target) = &page.template_for else {
            continue;
        };
        if !starter.page(target).is_some_and(|db| db.is_database) {
            return Err(invalid(
                "starter_template_for",
                format!(
                    "{}: templateFor {target:?} is not a database page of the starter",
                    page.path
                ),
            ));
        }
    }
    Ok(starter)
}

/// `{{date+N}}`, `{{date-N}}` and `{{date+N:format}}` replaced by the day `N` days after (before) `today`, written in
/// `format` (as `{{date:format}}`; `YYYY-MM-DD` when none). The sample rows of a starter use them so their dates are
/// near the day the starter is used. Everything else is left for `fill_template`.
pub fn expand_day_offsets(text: &str, today: Date) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        let Some(end) = tail.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        match offset_day(&tail[..end], today) {
            Some(day) => out.push_str(&day),
            None => out.push_str(&rest[start..start + 2 + end + 2]),
        }
        rest = &tail[end + 2..];
    }
    out.push_str(rest);
    out
}

fn offset_day(inner: &str, today: Date) -> Option<String> {
    let inner = inner.trim_start();
    let after = inner
        .get(..4)
        .filter(|name| name.eq_ignore_ascii_case("date"))
        .map(|_| &inner[4..])?;
    let after = after.trim_start();
    let sign = match after.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let after = after[1..].trim_start();
    let digits = after.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let days: i64 = after[..digits].parse().ok()?;
    let rest = after[digits..].trim_start();
    let format = if rest.is_empty() {
        "YYYY-MM-DD"
    } else {
        let format = rest.strip_prefix(':')?.trim();
        if format.is_empty() {
            return None;
        }
        format
    };
    let date = Date::from_days(today.days() + sign * days);
    Some(format_date(
        DateTime {
            date,
            hour: 0,
            minute: 0,
            second: 0,
        },
        format,
    ))
}

/// What the links of a page of the starter name, among the pages of the starter. A page is named by its path inside
/// the starter (`PageId` here is that path). Wiki links read as `IndexResolver` reads them (a path from the root of
/// the starter, `./` and `../` from the page, a file name, a title; the shallowest page wins a shared name),
/// Markdown links by their path from the page's folder.
pub struct StarterResolver<'a> {
    starter: &'a Starter,
    /// The folder of the page whose links are read, inside the starter.
    dir: &'a str,
}

impl<'a> StarterResolver<'a> {
    pub fn new(starter: &'a Starter, dir: &'a str) -> Self {
        StarterResolver { starter, dir }
    }

    fn by_path(&self, path: &str) -> Option<PageId> {
        let want = path.trim_start_matches('/').to_lowercase();
        self.starter
            .pages
            .iter()
            .find(|page| strip_extension(&page.path).to_lowercase() == want)
            .map(|page| page.path.clone())
    }

    /// The shallowest of the pages `matches` accepts; equal depths in the starter's order.
    fn best(&self, matches: impl Fn(&StarterPage) -> bool) -> Option<PageId> {
        self.starter
            .pages
            .iter()
            .filter(|page| matches(page))
            .min_by_key(|page| page.path.split('/').count())
            .map(|page| page.path.clone())
    }
}

impl Resolver for StarterResolver<'_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        let target = target.trim();
        let clean = target.strip_suffix(".md").unwrap_or(target);
        if clean.is_empty() {
            return None;
        }
        if clean.starts_with('.')
            && let Some(id) = resolve_relative(self.dir, clean).and_then(|path| self.by_path(&path))
        {
            return Some(id);
        }
        if clean.contains('/') {
            return self.by_path(clean);
        }
        let folded = clean.to_lowercase();
        self.best(|page| basename(strip_extension(&page.path)).to_lowercase() == folded)
            .or_else(|| {
                self.best(|page| {
                    page.title
                        .as_deref()
                        .is_some_and(|title| title.to_lowercase() == folded)
                })
            })
    }

    fn resolve_link(&self, href: &str) -> Option<PageId> {
        if href.contains("://") || href.starts_with('#') {
            return None;
        }
        let decoded = href.replace("%20", " ");
        decoded.strip_suffix(".md")?;
        let path = resolve_relative(self.dir, &decoded).unwrap_or_else(|| decoded.clone());
        self.by_path(strip_extension(&path))
            .or_else(|| self.by_path(strip_extension(&decoded)))
    }

    fn resolve_file(&self, _href: &str) -> Option<FileRef> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> StarterFile {
        StarterFile {
            path: path.into(),
            text: text.into(),
        }
    }

    const DB: &str = "---\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n";

    fn tracker() -> Vec<StarterFile> {
        vec![
            file(
                "Templates/Call.md",
                "---\ntemplateFor: \"Tracker.md\"\n---\nCall {{date}}\n",
            ),
            file(
                "Tracker/Acme.md",
                "---\nStatus: Open\n---\nSee [[Beta]] and [b](Beta.md)\n",
            ),
            file("Tracker.md", DB),
            file("Tracker/Beta.md", "Beta\n"),
        ]
    }

    #[test]
    fn a_starter_is_ordered_root_first_and_parents_before_children() {
        let starter = read_starter(&tracker()).unwrap();
        assert_eq!(starter.root_stem, "Tracker");
        let paths: Vec<&str> = starter.pages.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Tracker.md",
                "Templates/Call.md",
                "Tracker/Acme.md",
                "Tracker/Beta.md"
            ]
        );
        assert_eq!(starter.root().part, Part::Root);
        assert!(starter.root().is_database);
        let call = starter.page("Templates/Call.md").unwrap();
        assert_eq!(
            (call.part, call.template_for.as_deref()),
            (Part::Template, Some("Tracker.md"))
        );
        assert!(starter.has_templates());
        assert_eq!(starter.page("Tracker/Acme.md").unwrap().part, Part::Below);
    }

    #[test]
    fn a_starter_is_refused_for_each_thing_the_vault_could_not_place() {
        let refused = |files: Vec<StarterFile>| {
            read_starter(&files)
                .unwrap_err()
                .reason()
                .map(str::to_owned)
        };
        let ok = || tracker();
        let with = |extra: StarterFile| {
            let mut files = ok();
            files.push(extra);
            files
        };
        assert_eq!(refused(vec![]), Some("starter_empty".into()));
        assert_eq!(
            refused(with(file("Other.md", ""))),
            Some("starter_root".into())
        );
        assert_eq!(
            refused(
                ok().into_iter()
                    .filter(|f| f.path != "Tracker.md")
                    .collect()
            ),
            Some("starter_root".into())
        );
        assert_eq!(
            refused(with(file("Elsewhere/Page.md", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("Tracker/../Up.md", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("/Tracker/Abs.md", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("Tracker/.hidden.md", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("Tracker/Notes.txt", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("Tracker/Back\\slash.md", ""))),
            Some("starter_path".into())
        );
        assert_eq!(
            refused(with(file("tracker/acme.md", ""))),
            Some("starter_path".into()),
            "case-only difference"
        );
        assert_eq!(
            refused(with(file("Tracker/Bad.md", "---\n: [\n---\nx"))),
            Some("frontmatter_error".into())
        );
        assert_eq!(
            refused(vec![file("Templates.md", "")]),
            Some("starter_root".into())
        );
        // templateFor: on a row it is refused, a path that is no page or no database is refused
        assert_eq!(
            refused(with(file(
                "Tracker/Row.md",
                "---\ntemplateFor: Tracker.md\n---\n"
            ))),
            Some("starter_template_for".into())
        );
        assert_eq!(
            refused(with(file(
                "Templates/Lost.md",
                "---\ntemplateFor: Nope.md\n---\n"
            ))),
            Some("starter_template_for".into())
        );
        assert_eq!(
            refused(with(file(
                "Templates/Plain.md",
                "---\ntemplateFor: \"Tracker/Beta.md\"\n---\n"
            ))),
            Some("starter_template_for".into())
        );
        assert_eq!(
            refused(with(file("Templates/Num.md", "---\ntemplateFor: 3\n---\n"))),
            Some("starter_template_for".into())
        );
        // a page template (no templateFor) is fine
        assert!(read_starter(&with(file("Templates/Plain.md", "---\nnote: x\n---\n"))).is_ok());
    }

    #[test]
    fn day_offsets_count_from_the_day_given_and_leave_other_placeholders_alone() {
        let today = Date::new(2026, 11, 15);
        assert_eq!(
            expand_day_offsets("a {{date+3}} b {{date-15}} c", today),
            "a 2026-11-18 b 2026-10-31 c"
        );
        assert_eq!(
            expand_day_offsets("{{date+0:MMM D}} {{ date + 20 : YYYY/MM/DD }}", today),
            "Nov 15 2026/12/05"
        );
        assert_eq!(
            expand_day_offsets(
                "{{date}} {{date:D}} {{title}} {{time}} {{date+x}} {{date+}} {{date+1:}} {{date+1",
                today
            ),
            "{{date}} {{date:D}} {{title}} {{time}} {{date+x}} {{date+}} {{date+1:}} {{date+1"
        );
        // a year boundary
        assert_eq!(expand_day_offsets("{{date+60}}", today), "2027-01-14");
        assert_eq!(
            expand_day_offsets("no placeholder", today),
            "no placeholder"
        );
    }

    #[test]
    fn links_between_the_pages_of_a_starter_resolve_by_name_title_path_and_relative_path() {
        let mut files = tracker();
        files.push(file(
            "Tracker/Deep/Gamma.md",
            "---\ntitle: The Gamma\n---\n",
        ));
        let starter = read_starter(&files).unwrap();
        let at = |dir: &'static str| StarterResolver::new(&starter, dir);
        let root = at("");
        assert_eq!(root.resolve_page("Tracker"), Some("Tracker.md".into()));
        assert_eq!(root.resolve_page("beta"), Some("Tracker/Beta.md".into()));
        assert_eq!(
            root.resolve_page("Tracker/Beta.md"),
            Some("Tracker/Beta.md".into())
        );
        assert_eq!(
            root.resolve_page("the gamma"),
            Some("Tracker/Deep/Gamma.md".into())
        );
        assert_eq!(root.resolve_page("Missing"), None);
        let row = at("Tracker");
        assert_eq!(row.resolve_page("./Beta"), Some("Tracker/Beta.md".into()));
        assert_eq!(row.resolve_page("../Tracker"), Some("Tracker.md".into()));
        assert_eq!(row.resolve_link("Beta.md"), Some("Tracker/Beta.md".into()));
        assert_eq!(
            row.resolve_link("Deep/Gamma.md#x"),
            None,
            "an anchor is cut by the caller, not here"
        );
        assert_eq!(
            row.resolve_link("Deep/Gamma.md"),
            Some("Tracker/Deep/Gamma.md".into())
        );
        assert_eq!(row.resolve_link("../Tracker.md"), Some("Tracker.md".into()));
        assert_eq!(row.resolve_link("https://example.com/Beta.md"), None);
        assert_eq!(row.resolve_link("Beta.txt"), None);
    }
}
