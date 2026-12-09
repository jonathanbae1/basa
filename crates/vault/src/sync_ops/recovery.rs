//! Crash recovery for grouped moves.
//!
//! `sync_move_group` parks a page of a cycle under `.basa-sync-<token>`, a hidden name that scans
//! skip. If the process dies between that rename and the page's final one, the page would stay
//! hidden for good, and a re-run of the group could not find its id at `from`. So the ordered
//! steps of a group are stored first, durably, in `<state>/sync/moves/<tag-or-random>.json`
//! (temp file, `fsync`, rename, directory `fsync`) and deleted after the last rename. Recovery
//! finishes each plan found on disk, or, when a step cannot be made, puts every parked file back.
//! It then restores any `.basa-sync-*` file that no plan names, so nothing stays hidden.
//!
//! Recovery runs under the vault lock: in `Vault::open` before the scan, and at the start of
//! `sync_move_group`.

use super::PARK_PREFIX;
use crate::lock::LockGuard;
use crate::ops::{self, VaultOp};
use crate::paths;
use crate::sync_walk::hash_file;
use basa_core::envelope::MAX_SCAN_BYTES;
use basa_core::frontmatter::split_frontmatter;
use basa_core::page_file::is_valid_id;
use basa_core::report::Report;
use basa_core::vault_paths::safe_file_name;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long `Vault::open` waits for the vault lock to recover a plan.
const OPEN_LOCK_WAIT: Duration = Duration::from_secs(5);

/// One rename of a plan: the file at `from` goes to `to` (vault-relative). `rev` is the revision of
/// the bytes that move: with the paths reused by later steps (a swap), only the content says
/// whether a step has been made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub from: String,
    pub to: String,
    pub rev: String,
}

#[derive(Serialize, Deserialize)]
struct PlanFile {
    version: u32,
    tag: Option<String>,
    steps: Vec<Step>,
}

const PLAN_VERSION: u32 = 1;

pub(crate) fn moves_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("sync").join("moves")
}

fn is_park_name(path: &str) -> bool {
    !path.contains('/') && path.starts_with(PARK_PREFIX)
}

// ---------------------------------------------------------------------------------------------
// The plan file
// ---------------------------------------------------------------------------------------------

/// Store `steps` durably before the first rename. The file name is the op's tag, or a random name.
pub(crate) fn write_plan(
    state_dir: &Path,
    tag: Option<&str>,
    steps: &[Step],
) -> io::Result<PathBuf> {
    let dir = moves_dir(state_dir);
    fs::create_dir_all(&dir)?;
    let stem: String = tag
        .map(|tag| {
            tag.chars()
                .take(64)
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        })
        .filter(|stem: &String| !stem.is_empty())
        .unwrap_or_else(ops::random_hex12);
    let mut target = dir.join(format!("{stem}.json"));
    while target.exists() {
        target = dir.join(format!("{stem}-{}.json", ops::random_hex12()));
    }
    let bytes = serde_json::to_vec(&PlanFile {
        version: PLAN_VERSION,
        tag: tag.map(str::to_owned),
        steps: steps.to_vec(),
    })
    .map_err(io::Error::other)?;
    let (temp, mut file) = ops::create_temp(&dir)?;
    let written = file
        .write_all(&bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            fs::rename(&temp, &target)
        });
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    ops::sync_dir(&dir)?;
    if let Some(parent) = dir.parent() {
        ops::sync_dir(parent)?;
    }
    Ok(target)
}

pub(crate) fn remove_plan(plan: &Path) -> io::Result<()> {
    match fs::remove_file(plan) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match plan.parent() {
        Some(dir) => ops::sync_dir(dir),
        None => Ok(()),
    }
}

/// The test-only failpoint of `perform`: `BASA_SYNC_FAIL_AFTER_RENAME=<n>` aborts the process after
/// the n-th rename of a group, before the next one and before the plan is deleted.
#[cfg(test)]
pub(crate) fn fail_point(renames_made: usize) {
    let after = std::env::var("BASA_SYNC_FAIL_AFTER_RENAME")
        .ok()
        .and_then(|value| value.parse::<usize>().ok());
    if after == Some(renames_made) {
        std::process::abort();
    }
}

#[cfg(not(test))]
#[inline(always)]
pub(crate) fn fail_point(_renames_made: usize) {}

// ---------------------------------------------------------------------------------------------
// Recovery
// ---------------------------------------------------------------------------------------------

