//! `basa import notion <source> --vault <target> [--dry-run true|false] [--notion-meta <dir>]
//! [--writer <w>]` (`spec/AGENT-API.md` section 5.1): plan a Notion "Markdown & CSV" export, a
//! `.zip` file or an unpacked folder, into an empty or absent target vault with `plan_import`, and
//! write the plan with `apply_plan` unless `--dry-run true`. With `--notion-meta` the databases of
//! the export are described by the files `scripts/notion/capture.js` downloaded.

use super::args::{Globals, Input, tool_arguments};
use super::vault_of;
use crate::door::args::{is_page_id, now_ms, random_id, valid_writer, validate_args};
use crate::door::replies::Failure;
use crate::door::table::{Kind, Signature, arg};
use basa_core::importer::notion_capture::{entries_from_capture, read_pages};
use basa_core::importer::notion_meta::NotionMeta;
use basa_core::importer::plan::{Entry, ImportPlan, plan_import_with_meta};
use basa_core::model::{PageKind, WorkspaceState};
use basa_core::ops::RejectCode;
use basa_core::report::Report;
use basa_vault::import_apply::{
    Export, ExportError, apply_plan, entries_from_dir, entries_from_zip,
};
use basa_vault::session::VaultError;
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::path::Path;

const SPEC: Signature = Signature {
    name: "import_notion",
    positional: Some("source"),
    args: &[
        arg("source", Kind::Text, true, ""),
        arg("dry_run", Kind::Bool, false, ""),
        arg("notion_meta", Kind::Text, false, ""),
    ],
};

pub fn run(words: &[String], globals: &Globals, input: &dyn Input) -> Result<Value, Failure> {
    let arguments = tool_arguments(&SPEC, words, input)?;
    validate_args(&SPEC, &arguments)?;
    let source = arguments["source"].as_str().unwrap_or_default().to_string();
    let dry_run = arguments["dry_run"].as_bool().unwrap_or(false);
    let notion_meta = arguments["notion_meta"].as_str().map(str::to_string);
    let target = vault_of(globals)?.to_string();
    if let Some(writer) = &globals.writer
        && !valid_writer(writer)
    {
        return Err(Failure::invalid(
            "bad_writer",
            format!("the writer {writer:?} does not match [A-Za-z0-9_-]{{1,32}}"),
        )
        .with("argument", "writer"));
    }
    check_target(Path::new(&target))?;
    let mut findings: Vec<Value> = Vec::new();
    // a folder with `pages.json` is a capture of the whole workspace (scripts/notion/capture.js `workspace: true`): it
    // is its own metadata, and its pages are written out as the export Notion would have made
    let capture = Path::new(&source).join("pages.json");
    let from_capture = capture.is_file();
    let notion_meta = notion_meta.or_else(|| from_capture.then(|| source.clone()));
    let meta = match &notion_meta {
        Some(dir) => {
            let (meta, skipped) = read_meta(Path::new(dir))?;
            findings.extend(skipped.iter().map(finding));
            Some(meta)
        }
        None => None,
    };
    let mut meta = meta;
    let entries = if from_capture {
        let meta = meta.as_mut().expect("read above");
        let (entries, reports, roots) = entries_from_capture_dir(Path::new(&source), meta)?;
        meta.page_order = roots;
        findings.extend(reports.iter().map(finding));
        entries
    } else {
        let export = read_export(Path::new(&source))?;
        findings.extend(export.skipped.iter().map(finding));
        export.entries
    };
    let plan = make_plan(&entries, meta.as_ref())?;
    findings.extend(plan.reports.iter().map(finding));
    if !dry_run {
        let applied = apply(Path::new(&target), &plan)?;
        findings.extend(applied.iter().map(finding));
    }
    let (pages, databases, rows) = counts(&plan);
    let mut reply = json!({
        "dry_run": dry_run,
        "source": source,
        "target": target,
        "pages": pages,
        "databases": databases,
        "rows": rows,
        "attachments": plan.files.len(),
        "findings": findings,
    });
    if let (Some(dir), Some(meta)) = (&notion_meta, &meta) {
        reply["notion_meta"] = json!(dir);
        reply["databases_described"] = json!(meta.databases.len());
    }
    Ok(reply)
}

