//! Read-only queries of the vault journal and indexed documents.

use super::Door;
use super::args::{arg_bool, arg_int, arg_str, conflict_of, local_date, valid_date};
use super::pages::{BlockView, block_views};
use super::replies::{Failure, vault_failure};
use super::table::{OFFSET_DEFAULT, PAGE_LIMIT_DEFAULT};
use basa_core::frontmatter::{normalize_tag, split_frontmatter_bytes};
use basa_core::links::{backlinks_to, links_in_doc};
use basa_core::model::{DocNode, PageMeta};
use basa_core::ops::RejectCode;
use basa_core::page_file::read_page_text;
use basa_core::tasks::collect_tasks;
use basa_core::{tree, vault_paths};
use basa_vault::journal::{Commit, RETENTION_DAYS, unix_ms};
use basa_vault::paths::validate_relative;
use basa_vault::session::PageRef;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::ops::ControlFlow;
use std::path::Path;

const DAY_MS: u64 = 86_400_000;
/// LIM-5: the scan for conflict copies stops at this many entries and this depth.
const WALK_LIMIT: usize = 200_000;
const WALK_DEPTH: usize = 64;

/// An exclusive position in a history segment. The ordinal counts every commit, even nonmatches.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    day: u64,
    ordinal: usize,
}

impl Position {
    fn decode(cursor: &str, today: u64) -> Option<Self> {
        let (day, ordinal) = cursor.strip_prefix("v1:")?.split_once(':')?;
        let day = day.parse().ok()?;
        (day <= today).then_some(Self {
            day,
            ordinal: ordinal.parse().ok()?,
        })
    }

    fn encode(self) -> String {
        format!("v1:{}:{}", self.day, self.ordinal)
    }
}

impl Door {
    pub(super) fn changes_since(&self, m: &Map<String, Value>) -> Value {
        self.list_changes(m).unwrap_or_else(|failure| {
            let mut reply = failure.read_reply();
            if failure.reason == "cursor_expired" {
                reply["outcome"] = json!("rejected");
            }
            reply
        })
    }

    fn list_changes(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let today = unix_ms() / DAY_MS;
        let resume = if let Some(cursor) = arg_str(m, "cursor") {
            let position = Position::decode(cursor, today).ok_or_else(|| {
                Failure::bad_argument("cursor", "pass a next_cursor returned by changes_since")
            })?;
            if today - position.day > RETENTION_DAYS {
                return Err(Failure::invalid(
                    "cursor_expired",
                    "the cursor is older than the retained journal",
                )
                .with("argument", "cursor"));
            }
            Some(position)
        } else {
            None
        };
        let folder = arg_str(m, "folder").map(|path| path.strip_suffix('/').unwrap_or(path));
        if let Some(path) = folder {
            validate_relative(path).map_err(|e| Failure::bad_argument("folder", e.to_string()))?;
        }
        let writer = arg_str(m, "writer");
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        // Start at the beginning of the cursor's segment: a millisecond alone cannot distinguish
        // concurrent-time records or preserve their append order if the system clock steps back.
        let commits = self
            .vault
            .journal_commits(resume.map_or(0, |p| p.day * DAY_MS))
            .map_err(|e| vault_failure(&e, "cursor", ""))?;
        let mut next = resume.unwrap_or(Position {
            day: today,
            ordinal: 0,
        });
        let mut position = Position { day: 0, ordinal: 0 };
        let mut changes = Vec::new();
        for commit in commits {
            let day = commit.t / DAY_MS;
            if day != position.day {
                position = Position { day, ordinal: 0 };
            }
            position.ordinal += 1;
            if resume.is_some_and(|after| position <= after) {
                continue;
            }
            next = position;
            if writer.is_some_and(|w| commit.writer != w)
                || folder.is_some_and(|dir| {
                    !commit
                        .path
                        .strip_prefix(dir)
                        .is_some_and(|s| s.starts_with('/'))
                })
            {
                continue;
            }
            changes.push(json!({
                "path": commit.path,
                "page_id": self.changed_page_id(&commit),
                "writer": commit.writer,
                "outcome": commit.kind,
                "revision": commit.new,
                "time_ms": commit.t,
            }));
            if changes.len() == limit {
                break;
            }
        }
        Ok(json!({ "changes": changes, "next_cursor": next.encode() }))
    }