/// Whether a plan is on disk or a parked file is in the vault root: the cheap test that decides
/// whether to take the lock and run `recover`.
pub(crate) fn pending(root: &Path, state_dir: &Path) -> bool {
    let plan = fs::read_dir(moves_dir(state_dir)).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".json"))
    });
    plan || fs::read_dir(root).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with(PARK_PREFIX))
    })
}

/// What `recover` did.
#[derive(Debug, Default)]
pub(crate) struct Recovery {
    /// A file in the vault moved.
    pub changed: bool,
    /// One line for each thing that was undone or restored rather than finished: the caller turns
    /// them into `cleanup` warnings.
    pub notes: Vec<String>,
}

/// Finish the plans on disk, then restore the parked files no plan names. The caller holds the
/// vault lock.
pub(crate) fn recover(root: &Path, state_dir: &Path) -> Recovery {
    let mut recovery = Recovery::default();
    let dir = moves_dir(state_dir);
    let mut plans: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect()
        })
        .unwrap_or_default();
    plans.sort();
    for path in plans {
        let plan = fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice::<PlanFile>(&bytes).map_err(|e| e.to_string()))
            .and_then(|plan| {
                if plan.version == PLAN_VERSION {
                    Ok(plan)
                } else {
                    Err(format!("unknown plan version {}", plan.version))
                }
            });
        match plan {
            Ok(plan) => finish_plan(root, &plan, &mut recovery),
            Err(error) => {
                recovery.notes.push(format!(
                    "the plan of a group of moves, {}, could not be read ({error}) and was set aside",
                    path.display()
                ));
                let _ = fs::rename(&path, path.with_extension("json.bad"));
                continue;
            }
        }
        if let Err(error) = remove_plan(&path) {
            recovery.notes.push(format!(
                "the plan {} was finished but could not be deleted: {error}",
                path.display()
            ));
        }
    }
    sweep_orphans(root, &mut recovery);
    recovery
}

/// Make each step that is not yet made; when one cannot be made, put the parked files back.
fn finish_plan(root: &Path, plan: &PlanFile, recovery: &mut Recovery) {
    let blocked = |recovery: &mut Recovery, step: &Step, reason: String| {
        recovery.notes.push(format!(
            "a group of moves could not be finished ({} to {}: {reason}); parked files were put back",
            step.from, step.to
        ));
        roll_back(root, &plan.steps, recovery);
    };
    // A step is made when the file at its `to` holds its revision, or when the file has moved on:
    // a later step that starts at this `to` (a parked page) is made. The paths of earlier steps
    // are reused by later ones (a swap), so only the content and the chain tell the two apart.
    let steps = &plan.steps;
    let mut made = vec![false; steps.len()];
    for i in (0..steps.len()).rev() {
        let step = &steps[i];
        let moved_on = (i + 1..steps.len()).any(|j| made[j] && steps[j].from == step.to);
        made[i] = moved_on || holds(root, &step.to, &step.rev).is_ok_and(|(_, holds)| holds);
    }
    for (step, made) in steps.iter().zip(made) {
        if made {
            continue;
        }
        match advance(root, step) {
            Ok(()) => recovery.changed = true,
            Err(reason) => return blocked(recovery, step, reason),
        }
    }
}

/// `(exists, holds the revision)` for the file at `rel`.
fn holds(root: &Path, rel: &str, rev: &str) -> Result<(bool, bool), String> {
    let abs = paths::resolve_entry(root, rel).map_err(|e| e.to_string())?;
    if !ops::exists(&abs).map_err(|e| e.to_string())? {
        return Ok((false, false));
    }
    let (found, _) = hash_file(&abs).map_err(|e| format!("{rel}: {e}"))?;
    Ok((true, found == rev))
}

/// Make a step that is not made yet: the file at `from` must hold the step's revision and `to`
/// must be free. (Plans never hold a case-only rename: it goes through a parking name.)
fn advance(root: &Path, step: &Step) -> Result<(), String> {
    let (to_exists, _) = holds(root, &step.to, &step.rev)?;
    let (_, from_holds) = holds(root, &step.from, &step.rev)?;
    if !from_holds {
        return Err(format!(
            "{} does not hold the file that was moving",
            step.from
        ));
    }
    if to_exists {
        return Err(format!("{} is occupied by another file", step.to));
    }
    rename(root, &step.from, &step.to)
}

