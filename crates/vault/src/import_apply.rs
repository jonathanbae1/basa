//! Writes an import plan into a vault: the pages as Markdown files with their frontmatter and the
//! planned files beside them. The plan decides every path and id
//! (`basa_core::importer::plan`); this module renders and writes.
//!
//! Creating a page is its first write, so each page file carries its `id:` (ID-5); a database
//! row also carries its `order:` key. The target must not hold any of the paths the plan names: an
//! import never replaces a file. The whole write runs under the vault lock and every file goes
//! through the vault's confined writers.

use crate::lock::{LockError, LockGuard};
use crate::ops::{write_atomic, write_new_in_staging};
use crate::session::VaultError;
use basa_core::importer::notion_meta::NotionMeta;
use basa_core::importer::plan::{Entry, ImportPlan, decode_zip_name, plan_import_with_meta};
use basa_core::importer::report as finding;
use basa_core::layout::{Layout, Placement, link_targets};
use basa_core::markdown::{self, Namer};
use basa_core::model::{PageId, PageMeta, WorkspaceState};
use basa_core::page_file::{compose_frontmatter, managed_frontmatter, render_page_text};
use basa_core::report::Report;
use basa_core::vault_paths::{basename, dirname, relative_path};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, FileTimes};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Names pages and files the way the vault's own writer does: a wiki link by file name (or path
/// when the name is shared), a file by its path relative to the page that shows it.
struct PlanNamer<'a> {
    titles: &'a HashMap<&'a str, &'a str>,
    targets: &'a BTreeMap<PageId, String>,
    dir: &'a str,
}

impl Namer for PlanNamer<'_> {
    fn title_of(&self, id: &str) -> Option<String> {
        self.titles.get(id).map(|t| (*t).to_string())
    }
    fn link_target(&self, id: &str) -> Option<String> {
        self.targets.get(id).cloned()
    }
    fn file_path(&self, file_id: &str) -> Option<String> {
        // a file's id is its vault path (`attachments/photo.png`)
        (file_id.contains('/') || file_id.contains('.')).then(|| relative_path(self.dir, file_id))
    }
}

fn io_error(root: &Path, rel: &str, source: io::Error) -> VaultError {
    VaultError::Io {
        path: root.join(rel),
        source,
    }
}

fn lock_error(root: &Path, error: LockError) -> VaultError {
    let source = match error {
        LockError::Io { source, .. } => source,
        other => io::Error::new(
            if other.is_timeout() {
                io::ErrorKind::TimedOut
            } else {
                io::ErrorKind::WouldBlock
            },
            other.to_string(),
        ),
    };
    VaultError::Io {
        path: root.to_path_buf(),
        source,
    }
}

/// The text of one page file.
fn render(
    page: &PageMeta,
    plan: &ImportPlan,
    namer: &PlanNamer,
    by_id: &HashMap<&str, &PageMeta>,
) -> String {
    let doc = plan.docs.get(&page.id);
    let body = doc.map_or_else(String::new, |doc| markdown::serialize(doc, namer));
    let file_base = basename(page.path.strip_suffix(".md").unwrap_or(&page.path));
    let parent_database = page
        .parent_id
        .as_deref()
        .and_then(|id| by_id.get(id))
        .and_then(|parent| parent.database.as_ref());
    let managed = managed_frontmatter(page, file_base, parent_database);
    render_page_text(compose_frontmatter(managed, &page.extra, None), None, &body)
}

/// What `apply_plan` wrote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Applied {
    /// The vault-relative paths written, pages first, in the plan's order.
    pub written: Vec<String>,
    /// A page file whose creation and edit times could not be set (`file_times_not_set`); the page is
    /// written all the same.
    pub reports: Vec<Report>,
}

/// A page file's creation and last change as the plan carries them (Notion's, for a row that has
/// them). File times are all a vault has for them: the scan reads them back from the file system, so
/// they last as long as the files' times do (a copy, a git checkout or a sync rewrite sets new ones).
/// The modification time is set to the creation time first: where the file system keeps a birth time
/// that std cannot set (macOS), setting a modification time before it moves the birth time back to it.
fn set_file_times(path: &Path, created_ms: f64, updated_ms: f64) -> io::Result<()> {
    let at = |ms: f64| SystemTime::UNIX_EPOCH + Duration::from_millis(ms.max(0.0) as u64);
    let created = created_ms.min(updated_ms);
    let file = fs::OpenOptions::new().write(true).open(path)?;
    // Windows keeps a creation time and does not move it when the modification time is set, so it is set outright.
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTimesExt;
        file.set_times(
            FileTimes::new()
                .set_created(at(created))
                .set_modified(at(updated_ms)),
        )
    }
    #[cfg(not(windows))]
    {
        file.set_times(FileTimes::new().set_modified(at(created)))?;
        file.set_times(FileTimes::new().set_modified(at(updated_ms)))
    }
}

