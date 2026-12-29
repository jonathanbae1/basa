//! A proposal freezes the entire native task, including the result of advancing a recurrence.
//! Applying it later must not recompute that result or overwrite intervening changes.
use super::actions::Probe;
use super::{Action, AssistantError, Edit, EditState, Result, Source};
use crate::personal::{self, Data, Todo};
use crate::session::Vault;
use basa_core::model::MAX_TITLE_LENGTH;
use basa_core::ops::{Revision, revision_of};
use jiff::civil::{Date, Time};
use serde_json::Map;
use serde_json::Value;

fn invalid(message: &str) -> AssistantError {
    AssistantError::Refused(message.into())
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().ok_or_else(|| invalid("Expected task text."))
}

fn schedule(task: &mut Todo, fields: &Map<String, Value>) -> Result<()> {
    let due = match fields.get("due") {
        Some(Value::Null) => None,
        Some(value) => {
            let date = text(value)?;
            if date.len() != 10 || !date.parse::<Date>().is_ok_and(|d| d.to_string() == date) {
                return Err(invalid("Use a valid YYYY-MM-DD due date."));
            }
            Some(date)
        }
        None => task.due.as_deref(),
    };
    let time = match fields.get("time") {
        Some(Value::Null) => None,
        Some(value) => Some(text(value)?),
        None => task.time.as_deref().filter(|_| due.is_some()),
    };
    let clear_schedule = fields.get("due") == Some(&Value::Null);
    if due != task.due.as_deref()
        || time != task.time.as_deref()
        || (clear_schedule && (!task.repeat.is_empty() || task.reminder.is_some()))
    {
        match (due, time) {
            (Some(date), Some(clock)) => {
                let t = Time::strptime("%H:%M", clock)
                    .ok()
                    .filter(|t| t.strftime("%H:%M").to_string() == clock)
                    .ok_or_else(|| invalid("Use a valid HH:MM task time."))?;
                task.reschedule_at(
                    date.into(),
                    i32::from(t.hour()) * 60 + i32::from(t.minute()),
                );
            }
            (None, Some(_)) => return Err(invalid("A task time needs a due date.")),
            (date, None) => {
                task.reschedule(date.map(str::to_owned));
                task.time = None;
            }
        }
    }
    if let Some(value) = fields.get("repeat") {
        task.repeat = match text(value)? {
            "none" => String::new(),
            rule @ ("daily" | "weekly" | "monthly" | "yearly") => rule.into(),
            _ => {
                return Err(invalid(
                    "Use none, daily, weekly, monthly or yearly for repeat.",
                ));
            }
        };
    }
    if let Some(value) = fields.get("remind") {
        task.reminder =
            match text(value)?.trim() {
                "" => None,
                local => Some(personal::parse_local_time(local).ok_or_else(|| {
                    invalid("Use an unambiguous local YYYY-MM-DD HH:MM reminder.")
                })?),
            };
    }
    if clear_schedule && (!task.repeat.is_empty() || task.reminder.is_some()) {
        return Err(invalid(
            "Clearing the due date also clears repeat and reminder.",
        ));
    }
    if let Some(value) = fields.get("done") {
        let done = value
            .as_bool()
            .ok_or_else(|| invalid("Use true or false for done."))?;
        if done != task.done {
            task.toggle();
        }
    }
    Ok(())
}

fn update(task: &mut Todo, fields: &Map<String, Value>, lists: &[String]) -> Result<()> {
    for (key, value) in fields {
        match key.as_str() {
            "id" | "due" | "time" | "repeat" | "remind" | "done" => (),
            "title" => {
                let title = text(value)?.trim();
                if title.is_empty() || title.chars().count() > MAX_TITLE_LENGTH {
                    return Err(invalid("The task title is missing or too long."));
                }
                title.clone_into(&mut task.title);
            }
            "notes" => text(value)?.clone_into(&mut task.notes),
            "priority" => {
                let name = text(value)?;
                task.priority = personal::PRIORITIES
                    .iter()
                    .position(|p| *p == name)
                    .ok_or_else(|| invalid("Use none, low, medium or high for priority."))?
                    as u8;
            }
            "list" => {
                let name = text(value)?.trim();
                if !name.is_empty() && !lists.iter().any(|list| list == name) {
                    return Err(invalid("Choose an existing task list."));
                }
                name.clone_into(&mut task.list);
            }
            "tags" => {
                task.tags.clear();
                for tag in value
                    .as_array()
                    .ok_or_else(|| invalid("Expected an array of task tags."))?
                {
                    let tag = text(tag)?.trim().trim_start_matches('#').trim();
                    if tag.is_empty()
                        || tag.chars().count() > 100
                        || tag.contains(|c: char| c == ',' || c.is_whitespace())
                    {
                        return Err(invalid("Use one word of at most 100 characters per tag."));
                    }
                    if !task.tags.iter().any(|old| old == tag) {
                        if task.tags.len() == 50 {
                            return Err(invalid("A task can have at most 50 tags."));
                        }
                        task.tags.push(tag.into());
                    }
                }
            }
            _ => return Err(invalid("Unsupported task field.")),
        }
    }
    schedule(task, fields)
}

