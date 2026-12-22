//! Changing tasks: the checkboxes of a page, and My tasks (`basa_vault::personal`). Listing page tasks is a query
//! (`queries.rs`).

use super::Door;
use super::args::{arg_bool, arg_int, arg_str, valid_date};
use super::batch::rejected_reply;
use super::replies::{
    Extras, Failure, from_rejection, render_outcome, vault_failure, write_failure,
};
use super::table::{OFFSET_DEFAULT, PAGE_LIMIT_DEFAULT};
use basa_core::model::MAX_TITLE_LENGTH;
use basa_core::ops::{Change, OnConflict, RejectCode, revision_of};
use basa_core::task_due::set_due;
use basa_core::tasks::{ToggleError, set_task_checked_in_bytes};
use basa_vault::personal::{self, Data, ScheduleError, Todo};
use basa_vault::session::PageRef;
use serde_json::{Map, Value, json};

impl Door {
    // ----- the checkboxes of a page -----

    pub(super) fn reschedule_task(&mut self, m: &Map<String, Value>) -> Value {
        let due = arg_str(m, "due").filter(|s| *s != "clear");
        let time = arg_str(m, "remind_at").map(|s| if s == "clear" { "" } else { s });
        self.edit_task(m, |bytes, index| {
            set_due(bytes, index, due, time).map_err(from_rejection)
        })
    }

    pub(super) fn complete_task(&mut self, m: &Map<String, Value>) -> Value {
        let done = arg_bool(m, "done").unwrap_or(true);
        self.edit_task(m, |bytes, index| {
            set_task_checked_in_bytes(bytes, index, done).map_err(|error| match error {
                ToggleError::OutOfRange { index, len } => Failure::invalid(
                    "invalid_index",
                    format!("the page has {len} tasks and no task {index}"),
                ),
                ToggleError::NotLocated => {
                    Failure::invalid("unsupported_task", "the task has no source checkbox")
                }
                ToggleError::Unreadable => Failure::new(
                    RejectCode::ReadOnly,
                    "read_only",
                    "the page has no editable document",
                ),
            })
        })
    }