/// Sets the times of every page file of `pages` that exists under `root`; one that cannot be set
/// is a report.
fn set_page_times(root: &Path, pages: &[PageMeta]) -> Vec<Report> {
    let mut reports = Vec::new();
    for page in pages {
        if !(page.created_at.is_finite() && page.updated_at.is_finite()) {
            continue;
        }
        if let Err(cause) = set_file_times(&root.join(&page.path), page.created_at, page.updated_at)
        {
            reports.push(finding::file_times_not_set(&page.path, &cause.to_string()));
        }
    }
    reports
}

/// Writes the pages and files of `plan` under `root` and returns the vault-relative paths written,
/// pages first, in the plan's order, with each page file given the creation and edit times of its
/// page. Nothing is written when a destination already exists or a page
/// cannot be rendered; a failure of the filesystem part-way leaves the files written so far
/// (each of them whole: `write_atomic` never leaves a partial file). A time that cannot be set is a
/// report, not a failure.
pub fn apply_plan(root: &Path, plan: &ImportPlan) -> Result<Applied, VaultError> {
    apply(root, plan, |root, rel, bytes| {
        // Only the volume knows which spellings are one file: an earlier write may be this name.
        if root.join(rel).symlink_metadata().is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the target already has this path",
            ));
        }
        write_atomic(root, rel, bytes)
    })
}

/// Writes the plan into a private staging vault, refusing even name collisions that only the
/// destination filesystem knows about. The caller must discard the staging vault on error.
pub fn apply_plan_to_staging(root: &Path, plan: &ImportPlan) -> Result<Applied, VaultError> {
    apply(root, plan, write_new_in_staging)
}

fn apply(
    root: &Path,
    plan: &ImportPlan,
    write: impl Fn(&Path, &str, &[u8]) -> io::Result<()>,
) -> Result<Applied, VaultError> {
    if !root.is_dir() {
        return Err(VaultError::NotADirectory(root.to_path_buf()));
    }
    let guard = LockGuard::acquire(root).map_err(|e| lock_error(root, e))?;
    let root = guard.root();

    let titles: HashMap<&str, &str> = plan
        .pages
        .iter()
        .map(|p| (p.id.as_str(), p.display_title()))
        .collect();
    let by_id: HashMap<&str, &PageMeta> = plan.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let layout: Layout = plan
        .pages
        .iter()
        .map(|p| {
            let folder = p.path.strip_suffix(".md").unwrap_or(&p.path);
            (
                p.id.clone(),
                Placement {
                    file: Some(p.path.clone()),
                    folder: folder.to_string(),
                },
            )
        })
        .collect();
    let targets = link_targets(&layout);

    let mut writes: Vec<(&str, Vec<u8>)> = Vec::with_capacity(plan.pages.len() + plan.files.len());
    for page in &plan.pages {
        let namer = PlanNamer {
            titles: &titles,
            targets: &targets,
            dir: dirname(&page.path),
        };
        writes.push((&page.path, render(page, plan, &namer, &by_id).into_bytes()));
    }
    for file in &plan.files {
        writes.push((&file.path, file.data.clone()));
    }

    // Case-insensitive names: two destinations that differ only in case are one file on macOS.
    let mut seen = HashSet::new();
    for (rel, _) in &writes {
        if !seen.insert(rel.to_lowercase()) {
            return Err(io_error(
                root,
                rel,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "the plan names this path twice",
                ),
            ));
        }
        if root.join(rel).symlink_metadata().is_ok() {
            return Err(io_error(
                root,
                rel,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "the target already has this path",
                ),
            ));
        }
    }
    for (rel, bytes) in &writes {
        write(root, rel, bytes).map_err(|e| io_error(root, rel, e))?;
    }
    let reports = set_page_times(root, &plan.pages);
    Ok(Applied {
        written: writes.into_iter().map(|(rel, _)| rel.to_string()).collect(),
        reports,
    })
}

