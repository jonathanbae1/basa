//! `basa vault check --vault <dir>` (`spec/AGENT-API.md` section 5.2): open the vault, build the
//! index and verify the page envelope (ENV-10). It changes nothing under the vault root.

use crate::door::args::{conflict_of, is_page_id};
use crate::door::pages::duplicate_block_ids;
use crate::door::replies::{Failure, vault_failure};
use basa_core::envelope::{GroupConstruct, Page, check_spans};
use basa_core::report::Report;
use basa_core::{legacy_layout, order_key, vault_paths};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Groups ENV-7 allows: a list or a table (the proposed media paragraph is not yet allowed).
const ALLOWED_GROUPS: &[GroupConstruct] = &[GroupConstruct::List, GroupConstruct::Table];
/// LIM-5: the scan stops at this many entries and this depth.
const WALK_LIMIT: usize = 200_000;
const WALK_DEPTH: usize = 64;

pub fn run(vault_dir: &str) -> Result<Value, Failure> {
    let root = Path::new(vault_dir);
    let options = OpenOptions {
        state_root: std::env::var_os("BASA_STATE_DIR").map(PathBuf::from),
    };
    let vault = Vault::open(root, options).map_err(|e| vault_failure(&e, "vault", vault_dir))?;
    let shown = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    Ok(check(&vault, &shown))
}

fn check(vault: &Vault, shown: &Path) -> Value {
    let index = vault.index();
    let live = |path: &str| !vault_paths::is_in_trash(path);
    let mut pages = 0usize;
    let mut folder_only = 0usize;
    let mut read_only = Vec::new();
    let mut invalid_ids = Vec::new();
    let mut invalid_orders = Vec::new();
    let mut duplicate_blocks = Vec::new();
    let mut checked = 0usize;
    let mut violations = Vec::new();
    for (id, meta) in &index.state.pages {
        if meta.trashed_at.is_some() || !live(&meta.path) {
            continue;
        }
        if index.folder_only.contains(id) {
            folder_only += 1;
            continue;
        }
        pages += 1;
        let Some(page) = index.pages.get(id) else {
            continue;
        };
        if let Some(reason) = page.read_only {
            read_only.push(json!({
                "path": meta.path,
                "reason": serde_json::to_value(reason).unwrap_or(Value::Null),
            }));
        }
        if let Some(fm) = &page.frontmatter {
            if fm
                .get("id")
                .is_some_and(|v| !v.as_str().is_some_and(is_page_id))
            {
                invalid_ids.push(meta.path.clone());
            }
            if fm
                .get("order")
                .is_some_and(|v| !v.as_str().is_some_and(order_key::is_valid_key))
            {
                invalid_orders.push(meta.path.clone());
            }
        }
        match basa_vault::read::read_file(vault.root(), &meta.path) {
            Ok(bytes) => {
                checked += 1;
                for kind in span_violations(page, bytes.len()) {
                    violations.push(json!({"path": meta.path, "kind": kind}));
                }
                for block_id in duplicate_block_ids(&bytes, page) {
                    duplicate_blocks.push(json!({"path": meta.path, "block_id": block_id}));
                }
            }
            Err(error) => eprintln!("basa: cannot read {}: {error}", meta.path),
        }
    }
    json!({
        "vault": basa_vault::paths::display(shown),
        "pages": pages,
        "folder_only_pages": folder_only,
        "read_only": read_only,
        "duplicate_ids": duplicate_ids(&index.reports),
        "invalid_ids": invalid_ids,
        "invalid_orders": invalid_orders,
        "duplicate_block_ids": duplicate_blocks,
        "scan_truncated": scan_truncated(&index.reports),
        "ranges": {"checked": checked, "violations": violations},
        "conflict_copies": conflict_copies(vault.root()),
        "legacy_registry": legacy_registry(vault.root()),
    })
}