fn preview(task: &Todo) -> Result<String> {
    serde_json::to_string_pretty(task).map_err(|e| invalid(&e.to_string()))
}

impl Vault {
    /// Only a snapshot the caller already read can authorize an update. New IDs are native.
    pub fn propose_task(
        &mut self,
        before: Option<&Todo>,
        fields: &Value,
        source: Source,
    ) -> Result<Edit> {
        let fields = fields
            .as_object()
            .ok_or_else(|| invalid("Expected a task object."))?;
        match (before, fields.get("id")) {
            (Some(old), Some(Value::String(id))) if id == &old.id => (),
            (None, None) if fields.contains_key("title") => (),
            _ => {
                return Err(invalid(
                    "Use a previously read task ID or give a new title without an ID.",
                ));
            }
        }
        let data = personal::load(self.root()).map_err(AssistantError::Refused)?;
        let mut task = if let Some(old) = before {
            if !data.tasks.contains(old) {
                return Err(AssistantError::Stale(
                    "The task changed since it was read.".into(),
                ));
            }
            old.clone()
        } else {
            let mut task = Todo::new(String::new());
            task.order = data
                .tasks
                .last()
                .map_or(0, |last| last.order.saturating_add(1));
            task
        };
        update(&mut task, fields, &data.lists)?;
        if Some(&task) == before {
            return Err(invalid("The change leaves the task as it is."));
        }
        let mut edit = self.new_edit(task.id.clone(), task.title.clone(), source)?;
        edit.action = Some(Action::PersonalTask);
        if let Some(old) = before {
            edit.before = preview(old)?;
            // The exact file: the task's generation for accepting, recovery and undo.
            edit.old_revision =
                personal::task_revision(self.root(), &old.id).map_err(AssistantError::Refused)?;
        }
        edit.after = preview(&task)?;
        self.save_proposal(edit)
    }

    /// Judges an interrupted task change by the task as it is now.
    pub(super) fn probe_task(&self, edit: &mut Edit, undo: bool) -> Result<Probe> {
        let parse = |snapshot: &str| -> Result<Todo> {
            serde_json::from_str(snapshot).map_err(|e| invalid(&e.to_string()))
        };
        let before = (!edit.before.is_empty())
            .then(|| parse(&edit.before))
            .transpose()?;
        let after = Some(parse(&edit.after)?);
        let now =
            personal::task_revision(self.root(), &edit.page_id).map_err(AssistantError::Refused)?;
        // A file Basa writes holds exactly the preview's bytes.
        let written = |task: &Option<Todo>, snapshot: &str| {
            task.as_ref().map(|_| revision_of(snapshot.as_bytes()))
        };
        let made = written(&after, &edit.after);
        let (from, to) = if undo {
            (made, written(&before, &edit.before))
        } else {
            (edit.old_revision.clone(), made)
        };
        Ok(if now == to {
            if !undo {
                edit.new_revision = to;
            }
            Probe::Done
        } else if now == from {
            Probe::Untouched
        } else {
            Probe::Unknown("The task changed while this was interrupted. Check the task.".into())
        })
    }

    /// The task delta to save, and the file revision it has to be saved over.
    fn task_change(&self, edit: &Edit, undo: bool) -> Result<(Data, Data, Option<Revision>)> {
        let decode = |snapshot: &str| -> Result<Todo> {
            let task: Todo = serde_json::from_str(snapshot).map_err(|e| invalid(&e.to_string()))?;
            if task.id != edit.page_id {
                return Err(invalid("The task ID does not match the preview."));
            }
            Ok(task)
        };
        let before = (!edit.before.is_empty())
            .then(|| decode(&edit.before))
            .transpose()?;
        let after = Some(decode(&edit.after)?);
        if edit.old_revision.is_some() != before.is_some()
            || (undo && edit.new_revision != Some(revision_of(edit.after.as_bytes())))
        {
            return Err(invalid("The task preview has changed."));
        }
        let expected = if undo {
            edit.new_revision.clone()
        } else {
            edit.old_revision.clone()
        };
        let current =
            personal::task_revision(self.root(), &edit.page_id).map_err(AssistantError::Refused)?;
        let (from, to) = if undo {
            (after, before)
        } else {
            (before, after)
        };
        let data = personal::load(self.root()).map_err(AssistantError::Refused)?;
        if current != expected
            || data.tasks.iter().find(|task| task.id == edit.page_id) != from.as_ref()
        {
            return Err(AssistantError::Stale(
                "The task changed since this preview.".into(),
            ));
        }
        if let Some(next) = &to
            && !next.list.is_empty()
            && from.as_ref().is_none_or(|old| old.list != next.list)
            && !data.lists.contains(&next.list)
        {
            return Err(AssistantError::Stale(
                "The task list no longer exists.".into(),
            ));
        }
        // Only this delta goes to save, which compares the task and its revision again under the vault lock.
        let delta = |task: Option<Todo>| Data {
            tasks: task.into_iter().collect(),
            lists: Vec::new(),
        };
        Ok((delta(from), delta(to), expected))
    }