// ---------------------------------------------------------------------------------------------
// Reading an export

/// Deepest folder of an export folder that is read; a deeper one is reported, not followed.
const MAX_EXPORT_DEPTH: usize = 64;

/// Reads the Notion "Markdown & CSV" export as delivered or unpacked, before any vault is written.
pub fn read_notion_export(source: &Path) -> Result<Export, ExportError> {
    let export = if source.is_dir() {
        entries_from_dir(source)?
    } else if source.is_file()
        && source
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        let bytes = fs::read(source).map_err(|error| ExportError::Io {
            path: source.to_path_buf(),
            source: error,
        })?;
        entries_from_zip(&bytes)?
    } else {
        return Err(ExportError::NotAnExport);
    };
    if !export.entries.iter().any(|e| {
        e.path.rsplit_once('.').is_some_and(|(_, ext)| {
            ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("csv")
        })
    }) {
        return Err(ExportError::NoPageFiles);
    }
    Ok(export)
}

/// Plans a Notion export or a workspace capture for an empty vault, using fresh page IDs.
pub fn plan_notion_import(
    entries: &[Entry],
    now: f64,
    meta: Option<&NotionMeta>,
) -> io::Result<ImportPlan> {
    let mut random_error = None;
    let mut new_id = || {
        if random_error.is_none() {
            match crate::os_random::id(16) {
                Ok(id) => return id,
                Err(error) => random_error = Some(error),
            }
        }
        "x".to_string()
    };
    let plan = plan_import_with_meta(
        &WorkspaceState::default(),
        entries,
        None,
        &mut new_id,
        now,
        meta,
    );
    match random_error {
        Some(error) => Err(error),
        None => Ok(plan),
    }
}

/// The files of an export and what could not be read from it.
#[derive(Debug, Default, PartialEq)]
pub struct Export {
    /// Every file, path relative to the export root with `/` separators.
    pub entries: Vec<Entry>,
    /// `Report::NotImported` for each entry that is not in `entries`; nothing is left out silently.
    pub skipped: Vec<Report>,
}

#[derive(Debug)]
pub enum ExportError {
    /// The source is neither a ZIP file nor a directory.
    NotAnExport,
    /// The export holds no Markdown or CSV page files.
    NoPageFiles,
    /// The source is not a folder.
    NotADirectory(PathBuf),
    /// The bytes are not a readable zip archive.
    NotAZip(String),
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::NotAnExport => f.write_str("is neither a .zip file nor a folder"),
            ExportError::NoPageFiles => f.write_str("holds no .md or .csv file"),
            ExportError::NotADirectory(p) => write!(f, "not a folder: {}", p.display()),
            ExportError::NotAZip(why) => write!(f, "not a readable zip archive: {why}"),
            ExportError::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for ExportError {}

fn skipped(entry: &str, cause: &str) -> Report {
    Report::NotImported {
        entry: entry.to_string(),
        cause: cause.to_string(),
    }
}

/// The files of a zip archive, such as Notion's export. Names are decoded with
/// `decode_zip_name`, so a Korean name Notion wrote without the UTF-8 flag is not read as CP437.
/// Folder entries are not files and are left out; a symbolic link or an entry that cannot be
/// extracted (encrypted, damaged, an unsupported compression) is listed in `skipped`.
pub fn entries_from_zip(bytes: &[u8]) -> Result<Export, ExportError> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|e| ExportError::NotAZip(e.to_string()))?;
    let mut export = Export::default();
    for index in 0..archive.len() {
        let (name, is_dir, is_symlink) = {
            let raw = archive
                .by_index_raw(index)
                .map_err(|e| ExportError::NotAZip(e.to_string()))?;
            (
                decode_zip_name(raw.name_raw()),
                raw.is_dir(),
                raw.is_symlink(),
            )
        };
        if is_dir {
            continue;
        }
        if is_symlink {
            export.skipped.push(skipped(&name, "a symbolic link"));
            continue;
        }
        let mut data = Vec::new();
        let read = archive
            .by_index(index)
            .map_err(|e| e.to_string())
            .and_then(|mut file| file.read_to_end(&mut data).map_err(|e| e.to_string()));
        match read {
            Ok(_) => export.entries.push(Entry { path: name, data }),
            Err(cause) => export.skipped.push(skipped(&name, &cause)),
        }
    }
    Ok(export)
}