    /// Rewrites the page with what `edit` makes of the task at `index`; `None` is a task that is that way already.
    /// An index only means something in the version it was listed from, so a page at another revision is refused.
    fn edit_task(
        &mut self,
        m: &Map<String, Value>,
        edit: impl FnOnce(&[u8], usize) -> Result<Option<Vec<u8>>, Failure>,
    ) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision");
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base, None),
        };
        let fail = |f: Failure| write_failure(&f, &target.path, base, Some(&target.info));
        let read = match self.vault.read_page(&PageRef::Id(target.info.id.clone())) {
            Ok(read) => read,
            Err(e) => return fail(vault_failure(&e, "page", text)),
        };
        if Some(read.revision.as_str()) != base {
            return fail(Failure::new(
                RejectCode::Conflict,
                "stale_revision",
                "the page changed; refresh list_tasks and use the new revision and index",
            ));
        }
        let index = arg_int(m, "index").unwrap_or_default() as usize;
        let bytes = match edit(&read.bytes, index) {
            Ok(bytes) => bytes.unwrap_or(read.bytes),
            Err(f) => return fail(f),
        };
        let mut request = self.request(
            m,
            &target.path,
            Some(read.revision),
            Change::Replace { bytes },
            Vec::new(),
        );
        request.on_conflict = OnConflict::Reject;
        let out = self.vault.write(request);
        render_outcome(&out, Some(&target.info), Extras::default())
    }

    // ----- My tasks -----

    pub(super) fn list_personal_tasks(&mut self, m: &Map<String, Value>) -> Value {
        if self.hub {
            return Failure::invalid("local_only", "List personal tasks on the device.")
                .read_reply();
        }
        let rows = match personal::list(self.vault.root()) {
            Ok(rows) => rows,
            Err(e) => return storage_failure(e).read_reply(),
        };
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        let start = offset.min(rows.len());
        let end = (start + limit).min(rows.len());
        json!({"total": rows.len(), "tasks": &rows[start..end]})
    }

    pub(super) fn reschedule_personal_task(&mut self, m: &Map<String, Value>) -> Value {
        if self.hub {
            return rejected_reply(&Failure::invalid(
                "local_only",
                "Move personal tasks on the device.",
            ));
        }
        let id = arg_str(m, "id").unwrap_or_default();
        let base = arg_str(m, "base_revision").unwrap_or_default();
        let due = arg_str(m, "due").filter(|s| *s != "clear");
        if due.is_some_and(|date| !valid_date(date)) {
            return rejected_reply(&Failure::invalid("invalid_due", "Use YYYY-MM-DD or clear."));
        }
        let time = arg_str(m, "time");
        match personal::reschedule(self.vault.root(), id, base, due.map(str::to_owned), time) {
            Ok(revision) => json!({
                "outcome": "applied", "id": id, "base": base,
                "revision": revision, "noop": revision == base
            }),
            Err(error) => rejected_reply(&match error {
                ScheduleError::Invalid => Failure::invalid(
                    "invalid_task",
                    "Use a listed id and a valid schedule. Only dated tasks can have an HH:MM time.",
                ),
                ScheduleError::Missing => missing_task(),
                ScheduleError::Stale => stale_task(),
                ScheduleError::Store(e) => storage_failure(e),
            }),
        }
    }

    pub(super) fn create_personal_task(&mut self, m: &Map<String, Value>) -> Value {
        self.add_personal_task(m)
            .unwrap_or_else(|f| rejected_reply(&f))
    }

    fn add_personal_task(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        self.device_tasks()?;
        let mut task = Todo::new(task_title(m)?.unwrap_or_default());
        task.due = arg_str(m, "due").map(str::to_owned);
        if task.due.as_deref().is_some_and(|date| !valid_date(date)) {
            return Err(Failure::invalid("invalid_due", "Use YYYY-MM-DD."));
        }
        task.time = arg_str(m, "time").map(str::to_owned);
        if let Some(time) = &task.time
            && (task.due.is_none() || !valid_time(time))
        {
            return Err(Failure::invalid(
                "invalid_time",
                "Use a local HH:MM time, together with due.",
            ));
        }
        let root = self.vault.root();
        let tasks = personal::load(root).map_err(storage_failure)?.tasks;
        task.order = tasks.last().map_or(0, |last| last.order.saturating_add(1));
        let after = only(task);
        personal::save(root, &Data::default(), &after).map_err(storage_failure)?;
        personal_reply(&after.tasks[0], None)
    }

    pub(super) fn update_personal_task(&mut self, m: &Map<String, Value>) -> Value {
        self.change_personal_task(m)
            .unwrap_or_else(|f| rejected_reply(&f))
    }

    fn change_personal_task(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        self.device_tasks()?;
        let (title, done) = (task_title(m)?, arg_bool(m, "done"));
        if title.is_none() && done.is_none() {
            return Err(Failure::bad_argument("title", "give title, done or both"));
        }
        let id = arg_str(m, "id").unwrap_or_default();
        let base = arg_str(m, "base_revision").unwrap_or_default();
        let root = self.vault.root();
        // Loaded before the revision is compared: a write between the two leaves `before` older than the file, and
        // `save` compares `before` with the file under the vault lock.
        let before = personal::load(root)
            .map_err(storage_failure)?
            .tasks
            .into_iter()
            .find(|task| task.id == id)
            .ok_or_else(missing_task)?;
        if self.personal_revision(id)?.as_deref() != Some(base) {
            return Err(stale_task());
        }
        let mut task = before.clone();
        if let Some(title) = title {
            task.title = title;
        }
        if done.is_some_and(|done| done != task.done) {
            task.toggle();
        }
        if task == before {
            return Ok(json!({
                "outcome": "applied", "id": id, "title": task.title, "done": task.done,
                "due": task.due, "time": task.time, "base": base, "revision": base, "noop": true
            }));
        }
        let after = only(task);
        if let Err(error) = personal::save(root, &only(before), &after) {
            return Err(if self.personal_revision(id)?.as_deref() == Some(base) {
                storage_failure(error)
            } else {
                stale_task()
            });
        }
        personal_reply(&after.tasks[0], Some(base))
    }

    fn device_tasks(&self) -> Result<(), Failure> {
        if self.hub {
            return Err(Failure::invalid(
                "local_only",
                "Change personal tasks on the device.",
            ));
        }
        Ok(())
    }

    /// The revision `list_personal_tasks` shows for the task `id`.
    fn personal_revision(&self, id: &str) -> Result<Option<String>, Failure> {
        let rows = personal::list(self.vault.root()).map_err(storage_failure)?;
        Ok(rows.iter().find_map(|row| {
            let row = super::replies::to_json(row);
            (row["id"] == id).then(|| row["revision"].as_str().map(str::to_owned))?
        }))
    }
}

/// The collection holding just this task: `save` writes what differs and leaves every other task alone.
fn only(task: Todo) -> Data {
    Data {
        tasks: vec![task],
        lists: Vec::new(),
    }
}

/// The task as written, with the revision of its file. The revision is that of the bytes `save` writes, not of the
/// file read again: a change made since then must make the caller's next write stale.
fn personal_reply(task: &Todo, base: Option<&str>) -> Result<Value, Failure> {
    let bytes = serde_json::to_vec_pretty(task).map_err(|e| Failure::internal(e.to_string()))?;
    let mut reply = json!({
        "outcome": "applied", "id": task.id, "title": task.title, "done": task.done,
        "due": task.due, "time": task.time, "revision": revision_of(&bytes), "noop": false
    });
    if let Some(base) = base {
        reply["base"] = json!(base);
    }
    Ok(reply)
}

fn task_title(m: &Map<String, Value>) -> Result<Option<String>, Failure> {
    let Some(title) = arg_str(m, "title").map(str::trim) else {
        return Ok(None);
    };
    if title.is_empty() || title.chars().count() > MAX_TITLE_LENGTH {
        return Err(Failure::invalid(
            "bad_title",
            format!("title must be 1 to {MAX_TITLE_LENGTH} characters after trimming"),
        )
        .with("argument", "title"));
    }
    Ok(Some(title.to_owned()))
}

/// `HH:MM`, 00:00 to 23:59.
fn valid_time(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && [b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit)
        && &text[..2] < "24"
        && b[3] < b'6'
}

fn missing_task() -> Failure {
    Failure::new(
        RejectCode::NotFound,
        "missing_task",
        "Task not found; refresh list_personal_tasks.",
    )
}

fn stale_task() -> Failure {
    Failure::new(
        RejectCode::Conflict,
        "stale_revision",
        "Task changed; refresh list_personal_tasks.",
    )
}

fn storage_failure(message: String) -> Failure {
    Failure::new(RejectCode::Io, "personal_tasks", message)
}
