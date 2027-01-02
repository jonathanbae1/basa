//! Tasks are opaque sync files, not Markdown pages. One task per file lets
//! independent edits sync without rewriting the rest of the collection.
use crate::{
    ops::{self, VaultOp},
    paths, read,
};
use basa_core::envelope::MAX_SCAN_BYTES;
use basa_core::ops::{Revision, revision_of};
use jiff::{
    SignedDuration, Span, Timestamp, ZonedDateTime,
    civil::{Date, Time},
    tz::{AmbiguousOffset, TimeZone},
};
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
    /// The day of the month (29 to 31) a monthly or yearly task is set for, while `due` is the
    /// last day of a shorter month. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_day: Option<u8>,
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
        // A new day is a new anchor for a repeating task.
        if due != self.due {
            self.repeat_day = None;
        }
        if due.is_none() {
            self.time = None;
            self.reminder = None;
            self.repeat.clear();
        } else if let (Some(from), Some(to), Some(ms)) = (&self.due, &due, self.reminder)
            && let (Ok(from), Ok(to), Ok(at)) = (
                from.parse::<Date>(),
                to.parse::<Date>(),
                Timestamp::from_millisecond(ms),
            )
        {
            let shift = match (minutes, self.time.as_deref()) {
                (Some(new), Some(old)) => {
                    i64::from(new) - i64::from(minutes_of_day(old).unwrap_or_default())
                }
                _ => 0,
            };
            let delta = to.duration_since(from) + SignedDuration::from_mins(shift);
            self.reminder = shifted(&TimeZone::system(), at, delta);
        }
        if let Some(m) = minutes {
            self.time = Some(format!("{:02}:{:02}", m / 60, m % 60));
        }
        self.done = false;
        self.due = due;
    }

    pub fn toggle(&mut self) {
        self.toggle_on(ZonedDateTime::now().date());
    }

    fn toggle_on(&mut self, today: Date) {
        if self.done || self.repeat.is_empty() {
            self.done = !self.done;
            return;
        }
        let reminder = self
            .reminder
            .and_then(|ms| Timestamp::from_millisecond(ms).ok());
        let zone = TimeZone::system();
        let anchor = self
            .due
            .as_deref()
            .and_then(|s| s.parse::<Date>().ok())
            .or_else(|| reminder.map(|at| zone.to_datetime(at).date()))
            .unwrap_or(today);
        // The stored day counts only while `due` is still the month end it was shortened to.
        let day = self
            .repeat_day
            .and_then(|day| i8::try_from(day).ok())
            .filter(|&day| anchor.day() == anchor.days_in_month() && day > anchor.day())
            .unwrap_or(anchor.day());
        let Some(next) = next_date(anchor, today, &self.repeat, day) else {
            self.done = true;
            return;
        };
        self.repeat_day = u8::try_from(day)
            .ok()
            .filter(|_| matches!(self.repeat.as_str(), "monthly" | "yearly") && next.day() < day);
        // Keep the reminder's lead in calendar days and local wall time across DST.
        // For a missing spring-forward time use the first valid minute afterwards.
        self.reminder = reminder.and_then(|at| shifted(&zone, at, next.duration_since(anchor)));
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
                .is_some_and(|d| d.len() != 10 || d.parse::<Date>().is_err())
            || self
                .time
                .as_ref()
                .is_some_and(|t| minutes_of_day(t).is_none())
            || self
                .reminder
                .is_some_and(|ms| Timestamp::from_millisecond(ms).is_err())
            || self.repeat_day.is_some_and(|day| !(29..=31).contains(&day))
        {
            return Err(format!("Invalid task settings: {}", self.id));
        }
        Ok(())
    }
}

fn minutes_of_day(text: &str) -> Option<i32> {
    if text.len() != 5 {
        return None;
    }
    let time = Time::strptime("%H:%M", text).ok()?;
    Some(i32::from(time.hour()) * 60 + i32::from(time.minute()))
}

fn shifted(zone: &TimeZone, at: Timestamp, delta: SignedDuration) -> Option<i64> {
    let target = zone.to_datetime(at).checked_add(delta).ok()?;
    stored_instant(zone, target)
}

