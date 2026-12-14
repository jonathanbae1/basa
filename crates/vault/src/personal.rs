//! Tasks are opaque sync files, not Markdown pages. One task per file lets
//! independent edits sync without rewriting the rest of the collection.
use crate::{
    ops::{self, VaultOp},
    paths, read,
};
use chrono::{Datelike, Days, Local, Months, NaiveDate, NaiveTime, TimeDelta, TimeZone};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};

const DIR: &str = "Basa Tasks";
const LISTS: &str = "Basa Tasks/lists.json";

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Data {
    pub tasks: Vec<Todo>,
    pub lists: Vec<String>,
}

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Todo {
    pub id: String,
    pub title: String,
    pub notes: String,
    pub list: String,
    pub priority: u8,
    pub tags: Vec<String>,
    pub pages: Vec<String>,
    pub due: Option<String>,
    pub time: Option<String>,
    pub reminder: Option<i64>,
    pub repeat: String,
    pub subtasks: Vec<(String, bool)>,
    pub done: bool,
    pub order: i64,
}

impl Todo {
    pub fn new(title: String) -> Self {
        use std::hash::{BuildHasher, RandomState};
        // Include a per-instance random seed even on clocks with coarse ticks.
        let seed = RandomState::new().hash_one((std::process::id(), std::time::SystemTime::now()));
        Self {
            id: uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, &seed.to_le_bytes()).to_string(),
            title,
            ..Self::default()
        }
    }

    pub fn reschedule(&mut self, due: Option<String>) {
        self.move_to(due, None);
    }

    pub fn reschedule_at(&mut self, due: String, minutes: i32) {
        self.move_to(Some(due), Some(minutes));
    }

    fn move_to(&mut self, due: Option<String>, minutes: Option<i32>) {
        if due.is_none() {
            self.time = None;
            self.reminder = None;
            self.repeat.clear();
        } else if let (Some(from), Some(to), Some(ms)) = (&self.due, &due, self.reminder)
            && let (Ok(from), Ok(to), Some(at)) = (
                from.parse::<NaiveDate>(),
                to.parse::<NaiveDate>(),
                Local.timestamp_millis_opt(ms).single(),
            )
        {
            let shift = match (minutes, self.time.as_deref()) {
                (Some(new), Some(old)) => {
                    let old = NaiveTime::parse_from_str(old, "%H:%M").unwrap_or_default();
                    TimeDelta::minutes(i64::from(new)) - (old - NaiveTime::default())
                }
                _ => TimeDelta::zero(),
            };
            self.reminder = shifted(at.naive_local(), to - from + shift);
        }
        if let Some(m) = minutes {
            self.time = Some(format!("{:02}:{:02}", m / 60, m % 60));
        }
        self.done = false;
        self.due = due;
    }

    pub fn toggle(&mut self) {
        self.toggle_on(Local::now().date_naive());
    }

    fn toggle_on(&mut self, today: NaiveDate) {
        if self.done || self.repeat.is_empty() {
            self.done = !self.done;
            return;
        }
        let reminder = self
            .reminder
            .and_then(|ms| Local.timestamp_millis_opt(ms).single());
        let anchor = self
            .due
            .as_deref()
            .and_then(|s| s.parse::<NaiveDate>().ok())
            .or_else(|| reminder.map(|dt| dt.date_naive()))
            .unwrap_or(today);
        let Some(next) = next_date(anchor, today, &self.repeat) else {
            self.done = true;
            return;
        };
        // Keep the reminder's lead in calendar days and local wall time across DST.
        // For a missing spring-forward time use the first valid minute afterwards.
        self.reminder = reminder.and_then(|dt| shifted(dt.naive_local(), next - anchor));
        self.due = Some(next.to_string());
        for (_, done) in &mut self.subtasks {
            *done = false;
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.repeat.as_str(),
            "" | "daily" | "weekly" | "monthly" | "yearly"
        ) || self.priority > 3
            || self
                .due
                .as_ref()
                .is_some_and(|d| d.len() != 10 || d.parse::<NaiveDate>().is_err())
            || self
                .time
                .as_ref()
                .is_some_and(|t| t.len() != 5 || NaiveTime::parse_from_str(t, "%H:%M").is_err())
            || self
                .reminder
                .is_some_and(|ms| Local.timestamp_millis_opt(ms).single().is_none())
        {
            return Err(format!("Invalid task settings: {}", self.id));
        }
        Ok(())
    }
}