/// ENV-10 violations of `page` over a file of `len` bytes, as the kinds of section 5.2.
pub fn span_violations(page: &Page, len: usize) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut at = 0usize;
    for span in &page.spans {
        if span.range.start > at {
            found.push("gap");
        } else if span.range.start < at {
            found.push("overlap");
        }
        at = span.range.end;
    }
    if at < len {
        found.push("gap");
    } else if at > len {
        found.push("overlap");
    }
    if found.is_empty()
        && let Err(message) = check_spans(page, len, ALLOWED_GROUPS)
    {
        found.push(if message.contains("allowlist") {
            "group_not_allowed"
        } else if message.contains("covered 0 times") {
            "gap"
        } else {
            "overlap"
        });
    }
    found
}

/// The scan's `duplicate_id` reports, one entry per kept page.
pub fn duplicate_ids(reports: &[Report]) -> Vec<Value> {
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for report in reports {
        if let Report::DuplicateId {
            id,
            kept,
            reassigned,
            ..
        } = report
        {
            match out.iter_mut().find(|(i, k, _)| i == id && k == kept) {
                Some((_, _, list)) => list.push(reassigned.clone()),
                None => out.push((id.clone(), kept.clone(), vec![reassigned.clone()])),
            }
        }
    }
    out.into_iter()
        .map(|(id, kept, reassigned)| json!({"id": id, "kept": kept, "reassigned": reassigned}))
        .collect()
}

/// `{ "limit", "path" }` when the walk stopped at the entry or depth limit (LIM-5), else `null`.
pub fn scan_truncated(reports: &[Report]) -> Value {
    for report in reports {
        let Report::ScanSkipped { path, cause } = report else {
            continue;
        };
        let number_after = |marker: &str| -> Option<u64> {
            let rest = cause.strip_prefix(marker)?;
            rest.split_whitespace().next()?.parse().ok()
        };
        if let Some(limit) =
            number_after("more than ").or_else(|| number_after("folder deeper than "))
        {
            return json!({"limit": limit, "path": path});
        }
    }
    Value::Null
}

/// Conflict copies on disk, with the page each one copies (SCAN-1).
fn conflict_copies(root: &Path) -> Vec<Value> {
    let mut found = Vec::new();
    let mut seen = 0usize;
    collect_copies(root, "", 0, &mut seen, &mut found);
    found.sort();
    found
        .into_iter()
        .map(|path| {
            let of = conflict_of(&path);
            json!({"path": path, "of": of})
        })
        .collect()
}