/// The capture files of a metadata folder (`*.json`, not looked into folders). A file that is not
/// a capture is a finding; a folder with no capture at all is an error, since the flag asked for some.
fn read_meta(dir: &Path) -> Result<(NotionMeta, Vec<Report>), Failure> {
    let bad = |message: String| {
        Failure::invalid("bad_notion_meta", message).with("argument", "notion_meta")
    };
    if !dir.is_dir() {
        return Err(bad(format!("{} is not a folder", dir.display())));
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut names: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| io_failure(dir, &e))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        // a workspace capture's page file sits beside the database captures; it is read as the source
        .filter(|p| p.file_name().is_none_or(|n| n != "pages.json"))
        .collect();
    names.sort();
    for path in names {
        let bytes = std::fs::read(&path).map_err(|e| io_failure(&path, &e))?;
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        files.push((name, bytes));
    }
    let (meta, skipped) = NotionMeta::from_files(&files);
    if meta.databases.is_empty() {
        return Err(bad(format!(
            "{} holds no capture file (scripts/notion/capture.js writes one <collection id>.json per database)",
            dir.display()
        )));
    }
    Ok((meta, skipped))
}

/// The entries of a capture, its findings, and the paths it names but did not fetch.
type CaptureEntries = (Vec<Entry>, Vec<Report>, Vec<String>);

/// The export a workspace capture stands for (`core::importer::notion_capture`): its `pages.json`, and the files the
/// capture fetched, read from the capture folder by the paths `pages.json` gives.
fn entries_from_capture_dir(dir: &Path, meta: &NotionMeta) -> Result<CaptureEntries, Failure> {
    let path = dir.join("pages.json");
    let bytes = std::fs::read(&path).map_err(|e| io_failure(&path, &e))?;
    let pages =
        read_pages(&bytes).map_err(|why| not_an_export(format!("{}: {why}", path.display())))?;
    let file = |rel: &str| {
        // only a path inside the capture folder
        (!rel.split('/').any(|part| part == ".." || part.is_empty()))
            .then(|| std::fs::read(dir.join(rel)).ok())
            .flatten()
    };
    let (entries, reports) = entries_from_capture(&pages, meta, &file);
    Ok((entries, reports, pages.roots))
}

/// The target must be absent (its parent present) or an empty folder (section 5.1).
fn check_target(target: &Path) -> Result<(), Failure> {
    let not_found = |path: &Path| {
        Failure::new(
            RejectCode::NotFound,
            "vault",
            format!(
                "{} does not exist and neither does its parent",
                path.display()
            ),
        )
        .with("path", path.display().to_string())
    };
    let not_empty = || {
        Failure::new(
            RejectCode::Exists,
            "target_not_empty",
            format!("{} exists and is not an empty folder", target.display()),
        )
        .with("path", target.display().to_string())
    };
    match std::fs::symlink_metadata(target) {
        Ok(meta) if meta.is_dir() => {
            let mut entries = std::fs::read_dir(target).map_err(|e| io_failure(target, &e))?;
            if entries.next().is_some() {
                Err(not_empty())
            } else {
                Ok(())
            }
        }
        Ok(_) => Err(not_empty()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let parent = match target.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            if parent.is_dir() {
                Ok(())
            } else {
                Err(not_found(target))
            }
        }
        Err(e) => Err(io_failure(target, &e)),
    }
}

fn io_failure(path: &Path, error: &std::io::Error) -> Failure {
    Failure::new(RejectCode::Io, "io", format!("{}: {error}", path.display()))
        .with("path", path.display().to_string())
        .with("os_error", error.to_string())
}

fn not_an_export(message: String) -> Failure {
    Failure::invalid("not_an_export", message)
}