    pub(super) fn task_problem(&self, edit: &Edit) -> Result<Option<String>> {
        match self.task_change(edit, edit.state == EditState::Applied) {
            Ok(_) => Ok(None),
            Err(AssistantError::Stale(message)) => Ok(Some(message)),
            Err(error) => Err(error),
        }
    }

    pub(super) fn apply_task(&mut self, edit: &mut Edit, undo: bool) -> Result<()> {
        let (from, to, expected) = self.task_change(edit, undo)?;
        let expected = Some((edit.page_id.as_str(), expected.as_deref()));
        personal::save_expecting(self.root(), &from, &to, expected)
            .map_err(AssistantError::Refused)?;
        if !undo {
            edit.new_revision = Some(revision_of(edit.after.as_bytes()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::Origin;
    use serde_json::json;
    use std::fs;

    fn source() -> Source {
        Source {
            turn: None,
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Task".into(),
        }
    }

    #[test]
    fn invalid_input_cannot_select_a_file_or_silently_drop_fields() {
        for fields in [
            json!({"path":"../note.md"}),
            json!({"delete":true}),
            json!({"order":2}),
            json!({"title":" "}),
            json!({"done":"true"}),
            json!({"due":"2027-02-29"}),
            json!({"time":"12:30"}),
            json!({"due":"2028-02-29", "time":"24:00"}),
            json!({"repeat":"sometimes"}),
            json!({"tags":["two words"]}),
        ] {
            assert!(
                update(&mut Todo::default(), fields.as_object().unwrap(), &[]).is_err(),
                "{fields}"
            );
        }
    }

    #[test]
    fn completion_advances_recurrence_and_clearing_due_removes_schedule() {
        let mut task = Todo::new("Call".into());
        task.subtasks.push(("Prepare".into(), true));
        task.pages.push("linked".into());
        let fields = json!({"done":true, "repeat":"daily", "due":"9998-02-28", "time":"09:30"});
        update(&mut task, fields.as_object().unwrap(), &[]).unwrap();
        assert_eq!(task.due.as_deref(), Some("9998-03-01"));
        assert!(!task.done && !task.subtasks[0].1);
        assert_eq!(task.pages, ["linked"]);
        task.reminder = Some(1000);
        update(&mut task, json!({"due":null}).as_object().unwrap(), &[]).unwrap();
        assert!(
            task.due.is_none()
                && task.time.is_none()
                && task.reminder.is_none()
                && task.repeat.is_empty()
        );
    }

    #[test]
    fn undo_creation_respects_later_edits_and_other_tasks() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vault");
        fs::create_dir(&path).unwrap();
        let mut vault = Vault::open(
            &path,
            crate::session::OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap();
        assert!(
            vault
                .propose_task(None, &json!({"id":"chosen", "title":"Call"}), source())
                .is_err()
        );
        let mut edit = vault
            .propose_task(None, &json!({"title":"Call"}), source())
            .unwrap();
        assert!(personal::load(&path).unwrap().tasks.is_empty());
        vault.apply_task(&mut edit, false).unwrap();
        edit.state = EditState::Applied;
        let original = personal::load(&path).unwrap();
        let mut changed = original.clone();
        changed.tasks[0].notes = "Later".into();
        changed.tasks.push(Todo::new("Keep".into()));
        changed.lists.push("Work".into());
        personal::save(&path, &original, &changed).unwrap();
        assert!(vault.task_problem(&edit).unwrap().is_some());
        assert!(matches!(
            vault.apply_task(&mut edit, true),
            Err(AssistantError::Stale(_))
        ));
        let mut restored = changed.clone();
        restored.tasks[0].notes.clear();
        personal::save(&path, &changed, &restored).unwrap();
        vault.apply_task(&mut edit, true).unwrap();
        restored.tasks.remove(0);
        assert_eq!(personal::load(&path).unwrap(), restored);
    }
}