fn collect_copies(dir: &Path, prefix: &str, depth: usize, seen: &mut usize, out: &mut Vec<String>) {
    if depth > WALK_DEPTH {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.filter_map(Result::ok) {
        *seen += 1;
        if *seen > WALK_LIMIT {
            return;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect_copies(&entry.path(), &relative, depth + 1, seen, out);
        } else if kind.is_file() && vault_paths::is_conflict_copy(&relative) {
            out.push(relative);
        }
    }
}

/// An older vault's registry (`basa_core::legacy_layout`): in the own folder once the older folder was renamed to
/// it, in the older folder until then.
fn legacy_registry(root: &Path) -> Value {
    let Some(text) = [vault_paths::OWN_DIR, legacy_layout::FOLDER]
        .into_iter()
        .find_map(|folder| {
            std::fs::read(root.join(folder).join(legacy_layout::REGISTRY_FILE)).ok()
        })
    else {
        return json!({"state": "absent"});
    };
    let ids = serde_json::from_slice::<Value>(&text)
        .ok()
        .and_then(|v| match v.get("pages") {
            Some(Value::Object(map)) => Some(map.len()),
            Some(Value::Array(items)) => Some(items.len()),
            _ => None,
        })
        .unwrap_or(0);
    json!({"state": "carried_over", "ids": ids})
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_core::envelope::{Span, SpanKind};
    use basa_core::model::DocNode;

    fn page(
        spans: Vec<(std::ops::Range<usize>, SpanKind)>,
        blocks: usize,
        groups: Vec<GroupConstruct>,
    ) -> Page {
        let mut doc = DocNode::new("doc");
        doc.content = Some((0..blocks).map(|_| DocNode::new("paragraph")).collect());
        Page {
            spans: spans
                .into_iter()
                .map(|(range, kind)| Span { range, kind })
                .collect(),
            doc: Some(doc),
            frontmatter: None,
            read_only: None,
            groups,
        }
    }

    #[test]
    fn span_violations_name_gaps_overlaps_and_groups() {
        let ok = page(
            vec![(0..5, SpanKind::Block(0)), (5..10, SpanKind::Block(1))],
            2,
            vec![],
        );
        assert!(span_violations(&ok, 10).is_empty());
        let gap = page(
            vec![(0..5, SpanKind::Block(0)), (6..10, SpanKind::Block(1))],
            2,
            vec![],
        );
        assert_eq!(span_violations(&gap, 10), ["gap"]);
        let overlap = page(
            vec![(0..6, SpanKind::Block(0)), (5..10, SpanKind::Block(1))],
            2,
            vec![],
        );
        assert_eq!(span_violations(&overlap, 10), ["overlap"]);
        assert_eq!(span_violations(&ok, 12), ["gap"]);
        let group = page(
            vec![(0..10, SpanKind::Group(vec![0, 1]))],
            2,
            vec![GroupConstruct::MediaParagraph],
        );
        assert_eq!(span_violations(&group, 10), ["group_not_allowed"]);
        let list = page(
            vec![(0..10, SpanKind::Group(vec![0, 1]))],
            2,
            vec![GroupConstruct::List],
        );
        assert!(span_violations(&list, 10).is_empty());
        let uncovered = page(vec![(0..10, SpanKind::Block(0))], 3, vec![]);
        assert_eq!(span_violations(&uncovered, 10), ["gap"]);
    }

    #[test]
    fn duplicate_ids_group_by_kept_page() {
        let dup = |id: &str, kept: &str, re: &str| Report::DuplicateId {
            id: id.into(),
            kept: kept.into(),
            reassigned: re.into(),
            new_id: "n".into(),
        };
        let out = duplicate_ids(&[
            dup("k", "A.md", "B.md"),
            dup("k", "A.md", "C.md"),
            dup("z", "Y.md", "X.md"),
        ]);
        assert_eq!(
            out,
            [
                json!({"id":"k","kept":"A.md","reassigned":["B.md","C.md"]}),
                json!({"id":"z","kept":"Y.md","reassigned":["X.md"]}),
            ]
        );
    }

    #[test]
    fn scan_truncation_reads_the_limit_from_the_report() {
        let skipped = |path: &str, cause: &str| Report::ScanSkipped {
            path: path.into(),
            cause: cause.into(),
        };
        assert_eq!(scan_truncated(&[]), Value::Null);
        assert_eq!(
            scan_truncated(&[skipped("a", "symbolic link not followed")]),
            Value::Null
        );
        assert_eq!(
            scan_truncated(&[skipped(
                "big",
                "more than 200000 entries: the rest of the vault is not scanned"
            )]),
            json!({"limit": 200_000, "path": "big"})
        );
        assert_eq!(
            scan_truncated(&[skipped(
                "deep",
                "folder deeper than 64 levels: contents not scanned"
            )]),
            json!({"limit": 64, "path": "deep"})
        );
    }

    #[test]
    fn registry_and_copies_come_from_the_folder() {
        let dir = std::env::temp_dir().join(format!("basa-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Projects")).unwrap();
        let older = dir.join(legacy_layout::FOLDER);
        std::fs::create_dir_all(&older).unwrap();
        assert_eq!(legacy_registry(&dir), json!({"state":"absent"}));
        std::fs::write(
            older.join(legacy_layout::REGISTRY_FILE),
            r#"{"pages":{"a.md":{},"b.md":{}}}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_registry(&dir),
            json!({"state":"carried_over","ids":2})
        );
        std::fs::write(dir.join("Projects/Plan.md"), "x").unwrap();
        std::fs::write(
            dir.join("Projects/Plan (conflict cli 2026-11-12 093015).md"),
            "y",
        )
        .unwrap();
        assert_eq!(
            conflict_copies(&dir),
            [
                json!({"path":"Projects/Plan (conflict cli 2026-11-12 093015).md","of":"Projects/Plan.md"})
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