    fn changed_page_id(&self, commit: &Commit) -> Option<String> {
        // The journal names a revision, not the page now at this path (which can have moved or
        // been replaced). Deletions can still name the page whose bytes they removed.
        if vault_paths::extension(&commit.path) != "md" {
            return None;
        }
        let revision = commit.new.as_deref().or(commit.old.as_deref())?;
        let bytes = self.vault.read_revision(revision)?;
        let head = split_frontmatter_bytes(&bytes)?;
        read_page_text(&String::from_utf8_lossy(&bytes[head])).id
    }

    /// Match addresses and content against the same tree. An external edit can precede the
    /// watcher's index refresh; do not pair an old task or backlink with a different block.
    fn query_blocks(&self, page: &PageMeta) -> Result<(Vec<BlockView>, String), Failure> {
        let read = self
            .vault
            .read_page(&PageRef::Id(page.id.clone()))
            .map_err(|e| vault_failure(&e, "page", &page.path))?;
        if read.page.doc.as_ref() == self.vault.index().state.docs.get(&page.id)
            && let Some(views) = block_views(&read.bytes, &read.page)
        {
            return Ok((views, read.revision));
        }
        Err(Failure::new(
            RejectCode::Io,
            "page_changed",
            format!("{} changed since it was indexed; query again", page.path),
        )
        .with("path", page.path.as_str()))
    }

    pub(super) fn backlinks(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let page = self.lookup(arg_str(m, "page").unwrap_or_default(), "page")?;
        let state = &self.vault.index().state;
        let mut backlinks = Vec::new();
        for backlink in backlinks_to(state, &page.id) {
            let source = backlink.source;
            let (views, _) = self.query_blocks(source)?;
            for (block, view) in state.docs[&source.id].children().iter().zip(&views) {
                for link in links_in_doc(block)
                    .into_iter()
                    .filter(|link| link.target_id == page.id)
                {
                    backlinks.push(at_block(
                        json!({
                            "id": source.id, "path": source.path, "title": source.display_title(),
                            "snippet": link.context,
                        }),
                        view,
                    ));
                }
            }
        }
        Ok(json!({ "backlinks": backlinks }))
    }

    /// Every conflict copy in the vault with the page it copies.
    pub(super) fn list_conflicts(&self) -> Value {
        let conflicts: Vec<Value> = conflict_copies(self.vault.root())
            .into_iter()
            .map(|(path, of)| {
                let page = of
                    .as_ref()
                    .and_then(|of| self.vault.resolve(&PageRef::Path(of.clone())))
                    .and_then(|id| self.vault.index().state.pages.get(&id));
                json!({
                    "path": path,
                    "of": of,
                    "page_id": page.map(|page| &page.id),
                    "title": page.map(PageMeta::display_title),
                })
            })
            .collect();
        json!({ "conflicts": conflicts })
    }