/// The files of the export: a `.zip` archive as Notion delivers it, or the folder it unpacks to.
fn read_export(source: &Path) -> Result<Export, Failure> {
    let export = if source.is_dir() {
        entries_from_dir(source)
    } else if source.is_file()
        && source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        let bytes = std::fs::read(source).map_err(|e| io_failure(source, &e))?;
        entries_from_zip(&bytes)
    } else {
        return Err(not_an_export(format!(
            "{} is neither a .zip file nor a folder",
            source.display()
        )));
    }
    .map_err(|e| match e {
        ExportError::Io { path, source } => io_failure(&path, &source),
        other => not_an_export(format!("{}: {other}", source.display())),
    })?;
    let is_page_file = |e: &Entry| {
        let path = e.path.to_ascii_lowercase();
        path.ends_with(".md") || path.ends_with(".csv")
    };
    if !export.entries.iter().any(is_page_file) {
        return Err(not_an_export(format!(
            "{} holds no .md or .csv file",
            source.display()
        )));
    }
    Ok(export)
}

fn make_plan(entries: &[Entry], meta: Option<&NotionMeta>) -> Result<ImportPlan, Failure> {
    let random_failed = Cell::new(false);
    let mut new_id = || {
        random_id(16).unwrap_or_else(|_| {
            random_failed.set(true);
            "x".to_string()
        })
    };
    let plan = plan_import_with_meta(
        &WorkspaceState::default(),
        entries,
        None,
        &mut new_id,
        now_ms(),
        meta,
    );
    if random_failed.get() {
        return Err(Failure::internal(
            "cannot read random bytes to make page ids",
        ));
    }
    debug_assert!(plan.pages.iter().all(|p| is_page_id(&p.id)));
    Ok(plan)
}

/// Pages, databases and database rows planned (a row is a child of a database).
fn counts(plan: &ImportPlan) -> (usize, usize, usize) {
    let databases: Vec<&str> = plan
        .pages
        .iter()
        .filter(|p| p.kind == PageKind::Database)
        .map(|p| p.id.as_str())
        .collect();
    let rows = plan
        .pages
        .iter()
        .filter(|p| {
            p.parent_id
                .as_deref()
                .is_some_and(|id| databases.contains(&id))
        })
        .count();
    (
        plan.pages.len() - databases.len() - rows,
        databases.len(),
        rows,
    )
}

/// A report of the plan as a finding (section 5.1).
fn finding(report: &Report) -> Value {
    let mut f = Map::new();
    let mut put = |k: &str, v: Value| {
        f.insert(k.to_string(), v);
    };
    match report {
        Report::InputTooLarge {
            source,
            limit,
            actual,
        } => {
            put("kind", json!("over_limit"));
            put("path", json!(source));
            put("size_bytes", json!(actual));
            put("limit_bytes", json!(limit));
            put("imported", json!(false));
        }
        Report::LargeTable { page, rows } => {
            put("kind", json!("large_table"));
            put("path", json!(page));
            put("rows", json!(rows));
            put("imported", json!(true));
        }
        Report::NotImported { entry, cause } => {
            put("kind", json!("skipped"));
            put("path", json!(entry));
            put("reason", json!(cause));
        }
        Report::ScanSkipped { path, cause } => {
            put("kind", json!("skipped"));
            put("path", json!(path));
            put("reason", json!(cause));
        }
        Report::ValueKeptAsText {
            page,
            property,
            value,
        } => {
            put("kind", json!("value_kept_as_text"));
            put("path", json!(page));
            put("property", json!(property));
            put("value", json!(value));
        }
        Report::ReadOnly { path, reason } => {
            put("kind", json!("read_only"));
            put("path", json!(path));
            put(
                "reason",
                serde_json::to_value(reason).unwrap_or(Value::Null),
            );
        }
        Report::DuplicateId {
            id,
            kept,
            reassigned,
            ..
        } => {
            put("kind", json!("duplicate_id"));
            put("path", json!(reassigned));
            put("id", json!(id));
            put("kept", json!(kept));
        }
        Report::Other { code, message } => {
            put("kind", json!(code));
            put("message", json!(message));
        }
    }
    Value::Object(f)
}