/// The files of an unpacked export folder, folder by folder in name order. A file or folder that cannot be read
/// as a file (a name that is not UTF-8, a link, a folder deeper than 64 levels) is listed in
/// `skipped`.
pub fn entries_from_dir(root: &Path) -> Result<Export, ExportError> {
    if !root.is_dir() {
        return Err(ExportError::NotADirectory(root.to_path_buf()));
    }
    let mut export = Export::default();
    walk(root, "", 0, &mut export)?;
    Ok(export)
}

fn walk(dir: &Path, prefix: &str, depth: usize, export: &mut Export) -> Result<(), ExportError> {
    let io_error = |path: &Path, source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut children: Vec<PathBuf> = fs::read_dir(dir)
        .and_then(|entries| entries.map(|entry| entry.map(|e| e.path())).collect())
        .map_err(|e| io_error(dir, e))?;
    children.sort();
    for path in children {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            export
                .skipped
                .push(skipped(&path.to_string_lossy(), "name is not valid UTF-8"));
            continue;
        };
        let relative = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{prefix}/{name}")
        };
        let meta = std::fs::symlink_metadata(&path).map_err(|e| io_error(&path, e))?;
        if meta.is_dir() {
            if depth >= MAX_EXPORT_DEPTH {
                export
                    .skipped
                    .push(skipped(&relative, "folder deeper than 64 levels"));
            } else {
                walk(&path, &relative, depth + 1, export)?;
            }
        } else if meta.is_file() {
            let data = std::fs::read(&path).map_err(|e| io_error(&path, e))?;
            export.entries.push(Entry {
                path: relative,
                data,
            });
        } else {
            export
                .skipped
                .push(skipped(&relative, "not a file or folder"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_core::importer::plan::{Entry, plan_import};
    use basa_core::model::WorkspaceState;
    use std::fs;
    use std::path::PathBuf;

    fn temp(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("basa-import-apply-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(path: &str, text: &str) -> Entry {
        Entry {
            path: path.into(),
            data: text.as_bytes().to_vec(),
        }
    }

    fn plan_of(entries: &[Entry]) -> ImportPlan {
        let mut n = 0;
        plan_import(
            &WorkspaceState::default(),
            entries,
            None,
            &mut || {
                n += 1;
                format!("id{n}")
            },
            1.0,
        )
    }

    fn tracker() -> Vec<Entry> {
        vec![
            entry(
                "Home aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.md",
                "# Home\n\nSee [Tracker](Tracker%20bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.csv) and ![pic](Home/pic.png).\n",
            ),
            entry("Home/pic.png", "PNG"),
            entry(
                "Tracker bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb_all.csv",
                "Name,Count,Due\nA,1,\"October 9, 2026 5:20 PM\"\nB,2,Oct 15\n",
            ),
            entry(
                "Tracker/A cccccccccccccccccccccccccccccccc.md",
                "# A\n\nCount: 1\n\nBody of A.\n",
            ),
        ]
    }

    #[test]
    fn refuses_planned_paths_that_are_one_file_by_unicode_normalization() {
        let root = temp("unicode");
        let probe = root.join("p\u{e9}");
        fs::write(&probe, b"").unwrap();
        let one_file = root.join("pe\u{301}").exists();
        let _ = fs::remove_file(&probe);
        if !one_file {
            let _ = fs::remove_dir_all(&root);
            return; // a volume that keeps NFC and NFD names as two files has no collision
        }
        let composed = "Caf\u{e9}.md";
        let decomposed = "Cafe\u{301}.md";
        let pages = [composed, decomposed]
            .into_iter()
            .enumerate()
            .map(|(i, path)| {
                let mut page = PageMeta::new(format!("page{i}"), None, path.into());
                page.id_stored = true;
                page
            })
            .collect();
        let plan = ImportPlan {
            pages,
            docs: BTreeMap::default(),
            files: Vec::new(),
            reports: Vec::new(),
        };
        assert!(apply_plan(&root, &plan).is_err());
        let kept = fs::read_to_string(root.join(composed)).unwrap();
        assert!(kept.contains("page0"), "{kept}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn writes_pages_with_ids_keys_and_files() {
        let root = temp("writes");
        let plan = plan_of(&tracker());
        let written = apply_plan(&root, &plan).unwrap().written;
        assert_eq!(written.len(), plan.pages.len() + plan.files.len());
        let a = fs::read_to_string(root.join("Tracker/A.md")).unwrap();
        assert!(a.starts_with("---\n"), "{a}");
        assert!(a.contains("id: \""), "{a}");
        assert!(a.contains("order: \""), "{a}");
        assert!(a.contains("Count: 1"), "{a}");
        assert!(a.ends_with("Body of A.\n"), "{a}");
        // the row that had no page of its own is written too, with its value kept as text
        let b = fs::read_to_string(root.join("Tracker/B.md")).unwrap();
        assert!(b.contains("Due: Oct 15"), "{b}");
        let home = fs::read_to_string(root.join("Home.md")).unwrap();
        assert!(home.contains("![pic](attachments/pic.png)"), "{home}");
        assert_eq!(fs::read(root.join("attachments/pic.png")).unwrap(), b"PNG");
        let database = fs::read_to_string(root.join("Tracker.md")).unwrap();
        assert!(database.contains("kind: database"), "{database}");
        // no temporary file is left behind
        let names: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            names
                .iter()
                .all(|n| !n.to_string_lossy().starts_with(".basa-tmp-"))
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_a_target_that_has_a_planned_path() {
        let root = temp("exists");
        fs::write(root.join("Home.md"), "mine").unwrap();
        let plan = plan_of(&tracker());
        assert!(matches!(
            apply_plan(&root, &plan),
            Err(VaultError::Io { .. })
        ));
        assert_eq!(fs::read_to_string(root.join("Home.md")).unwrap(), "mine");
        assert!(!root.join("Tracker.md").exists(), "nothing is written");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_target_is_not_a_directory() {
        let root = temp("missing").join("absent");
        let plan = ImportPlan::default();
        assert!(matches!(
            apply_plan(&root, &plan),
            Err(VaultError::NotADirectory(_))
        ));
    }

    #[test]
    fn page_files_get_the_creation_and_edit_times_of_their_pages() {
        use crate::paths::canonical_root;
        use crate::scan::scan;
        let root = temp("times");
        let mut plan = plan_of(&tracker());
        let created = 1_700_000_000_000.0;
        let edited = 1_700_100_000_000.0;
        let a = plan
            .pages
            .iter_mut()
            .find(|p| p.path == "Tracker/A.md")
            .unwrap();
        a.created_at = created;
        a.updated_at = edited;
        let applied = apply_plan(&root, &plan).unwrap();
        assert!(applied.reports.is_empty(), "{:?}", applied.reports);
        let found = scan(&canonical_root(&root).unwrap()).unwrap();
        let file = found
            .files
            .iter()
            .find(|f| f.path == "Tracker/A.md")
            .unwrap();
        assert_eq!(file.mtime_ms, edited as i64);
        if cfg!(target_os = "linux") {
            // Linux keeps the file's real birth time (statx) and has no call to set it: the scan must report exactly
            // what the file system holds for this file, or its modification time where there is no birth time.
            let meta = fs::metadata(root.join("Tracker/A.md")).unwrap();
            let real = meta.created().ok().map(|time| {
                time.duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64
            });
            assert_eq!(file.birthtime_ms, real.unwrap_or(file.mtime_ms));
        } else {
            // A platform that keeps no birth time reads the modification time back.
            assert!(
                file.birthtime_ms == created as i64 || file.birthtime_ms == file.mtime_ms,
                "birth time {} after setting {created}",
                file.birthtime_ms
            );
        }
        if cfg!(target_os = "macos") {
            assert_eq!(file.birthtime_ms, created as i64);
        }
        let other = found.files.iter().find(|f| f.path == "Home.md").unwrap();
        assert_eq!(
            other.mtime_ms, 1,
            "a page with no time of its own gets the plan's time (1 ms here)"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_time_that_cannot_be_set_is_a_report_and_the_import_goes_on() {
        let root = temp("times-fail");
        let plan = plan_of(&tracker());
        // the pages are written; then one page's file is gone before its times are set
        apply_plan(&root, &plan).unwrap();
        fs::remove_file(root.join("Tracker/A.md")).unwrap();
        let reports = set_page_times(&root, &plan.pages);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert!(
            matches!(&reports[0], Report::Other { code, message } if code == "file_times_not_set" && message.contains("Tracker/A.md"))
        );
        let _ = fs::remove_dir_all(&root);
    }
}