    pub(super) fn list_tasks(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let status = arg_str(m, "status").unwrap_or("open");
        let before = date_arg(m, "due_before")?;
        let after = date_arg(m, "due_after")?;
        let date = date_arg(m, "date")?;
        let overdue = arg_bool(m, "overdue").unwrap_or(false);
        let local = if overdue && date.is_none() {
            Some(local_date()?)
        } else {
            None
        };
        let overdue_date = if overdue {
            date.or(local.as_deref())
        } else {
            None
        };
        let tag = arg_str(m, "tag")
            .map(|raw| {
                normalize_tag(raw)
                    .map(|tag| tag.to_lowercase())
                    .ok_or_else(|| {
                        Failure::bad_argument("tag", format!("{raw:?} is not a valid tag"))
                    })
            })
            .transpose()?;
        let state = &self.vault.index().state;
        let subtree = if let Some(parent) = arg_str(m, "parent") {
            let root = self.lookup(parent, "parent")?;
            Some(
                tree::descendants_of(&state.pages, &root.id)
                    .into_iter()
                    .chain([root])
                    .map(|page| page.id.as_str())
                    .collect::<HashSet<_>>(),
            )
        } else {
            None
        };
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        let mut tasks = collect_tasks(state);
        tasks.retain(|task| {
            let due = task.due.as_deref();
            (status == "all" || task.checked == (status == "done"))
                && before.is_none_or(|date| due.is_some_and(|d| d < date))
                && after.is_none_or(|date| due.is_some_and(|d| d > date))
                && overdue_date.is_none_or(|date| !task.checked && due.is_some_and(|d| d < date))
                && subtree
                    .as_ref()
                    .is_none_or(|ids| ids.contains(task.page_id.as_str()))
                && tag.as_ref().is_none_or(|t| {
                    task.own_tags
                        .iter()
                        .chain(&task.page_tags)
                        .any(|tag| tag.to_lowercase() == *t)
                })
        });
        let selected = tasks
            .get(offset..(offset + limit).min(tasks.len()))
            .unwrap_or_default();
        let mut entries = Vec::with_capacity(selected.len());
        for group in selected.chunk_by(|a, b| a.page_id == b.page_id) {
            let page = &state.pages[&group[0].page_id];
            let (views, revision) = self.query_blocks(page)?;
            let mut matching = group.iter().peekable();
            let mut task_index = 0;
            let mut path = Vec::new();
            for (block, view) in state.docs[&page.id].children().iter().zip(&views) {
                let result = visit_task_paths(block, &mut path, &mut |item_path| {
                    if let Some(task) = matching.next_if(|t| t.index == task_index) {
                        let mut entry = at_block(
                            json!({
                                "page_id": page.id, "path": page.path, "title": page.display_title(),
                                "index": task.index, "revision": revision,
                                "item_index": item_path.last().copied().unwrap_or(0), "item_path": item_path,
                                "text": task.text, "done": task.checked, "tags": task.tags(),
                            }),
                            view,
                        );
                        if let Some(due) = &task.due {
                            entry["due"] = json!(due);
                        }
                        if let Some(remind_at) = &task.remind_at {
                            entry["remind_at"] = json!(remind_at);
                        }
                        entries.push(entry);
                    }
                    task_index += 1;
                    if matching.peek().is_none() {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                });
                if result.is_break() {
                    break;
                }
            }
        }
        Ok(json!({ "total": tasks.len(), "tasks": entries }))
    }
}

/// The conflict copies on disk, sorted, each with the path of the page it copies (SCAN-1).
pub fn conflict_copies(root: &Path) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    collect_copies(root, "", 0, &mut 0, &mut found);
    found.sort();
    found
        .into_iter()
        .map(|path| {
            let of = conflict_of(&path);
            (path, of)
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

fn at_block(mut entry: Value, block: &BlockView) -> Value {
    entry["address"] = block.address.clone();
    if let Some(id) = &block.block_id {
        entry["block_id"] = json!(id);
    }
    entry
}

fn date_arg<'a>(m: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, Failure> {
    let date = arg_str(m, name);
    if let Some(text) = date
        && !valid_date(text)
    {
        return Err(Failure::invalid(
            "bad_date",
            format!("{name} is not a real YYYY-MM-DD date: {text:?}"),
        )
        .with("argument", name));
    }
    Ok(date)
}

/// Follow the task index's document preorder, including placeholders and nested task lists.
fn visit_task_paths(
    node: &DocNode,
    path: &mut Vec<usize>,
    visit: &mut impl FnMut(&[usize]) -> ControlFlow<()>,
) -> ControlFlow<()> {
    if node.kind == "taskItem" {
        visit(path)?;
    }
    for (i, child) in node.children().iter().enumerate() {
        path.push(i);
        visit_task_paths(child, path, visit)?;
        path.pop();
    }
    ControlFlow::Continue(())
}