fn shifted(at: chrono::NaiveDateTime, delta: TimeDelta) -> Option<i64> {
    let target = at.checked_add_signed(delta)?;
    (0..=1440).find_map(|minutes| {
        let local = target.checked_add_signed(TimeDelta::minutes(minutes))?;
        Local
            .from_local_datetime(&local)
            .earliest()
            .map(|d| d.timestamp_millis())
    })
}

fn next_date(anchor: NaiveDate, today: NaiveDate, repeat: &str) -> Option<NaiveDate> {
    // Skip missed occurrences without iterating over every day or drifting
    // after a short month when catching up from the 29th, 30th or 31st.
    let today = today.max(anchor);
    match repeat {
        "daily" | "weekly" => {
            let step = if repeat == "daily" { 1 } else { 7 };
            let elapsed = (today - anchor).num_days() as u64;
            anchor.checked_add_days(Days::new((elapsed / step + 1) * step))
        }
        "monthly" | "yearly" => {
            let step = if repeat == "monthly" { 1 } else { 12 };
            let months =
                (today.year() - anchor.year()) as u32 * 12 + today.month() - anchor.month();
            let offset = months / step * step;
            let candidate = anchor.checked_add_months(Months::new(offset))?;
            if candidate > today {
                Some(candidate)
            } else {
                anchor.checked_add_months(Months::new(offset + step))
            }
        }
        _ => None,
    }
}

fn task_path(id: &str) -> Result<String, String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(format!("Invalid task ID: {id}"));
    }
    Ok(format!("{DIR}/task-{id}.json"))
}

fn exists(root: &Path, rel: &str) -> Result<bool, String> {
    match fs::symlink_metadata(root.join(rel)) {
        Ok(meta) if rel == DIR && meta.is_dir() => Ok(true),
        Ok(meta) if rel != DIR && meta.is_file() => Ok(true),
        Ok(_) => Err(format!("Unexpected file type: {rel}")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{rel}: {e}")),
    }
}

fn get<T: serde::de::DeserializeOwned>(root: &Path, rel: &str) -> Result<Option<T>, String> {
    if !exists(root, rel)? {
        return Ok(None);
    }
    let bytes = read::read_file(root, rel).map_err(|e| format!("{rel}: {e}"))?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("{rel}: {e}"))
}

pub fn load(root: &Path) -> Result<Data, String> {
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    if !exists(&root, DIR)? {
        return Ok(Data::default());
    }
    let lists = get(&root, LISTS)?.unwrap_or_default();
    let mut tasks = scan(&root, |task, _| task)?;
    tasks.sort_unstable_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    Ok(Data { tasks, lists })
}

fn scan<T>(root: &Path, project: impl Fn(Todo, &[u8]) -> T) -> Result<Vec<T>, String> {
    let mut tasks = Vec::new();
    for entry in fs::read_dir(root.join(DIR)).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("task-") || !name.ends_with(".json") || name.contains(" (conflict ") {
            continue;
        }
        let rel = format!("{DIR}/{name}");
        if !exists(root, &rel)? {
            return Err(format!("Missing task: {rel}"));
        }
        let bytes = read::read_file(root, &rel).map_err(|e| e.to_string())?;
        tasks.push(project(decode(&rel, &bytes)?, &bytes));
    }
    Ok(tasks)
}

fn decode(rel: &str, bytes: &[u8]) -> Result<Todo, String> {
    let task: Todo = serde_json::from_slice(bytes).map_err(|e| format!("{rel}: {e}"))?;
    if task_path(&task.id)? != rel {
        return Err(format!("Mismatched task ID: {rel}"));
    }
    task.validate()?;
    Ok(task)
}

#[derive(Serialize)]
pub struct Summary {
    id: String,
    title: String,
    done: bool,
    due: Option<String>,
    time: Option<String>,
    revision: String,
    #[serde(skip)]
    order: i64,
}

pub fn list(root: &Path) -> Result<Vec<Summary>, String> {
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    if !exists(&root, DIR)? {
        return Ok(Vec::new());
    }
    let mut rows = scan(&root, |task, bytes| Summary {
        id: task.id,
        title: task.title,
        done: task.done,
        due: task.due,
        time: task.time,
        revision: read::sha256_hex(bytes),
        order: task.order,
    })?;
    rows.sort_unstable_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    Ok(rows)
}