/// Write the plan into `target`, creating the folder when it is absent (`check_target` has
/// already seen that the target is empty or absent).
fn apply(target: &Path, plan: &ImportPlan) -> Result<Vec<Report>, Failure> {
    std::fs::create_dir_all(target).map_err(|e| io_failure(target, &e))?;
    apply_plan(target, plan)
        .map(|applied| applied.reports)
        .map_err(|e| match e {
            VaultError::Io { path, source }
                if source.kind() == std::io::ErrorKind::AlreadyExists =>
            {
                Failure::new(
                    RejectCode::Exists,
                    "target_not_empty",
                    format!("{}: {source}", path.display()),
                )
                .with("path", path.display().to_string())
            }
            VaultError::Io { path, source } => io_failure(&path, &source),
            other => Failure::internal(other.to_string()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::args::RealInput;
    use basa_core::model::PageMeta;
    use std::path::PathBuf;

    fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("basa-import-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn target_must_be_empty_or_absent() {
        let dir = temp("target");
        assert!(check_target(&dir).is_ok(), "an empty folder");
        assert!(
            check_target(&dir.join("new")).is_ok(),
            "an absent folder with a parent"
        );
        let f = check_target(&dir.join("a/b")).unwrap_err();
        assert_eq!((f.code, f.reason.as_str()), (RejectCode::NotFound, "vault"));
        std::fs::write(dir.join("x.md"), "x").unwrap();
        let f = check_target(&dir).unwrap_err();
        assert_eq!(
            (f.code, f.reason.as_str()),
            (RejectCode::Exists, "target_not_empty")
        );
        let f = check_target(&dir.join("x.md")).unwrap_err();
        assert_eq!(f.reason, "target_not_empty");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn export_is_read_with_relative_paths_and_checked() {
        let dir = temp("export");
        let f = read_export(&dir).unwrap_err();
        assert_eq!(f.reason, "not_an_export", "an empty folder");
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Page abc.md"), "# Page").unwrap();
        std::fs::write(dir.join("Sub/Data.csv"), "a,b").unwrap();
        let export = read_export(&dir).unwrap();
        let paths: Vec<&str> = export.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["Page abc.md", "Sub/Data.csv"]);
        let f = read_export(&dir.join("Page abc.md")).unwrap_err();
        assert_eq!(
            f.reason, "not_an_export",
            "a markdown file is not an export"
        );
        let f = read_export(&dir.join("missing.zip")).unwrap_err();
        assert_eq!(f.reason, "not_an_export", "a zip that is not there");
        std::fs::write(dir.join("broken.zip"), "not a zip").unwrap();
        let f = read_export(&dir.join("broken.zip")).unwrap_err();
        assert_eq!(f.reason, "not_an_export", "a zip that is not a zip");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn findings_use_the_kinds_of_the_spec() {
        let big = finding(&Report::InputTooLarge {
            source: "Archive/Dump.md".into(),
            limit: 4_000_000,
            actual: 5_000_001,
        });
        assert_eq!(
            big,
            json!({"kind":"over_limit","path":"Archive/Dump.md","size_bytes":5_000_001,"limit_bytes":4_000_000,"imported":false})
        );
        let table = finding(&Report::LargeTable {
            page: "Job Tracker.csv".into(),
            rows: 1001,
        });
        assert_eq!(
            table,
            json!({"kind":"large_table","path":"Job Tracker.csv","rows":1001,"imported":true})
        );
        let skipped = finding(&Report::NotImported {
            entry: "x.pdf".into(),
            cause: "unsupported".into(),
        });
        assert_eq!(skipped["kind"], "skipped");
        assert_eq!(skipped["reason"], "unsupported");
    }

    #[test]
    fn counts_separate_pages_databases_and_rows() {
        let mut db = PageMeta::new("d".into(), None, "D.md".into());
        db.kind = PageKind::Database;
        let page = PageMeta::new("p".into(), None, "P.md".into());
        let row = PageMeta::new("r".into(), Some("d".into()), "D/R.md".into());
        let plan = ImportPlan {
            pages: vec![db, page, row],
            ..ImportPlan::default()
        };
        assert_eq!(counts(&plan), (1, 1, 1));
    }

    #[test]
    fn arguments_and_missing_vault_are_reported_before_any_read() {
        let globals = Globals::default();
        let f = run(&["/src".to_string()], &globals, &RealInput).unwrap_err();
        assert_eq!(f.detail["argument"], "vault");
        let globals = Globals {
            vault: Some("/v".into()),
            ..Globals::default()
        };
        let f = run(&[], &globals, &RealInput).unwrap_err();
        assert_eq!(f.detail["argument"], "source");
        let f = run(
            &[
                "/s".to_string(),
                "--dry-run".to_string(),
                "maybe".to_string(),
            ],
            &globals,
            &RealInput,
        )
        .unwrap_err();
        assert_eq!(f.detail["argument"], "dry_run");
    }

    const NOTION_META: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/fixtures/notion-meta"
    );

    fn globals_for(target: &Path) -> Globals {
        Globals {
            vault: Some(target.display().to_string()),
            ..Globals::default()
        }
    }

    /// The fixture's captures: a folder holding only `tasks.json` (the export folder beside it is not one).
    fn captures(label: &str) -> PathBuf {
        let dir = temp(label);
        std::fs::copy(
            Path::new(NOTION_META).join("tasks.json"),
            dir.join("tasks.json"),
        )
        .unwrap();
        dir
    }

    fn kinds(reply: &Value) -> Vec<String> {
        reply["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["kind"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn notion_meta_describes_the_databases_and_is_written_into_the_vault() {
        let meta = captures("meta");
        let target = temp("meta-target").join("vault");
        let words = [
            Path::new(NOTION_META).join("export").display().to_string(),
            "--notion-meta".to_string(),
            meta.display().to_string(),
        ];
        let reply = run(&words, &globals_for(&target), &RealInput).unwrap();
        assert_eq!(reply["databases_described"], 1);
        assert_eq!(reply["databases"], 1);
        assert_eq!(
            reply["rows"], 5,
            "four rows of Notion and the page of the export it lost"
        );
        let kinds = kinds(&reply);
        assert_eq!(
            kinds.iter().filter(|k| *k == "row_not_in_export").count(),
            2
        );
        assert_eq!(
            kinds
                .iter()
                .filter(|k| *k == "export_row_not_in_notion")
                .count(),
            1
        );
        assert_eq!(
            kinds.iter().filter(|k| *k == "value_kept_as_text").count(),
            1
        );
        // the schema and views reach the database file in the database keys of the page format
        let page = std::fs::read_to_string(target.join("Project Notes/Tasks.md")).unwrap();
        for key in [
            "filterMode: or",
            "dateFormat: MMM d",
            "frozen: 1",
            "wrap: true",
            "relative: today",
            "op: lte",
            "groupOrder:",
            "groupHidden:",
            "description: Where the task stands",
        ] {
            let missing = !page.contains(key);
            assert!(!missing, "{key} is not in the database file:\n{page}");
        }
        std::fs::remove_dir_all(meta).unwrap();
    }

    #[test]
    fn without_notion_meta_the_reply_is_as_before() {
        let target = temp("plain-target").join("vault");
        let words = [
            Path::new(NOTION_META).join("export").display().to_string(),
            "--dry-run".to_string(),
            "true".to_string(),
        ];
        let reply = run(&words, &globals_for(&target), &RealInput).unwrap();
        assert!(reply.get("notion_meta").is_none() && reply.get("databases_described").is_none());
        assert!(
            !kinds(&reply)
                .iter()
                .any(|k| k == "database_without_metadata")
        );
        assert!(!target.exists(), "a dry run writes nothing");
    }

    #[test]
    fn a_notion_meta_folder_without_captures_is_refused_before_anything_is_written() {
        let empty = temp("meta-empty");
        std::fs::write(empty.join("notes.json"), "{}").unwrap();
        let target = temp("meta-refused").join("vault");
        let export = Path::new(NOTION_META).join("export").display().to_string();
        for folder in [
            empty.display().to_string(),
            empty.join("missing").display().to_string(),
        ] {
            let words = [export.clone(), "--notion-meta".to_string(), folder];
            let f = run(&words, &globals_for(&target), &RealInput).unwrap_err();
            assert_eq!(f.reason, "bad_notion_meta");
            assert_eq!(f.detail["argument"], "notion_meta");
        }
        assert!(!target.exists());
    }
}