/// The instant of a local wall time, skipping missing minutes rather than shifting by the full
/// gap, and taking the earlier occurrence of a repeated one.
fn stored_instant(zone: &TimeZone, at: jiff::civil::DateTime) -> Option<i64> {
    (0..=1440).find_map(|minutes| {
        let local = at.checked_add(SignedDuration::from_mins(minutes)).ok()?;
        let instant = zone.to_ambiguous_timestamp(local);
        if matches!(instant.offset(), AmbiguousOffset::Gap { .. }) {
            return None;
        }
        Some(instant.earlier().ok()?.as_millisecond())
    })
}

/// The first occurrence after both `anchor` and `today`. A monthly or yearly one falls on `day`
/// of its month, or on the last day of a month too short for it.
fn next_date(anchor: Date, today: Date, repeat: &str, day: i8) -> Option<Date> {
    // Skip missed occurrences without iterating over every day.
    let today = today.max(anchor);
    match repeat {
        "daily" | "weekly" => {
            let step = if repeat == "daily" { 1 } else { 7 };
            let elapsed = (today - anchor).get_days();
            let days = Span::new().try_days((elapsed / step + 1) * step).ok()?;
            anchor.checked_add(days).ok()
        }
        "monthly" | "yearly" => {
            let step = if repeat == "monthly" { 1 } else { 12 };
            let months = i32::from(today.year() - anchor.year()) * 12
                + i32::from(today.month() - anchor.month());
            let offset = months / step * step;
            let occurrence = |offset: i32| {
                let span = Span::new().try_months(offset).ok()?;
                let month = anchor.first_of_month().checked_add(span).ok()?;
                Date::new(month.year(), month.month(), day.min(month.days_in_month())).ok()
            };
            let candidate = occurrence(offset)?;
            if candidate > today {
                Some(candidate)
            } else {
                occurrence(offset + step)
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

/// The names of the priorities, at the index `Todo::priority` holds.
pub const PRIORITIES: [&str; 4] = ["none", "low", "medium", "high"];

const LOCAL_TIME: &str = "%Y-%m-%d %H:%M";

/// The device's time zone, or `None` when it cannot be read instead of assuming UTC.
fn system_zone() -> Option<TimeZone> {
    TimeZone::try_system().ok()
}

fn local_datetime(text: &str) -> Option<jiff::civil::DateTime> {
    let at = jiff::civil::DateTime::strptime(LOCAL_TIME, text).ok()?;
    (at.strftime(LOCAL_TIME).to_string() == text).then_some(at)
}

/// The instant `ms` as this device's clock shows it, `YYYY-MM-DD HH:MM`.
pub fn local_time(ms: i64) -> Option<String> {
    let zoned = system_zone()?.to_datetime(Timestamp::from_millisecond(ms).ok()?);
    Some(zoned.strftime(LOCAL_TIME).to_string())
}

/// The instant of a local `YYYY-MM-DD HH:MM`, or `None` when it is not one, or when the clock
/// skips or repeats that minute.
pub fn parse_local_time(text: &str) -> Option<i64> {
    let at = local_datetime(text)?;
    let instant = system_zone()?.to_ambiguous_timestamp(at);
    Some(instant.unambiguous().ok()?.as_millisecond())
}

/// The instant of a local `day` and `time`, or `None` when the device's zone cannot be read or
/// the day or time is not one. A strict clock rejects a minute the clock skips or repeats; a
/// stored clock moves forward from a skipped minute and takes the earlier repeated occurrence.
pub fn task_instant(day: &str, time: &str, stored: bool) -> Option<i64> {
    instant_in(&system_zone()?, day, time, stored)
}

fn instant_in(zone: &TimeZone, day: &str, time: &str, stored: bool) -> Option<i64> {
    let at = local_datetime(&format!("{day} {time}"))?;
    if stored {
        return stored_instant(zone, at);
    }
    let instant = zone.to_ambiguous_timestamp(at).unambiguous().ok()?;
    Some(instant.as_millisecond())
}

/// Drops the cached system time zone so the next local time read finds the device's zone again.
pub fn reset_task_clock() -> Result<(), String> {
    jiff::tz::reset_system_time_zone_cache();
    TimeZone::try_system()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A reminder time offered for a task, with the minute offset from its due time or from now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderChoice {
    pub kind: &'static str,
    pub at_ms: i64,
}

/// Reminder times still ahead of `now_ms` for a task due on `due` at `time`. A task with a day
/// but no time is due at 09:00; a task with no resolved due date offers times from now.
pub fn reminder_choices(due: Option<&str>, time: Option<&str>, now_ms: i64) -> Vec<ReminderChoice> {
    choices_in(system_zone().as_ref(), due, time, now_ms)
}

fn choices_in(
    zone: Option<&TimeZone>,
    due: Option<&str>,
    time: Option<&str>,
    now_ms: i64,
) -> Vec<ReminderChoice> {
    const MINUTE: i64 = 60_000;
    let clock = time.unwrap_or("09:00");
    let due_at = zone
        .zip(due)
        .and_then(|(zone, day)| instant_in(zone, day, clock, false));
    // A day before is the previous calendar day at the same wall time, not 24 hours earlier:
    // the day of a clock change is 23 or 25 hours long.
    let day_before = || {
        let day = due?.parse::<Date>().ok()?.yesterday().ok()?;
        instant_in(zone?, &day.to_string(), clock, true)
    };
    // Minutes from the base instant; `None` is a day before the due day.
    let (base, rules): (i64, &[(&'static str, Option<i64>)]) = match (due_at, time) {
        (Some(at), Some(_)) => (
            at,
            &[
                ("due", Some(0)),
                ("before10", Some(-10)),
                ("before60", Some(-60)),
                ("beforeDay", None),
            ],
        ),
        (Some(at), None) => (at, &[("day9", Some(0)), ("previous9", None)]),
        _ => (now_ms, &[("in10", Some(10)), ("in60", Some(60))]),
    };
    rules
        .iter()
        .filter_map(|&(kind, minutes)| {
            let at_ms = match minutes {
                Some(minutes) => base.checked_add(minutes.checked_mul(MINUTE)?)?,
                None => day_before()?,
            };
            (at_ms > now_ms).then_some(ReminderChoice { kind, at_ms })
        })
        .collect()
}

/// A task as a list of tasks shows it: what the person can sort and filter by. What a task does
/// not have is left out, and its notes, subtasks and linked pages stay with the person.
#[derive(Serialize)]
pub struct Summary {
    id: String,
    title: String,
    done: bool,
    due: Option<String>,
    time: Option<String>,
    revision: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    list: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remind: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    repeat: String,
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
        list: task.list,
        priority: (task.priority != 0)
            .then(|| PRIORITIES.get(usize::from(task.priority)).copied())
            .flatten(),
        tags: task.tags,
        remind: task.reminder.and_then(local_time),
        repeat: task.repeat,
        order: task.order,
    })?;
    rows.sort_unstable_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    Ok(rows)
}

/// The names of the lists, in the person's order. A task whose `list` is empty is on none.
pub fn lists(root: &Path) -> Result<Vec<String>, String> {
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    if !exists(&root, DIR)? {
        return Ok(Vec::new());
    }
    Ok(get(&root, LISTS)?.unwrap_or_default())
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
        (Some(date), Some(t)) => task.reschedule_at(date, minutes_of_day(t).ok_or(Invalid)?),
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

/// The file of a task or of the list names. One that `load` could not read back is refused before
/// anything is written, or no task would load again.
fn bytes(value: &impl Serialize) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_SCAN_BYTES {
        return Err(format!(
            "A task or list file of {} bytes is over the {MAX_SCAN_BYTES} byte limit; nothing was written",
            bytes.len()
        ));
    }
    Ok(bytes)
}

pub fn save(root: &Path, before: &Data, after: &Data) -> Result<(), String> {
    save_expecting(root, before, after, None)
}

/// The revision of one task's file; `None` when there is no such task.
pub fn task_revision(root: &Path, id: &str) -> Result<Option<Revision>, String> {
    let root = paths::canonical_root(root).map_err(|e| e.to_string())?;
    file_revision(&root, &task_path(id)?)
}

fn file_revision(root: &Path, path: &str) -> Result<Option<Revision>, String> {
    if !exists(root, DIR)? || !exists(root, path)? {
        return Ok(None);
    }
    let bytes = read::read_file(root, path).map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(revision_of(&bytes)))
}

/// `save`, which also refuses unless the file of one task is at exactly the expected revision, or absent for `None`.
pub(crate) fn save_expecting(
    root: &Path,
    before: &Data,
    after: &Data,
    expected: Option<(&str, Option<&str>)>,
) -> Result<(), String> {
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
    if let Some((id, revision)) = expected {
        let path = task_path(id)?;
        if file_revision(&root, &path)?.as_deref() != revision {
            return Err(format!("Changed on disk: {path}"));
        }
    }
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

    fn local_ms(text: &str) -> i64 {
        TimeZone::system()
            .to_timestamp(text.parse().unwrap())
            .unwrap()
            .as_millisecond()
    }

    #[test]
    fn reminders_skip_missing_minutes_and_choose_the_first_repeated_minute() {
        let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        let day = SignedDuration::from_hours(24);
        for (before, expected) in [
            ("2026-03-07T07:35:12.345Z", "2026-03-08T07:00:12.345Z"),
            ("2026-10-31T05:35:12.345Z", "2026-11-01T05:35:12.345Z"),
        ] {
            assert_eq!(
                shifted(&zone, before.parse().unwrap(), day),
                Some(expected.parse::<Timestamp>().unwrap().as_millisecond())
            );
        }
    }

    #[test]
    fn a_stored_time_in_a_gap_moves_forward_and_in_a_fold_takes_the_first() {
        let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        let instant = |local: &str| local_datetime(local).and_then(|at| stored_instant(&zone, at));
        let stamp = |utc: &str| Some(utc.parse::<Timestamp>().unwrap().as_millisecond());
        assert_eq!(instant("2026-03-08 02:30"), stamp("2026-03-08T07:00:00Z"));
        assert_eq!(instant("2026-11-01 01:30"), stamp("2026-11-01T05:30:00Z"));
    }

    #[test]
    fn reminder_choices_follow_due_time_and_filter_past_times() {
        let due = task_instant("2099-01-02", "15:00", false).unwrap();
        let now = due - 2 * 1440 * 60_000;
        let kinds = |due, time, now| -> Vec<&'static str> {
            reminder_choices(due, time, now)
                .into_iter()
                .map(|choice| choice.kind)
                .collect()
        };
        assert_eq!(
            kinds(Some("2099-01-02"), Some("15:00"), now),
            ["due", "before10", "before60", "beforeDay"]
        );
        assert_eq!(
            reminder_choices(Some("2099-01-02"), Some("15:00"), now)[0].at_ms,
            due
        );
        assert_eq!(kinds(Some("2099-01-02"), None, now), ["day9", "previous9"]);
        assert_eq!(kinds(None, None, now), ["in10", "in60"]);
        assert!(kinds(Some("2099-01-02"), Some("15:00"), due).is_empty());
    }

    #[test]
    fn a_day_before_keeps_the_wall_time_across_a_clock_change() {
        let zone = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        let stamp = |utc: &str| utc.parse::<Timestamp>().unwrap().as_millisecond();
        let at = |due: &str, time: Option<&str>, kind: &str| {
            choices_in(Some(&zone), Some(due), time, 0)
                .into_iter()
                .find(|choice| choice.kind == kind)
                .map(|choice| choice.at_ms)
        };
        // 09:00 the day before spring forward is EST, the due day EDT: 23 hours apart.
        assert_eq!(
            at("2026-03-08", Some("09:00"), "beforeDay"),
            Some(stamp("2026-03-07T14:00:00Z"))
        );
        assert_eq!(
            at("2026-03-08", None, "previous9"),
            Some(stamp("2026-03-07T14:00:00Z"))
        );
        // Falling back they are 25 hours apart.
        assert_eq!(
            at("2026-11-01", Some("09:00"), "beforeDay"),
            Some(stamp("2026-10-31T13:00:00Z"))
        );
        // The previous day skips 02:30: the reminder moves to the first minute after.
        assert_eq!(
            at("2026-03-09", Some("02:30"), "beforeDay"),
            Some(stamp("2026-03-08T07:00:00Z"))
        );
    }

    #[test]
    fn a_month_end_task_returns_to_its_day_after_a_short_month() {
        let dues = |start: &str, repeat: &str, times: usize| {
            let mut task = Todo::new("Rent".into());
            task.due = Some(start.into());
            task.repeat = repeat.into();
            (0..times)
                .map(|_| {
                    // Each completion happens on the day the task is due.
                    let today = task.due.as_deref().unwrap().parse().unwrap();
                    // Through the file format, as between two launches.
                    task = serde_json::from_slice(&serde_json::to_vec(&task).unwrap()).unwrap();
                    task.toggle_on(today);
                    task.validate().unwrap();
                    task.due.clone().unwrap()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dues("2024-01-31", "monthly", 4),
            ["2024-02-29", "2024-03-31", "2024-04-30", "2024-05-31"]
        );
        assert_eq!(
            dues("2026-01-30", "monthly", 2),
            ["2026-02-28", "2026-03-30"]
        );
        assert_eq!(
            dues("2024-02-29", "yearly", 4),
            ["2025-02-28", "2026-02-28", "2027-02-28", "2028-02-29"]
        );
        // A task set for the 28th stays there.
        assert_eq!(
            dues("2026-02-28", "monthly", 2),
            ["2026-03-28", "2026-04-28"]
        );
    }

    #[test]
    fn a_new_due_day_replaces_the_remembered_one() {
        let mut task = Todo::new("Rent".into());
        task.due = Some("2026-01-31".into());
        task.repeat = "monthly".into();
        task.toggle_on("2026-01-31".parse().unwrap());
        assert_eq!(task.repeat_day, Some(31));
        task.reschedule(Some("2026-04-30".into()));
        assert_eq!(task.repeat_day, None);
        task.toggle_on("2026-04-30".parse().unwrap());
        assert_eq!(task.due.as_deref(), Some("2026-05-30"));
    }

    #[test]
    fn moving_a_completed_task_preserves_wall_time_and_reopens_it() {
        let mut task = Todo::new("Follow up".into());
        task.done = true;
        task.due = Some("2026-11-18".into());
        task.time = Some("10:00".into());
        task.reminder = Some(local_ms("2026-11-18T09:30"));
        task.reschedule(Some("2026-11-20".into()));
        assert!(!task.done);
        assert_eq!(task.time.as_deref(), Some("10:00"));
        assert_eq!(task.reminder, Some(local_ms("2026-11-20T09:30")));
        task.reschedule_at("2026-11-21".into(), 15);
        assert_eq!(task.time.as_deref(), Some("00:15"));
        assert_eq!(task.reminder, Some(local_ms("2026-11-20T23:45")));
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

    #[test]
    fn a_file_too_large_to_read_back_is_never_written() {
        let root = vault();
        let mut small = Todo::new("Small".into());
        small.order = 1;
        let kept = Data {
            tasks: vec![small],
            lists: vec!["Work".into()],
        };
        save(&root, &Data::default(), &kept).unwrap();

        let huge = "x".repeat(MAX_SCAN_BYTES);
        let mut with_task = kept.clone();
        with_task.lists.push("Home".into());
        with_task.tasks[0].notes.clone_from(&huge);
        assert!(save(&root, &kept, &with_task).is_err());
        let mut with_list = kept.clone();
        with_list.lists.push(huge);
        with_list.tasks[0].title = "Renamed".into();
        assert!(save(&root, &kept, &with_list).is_err());
        // Neither file of a refused save changed, and everything still loads.
        assert_eq!(load(&root).unwrap(), kept);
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
        task.reminder = Some(local_ms("2024-01-30T09:15"));
        task.toggle_on("2024-03-10".parse().unwrap());
        assert_eq!(task.due.as_deref(), Some("2024-03-31"));
        assert_eq!(task.reminder, Some(local_ms("2024-03-30T09:15")));
        assert!(!task.done && !task.subtasks[0].1);
        for (repeat, expected) in [
            ("daily", "2024-03-01"),
            ("weekly", "2024-03-07"),
            ("yearly", "2025-02-28"),
        ] {
            let leap = Date::new(2024, 2, 29).unwrap();
            assert_eq!(
                next_date(leap, leap, repeat, leap.day())
                    .unwrap()
                    .to_string(),
                expected
            );
        }
    }
}