#[derive(Debug)]
pub enum ScheduleError {
    Invalid,
    Missing,
    Stale,
    Store(String),
}

impl From<String> for ScheduleError {
    fn from(message: String) -> Self {
        Self::Store(message)
    }
}

/// Compare the exact bytes listed, not their canonical serialization, under the vault lock.
pub fn reschedule(
    root: &Path,
    id: &str,
    base: &str,
    due: Option<String>,
    time: Option<&str>,
) -> Result<String, ScheduleError> {
    use ScheduleError::{Invalid, Missing, Stale};
    let path = task_path(id).map_err(|_| Invalid)?;
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    let _guard = crate::lock::LockGuard::acquire(&root).map_err(|e| e.to_string())?;
    if !exists(&root, DIR)? || !exists(&root, &path)? {
        return Err(Missing);
    }
    let old = read::read_file(&root, &path).map_err(|e| e.to_string())?;
    if read::sha256_hex(&old) != base {
        return Err(Stale);
    }
    let mut task = decode(&path, &old)?;
    match (due, time) {
        (Some(date), Some(t)) if t.len() == 5 => {
            let parsed = NaiveTime::parse_from_str(t, "%H:%M").map_err(|_| Invalid)?;
            let minutes = (parsed - NaiveTime::default()).num_minutes() as i32;
            task.reschedule_at(date, minutes);
        }
        (date, None) => task.reschedule(date),
        _ => return Err(Invalid),
    }
    task.validate().map_err(|_| Invalid)?;
    let bytes = bytes(&task)?;
    let revision = read::sha256_hex(&bytes);
    if revision != base {
        ops::apply(&root, &[VaultOp::Write { path, bytes }]).map_err(|e| e.to_string())?;
    }
    Ok(revision)
}

fn bytes(value: &impl Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(value).map_err(|e| e.to_string())
}