fn rename(root: &Path, from: &str, to: &str) -> Result<(), String> {
    ops::apply(
        root,
        &[VaultOp::Rename {
            from: from.to_owned(),
            to: to.to_owned(),
        }],
    )
    .map_err(|e| e.to_string())
}

/// Put each parked file of the plan back at the path it was parked from, or at the next free name.
fn roll_back(root: &Path, steps: &[Step], recovery: &mut Recovery) {
    for step in steps.iter().filter(|step| is_park_name(&step.to)) {
        let Ok(parked) = paths::resolve_entry(root, &step.to) else {
            continue;
        };
        if !ops::exists(&parked).unwrap_or(false) {
            continue;
        }
        match restore(root, &step.to, &step.from) {
            Ok(at) => {
                recovery.changed = true;
                recovery
                    .notes
                    .push(format!("{} was put back at {at}", step.from));
            }
            Err(error) => recovery
                .notes
                .push(format!("{} could not be put back: {error}", step.to)),
        }
    }
}

/// Rename the parked file `parked` (vault-relative) to `wanted`, or to `wanted` with ` 2`, ` 3`
/// before the extension when that is taken. Returns where it went.
fn restore(root: &Path, parked: &str, wanted: &str) -> io::Result<String> {
    let (dir, name) = wanted.rsplit_once('/').unwrap_or(("", wanted));
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let join = |name: &str| {
        if dir.is_empty() {
            name.to_owned()
        } else {
            format!("{dir}/{name}")
        }
    };
    let mut target = wanted.to_owned();
    let mut n = 1;
    loop {
        let abs = paths::resolve_entry(root, &target).map_err(io::Error::other)?;
        if !ops::exists(&abs)? {
            break;
        }
        n += 1;
        target = join(&format!("{stem} {n}{extension}"));
    }
    ops::apply(
        root,
        &[VaultOp::Rename {
            from: parked.to_owned(),
            to: target.clone(),
        }],
    )
    .map_err(io::Error::other)?;
    Ok(target)
}

/// The name a parked file with no plan gets back: a page's title, else its id, with `.md`; any
/// other file, whose own name is lost, `Recovered <token>`.
fn derived_name(root: &Path, parked: &str) -> String {
    let token = parked.strip_prefix(PARK_PREFIX).unwrap_or(parked);
    let abs = root.join(parked);
    let page = fs::metadata(&abs)
        .ok()
        .filter(|meta| meta.len() <= MAX_SCAN_BYTES as u64)
        .and_then(|_| fs::read(&abs).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| {
            let data = split_frontmatter(&text).data?;
            let id = data
                .get("id")?
                .as_str()
                .filter(|id| is_valid_id(id))?
                .to_owned();
            let title = data
                .get("title")
                .and_then(|title| title.as_str())
                .map(|title| safe_file_name(title, 80))
                .filter(|title| !title.trim().is_empty());
            Some(title.unwrap_or(id))
        });
    match page {
        Some(stem) => format!("{stem}.md"),
        None => format!("Recovered {token}"),
    }
}

/// Restore every `.basa-sync-*` file in the vault root: whatever no plan names stays hidden for
/// good otherwise.
fn sweep_orphans(root: &Path, recovery: &mut Recovery) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut parked: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| name.starts_with(PARK_PREFIX))
        .collect();
    parked.sort();
    for name in parked {
        let wanted = derived_name(root, &name);
        match restore(root, &name, &wanted) {
            Ok(at) => {
                recovery.changed = true;
                recovery.notes.push(format!(
                    "{name} belonged to no group of moves and was restored as {at}"
                ));
            }
            Err(error) => recovery
                .notes
                .push(format!("{name} could not be restored: {error}")),
        }
    }
}

/// `Vault::open`'s recovery, before the scan: the reports to add to the index. A vault whose lock
/// cannot be taken is left as it is, and the report says so.
pub(crate) fn recover_on_open(root: &Path, state_dir: &Path) -> Vec<Report> {
    if !pending(root, state_dir) {
        return Vec::new();
    }
    let guard = match LockGuard::acquire_within(root, OPEN_LOCK_WAIT) {
        Ok(guard) => guard,
        Err(error) => {
            return vec![Report::Other {
                code: "sync_recovery_skipped".into(),
                message: format!("a group of moves left half done could not be recovered: {error}"),
            }];
        }
    };
    let recovery = recover(root, state_dir);
    drop(guard);
    recovery
        .notes
        .into_iter()
        .map(|message| Report::Other {
            code: "cleanup".into(),
            message,
        })
        .collect()
}