pub fn save(root: &Path, before: &Data, after: &Data) -> Result<(), String> {
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    let mut changes = BTreeMap::<&str, (Option<&Todo>, Option<&Todo>)>::new();
    for (data, old) in [(before, true), (after, false)] {
        for task in &data.tasks {
            let pair = changes.entry(&task.id).or_default();
            let slot = if old { &mut pair.0 } else { &mut pair.1 };
            if slot.replace(task).is_some() {
                return Err(format!("Duplicate task ID: {}", task.id));
            }
        }
    }
    changes.retain(|_, (old, new)| old != new);
    if changes.is_empty() && before.lists == after.lists {
        return Ok(());
    }
    // Serialize with sync adoption and other vault writers, not just task editors.
    let _guard = crate::lock::LockGuard::acquire(&root).map_err(|e| e.to_string())?;
    if !exists(&root, DIR)? {
        ops::apply(&root, &[VaultOp::MkDir { path: DIR.into() }]).map_err(|e| e.to_string())?;
    }
    let mut ops = Vec::new();
    if before.lists != after.lists {
        if get::<Vec<String>>(&root, LISTS)?.unwrap_or_default() != before.lists {
            return Err(format!("Changed on disk: {LISTS}"));
        }
        ops.push(VaultOp::Write {
            path: LISTS.into(),
            bytes: bytes(&after.lists)?,
        });
    }
    for (id, (old, new)) in changes {
        let path = task_path(id)?;
        if get::<Todo>(&root, &path)?.as_ref() != old {
            return Err(format!("Changed on disk: {path}"));
        }
        ops.push(match new {
            Some(task) => {
                task.validate()?;
                VaultOp::Write {
                    path,
                    bytes: bytes(task)?,
                }
            }
            None => VaultOp::Remove { path },
        });
    }
    ops::apply(&root, &ops).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_completed_task_preserves_wall_time_and_reopens_it() {
        let mut task = Todo::new("Follow up".into());
        task.done = true;
        task.due = Some("2026-11-18".into());
        task.time = Some("10:00".into());
        task.reminder = Some(
            Local
                .with_ymd_and_hms(2026, 11, 18, 9, 30, 0)
                .single()
                .unwrap()
                .timestamp_millis(),
        );
        task.reschedule(Some("2026-11-20".into()));
        assert!(!task.done);
        assert_eq!(task.time.as_deref(), Some("10:00"));
        assert_eq!(
            task.reminder,
            Some(
                Local
                    .with_ymd_and_hms(2026, 11, 20, 9, 30, 0)
                    .single()
                    .unwrap()
                    .timestamp_millis()
            )
        );
        task.reschedule_at("2026-11-21".into(), 15);
        assert_eq!(task.time.as_deref(), Some("00:15"));
        assert_eq!(
            task.reminder,
            Some(
                Local
                    .with_ymd_and_hms(2026, 11, 20, 23, 45, 0)
                    .unwrap()
                    .timestamp_millis()
            )
        );
        task.reschedule(None);
        assert!(task.reminder.is_none() && task.time.is_none() && task.due.is_none());
    }

    fn vault() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(Todo::new(String::new()).id);
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    fn independent_edits_survive_but_stale_deletion_rejects_entire_batch() {
        let root = vault();
        let mut first = Todo::new("회의".into());
        first.pages.push("stable-page-id".into());
        let mut second = Todo::new("Call".into());
        second.order = 1;
        let base = Data {
            tasks: vec![first, second],
            lists: vec!["Work".into()],
        };
        save(&root, &Data::default(), &base).unwrap();
        assert_eq!(load(&root).unwrap(), base);
        let walk = crate::sync_walk::walk(&root, &mut crate::sync_walk::HashCache::default());
        assert!(walk.incomplete.is_empty());
        assert!(
            walk.entries
                .iter()
                .any(|entry| entry.path == LISTS && entry.id.is_none())
        );
        for item in &base.tasks {
            let path = task_path(&item.id).unwrap();
            assert!(
                walk.entries
                    .iter()
                    .any(|entry| entry.path == path && entry.id.is_none())
            );
        }
        let mut remote = base.clone();
        remote.tasks[0].notes = "remote".into();
        save(&root, &base, &remote).unwrap();
        let mut local = base.clone();
        local.tasks[1].toggle();
        save(&root, &base, &local).unwrap();
        remote.tasks[1].done = true;
        assert!(save(&root, &local, &Data::default()).is_err());
        assert_eq!(load(&root).unwrap(), remote);
        save(&root, &remote, &Data::default()).unwrap();
        assert_eq!(load(&root).unwrap(), Data::default());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn linked_folder_and_linked_file_are_never_used() {
        use std::os::unix::fs::symlink;
        let root = vault();
        let outside = vault();
        let data = Data {
            lists: vec!["Work".into()],
            ..Data::default()
        };
        symlink(&outside, root.join(DIR)).unwrap();
        assert!(save(&root, &Data::default(), &data).is_err());
        assert!(load(&root).is_err());
        fs::remove_file(root.join(DIR)).unwrap();
        fs::create_dir(root.join(DIR)).unwrap();
        symlink(outside.join("missing"), root.join(LISTS)).unwrap();
        assert!(save(&root, &Data::default(), &data).is_err());
        assert!(load(&root).is_err());
        assert!(fs::read_dir(&outside).unwrap().next().is_none());
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn recurring_completion_skips_missed_dates_and_moves_local_reminder() {
        let mut task = Todo::new("Report".into());
        task.due = Some("2024-01-31".into());
        task.repeat = "monthly".into();
        task.subtasks.push(("Draft".into(), true));
        task.reminder = Some(
            Local
                .with_ymd_and_hms(2024, 1, 30, 9, 15, 0)
                .unwrap()
                .timestamp_millis(),
        );
        task.toggle_on("2024-03-10".parse().unwrap());
        assert_eq!(task.due.as_deref(), Some("2024-03-31"));
        assert_eq!(
            task.reminder,
            Some(
                Local
                    .with_ymd_and_hms(2024, 3, 30, 9, 15, 0)
                    .unwrap()
                    .timestamp_millis()
            )
        );
        assert!(!task.done && !task.subtasks[0].1);
        for (repeat, expected) in [
            ("daily", "2024-03-01"),
            ("weekly", "2024-03-07"),
            ("yearly", "2025-02-28"),
        ] {
            let leap = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
            assert_eq!(next_date(leap, leap, repeat).unwrap().to_string(), expected);
        }
    }
}
