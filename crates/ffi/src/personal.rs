//! Personal tasks: the synced files of `Basa Tasks/`, which are not pages. The rules of a repeating task and of its
//! reminder are `basa_vault::personal`'s, so every shell moves a task the same way.
use basa_vault::personal::{self, Data, Todo};

use crate::{VaultError, VaultHandle, lock};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSubtask {
    pub title: String,
    pub done: bool,
}

/// One personal task.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiTodo {
    /// Lowercase ASCII letters, digits and `-`: a part of the file name.
    pub id: String,
    pub title: String,
    pub notes: String,
    /// The name of its list, empty for the task inbox.
    pub list: String,
    /// 0 (none) to 3 (high).
    pub priority: u8,
    pub tags: Vec<String>,
    /// The ids of the pages it links to.
    pub pages: Vec<String>,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    /// `HH:MM`, local.
    pub time: Option<String>,
    /// When to remind, in ms since the epoch.
    pub reminder: Option<i64>,
    /// Empty, `daily`, `weekly`, `monthly` or `yearly`.
    pub repeat: String,
    pub subtasks: Vec<FfiSubtask>,
    pub done: bool,
    pub order: i64,
}

/// Every personal task in its order, and the names of the lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct FfiPersonalTasks {
    pub tasks: Vec<FfiTodo>,
    pub lists: Vec<String>,
}

impl From<Todo> for FfiTodo {
    fn from(task: Todo) -> Self {
        Self {
            id: task.id,
            title: task.title,
            notes: task.notes,
            list: task.list,
            priority: task.priority,
            tags: task.tags,
            pages: task.pages,
            due: task.due,
            time: task.time,
            reminder: task.reminder,
            repeat: task.repeat,
            subtasks: task
                .subtasks
                .into_iter()
                .map(|(title, done)| FfiSubtask { title, done })
                .collect(),
            done: task.done,
            order: task.order,
        }
    }
}

impl From<FfiTodo> for Todo {
    fn from(task: FfiTodo) -> Self {
        Self {
            id: task.id,
            title: task.title,
            notes: task.notes,
            list: task.list,
            priority: task.priority,
            tags: task.tags,
            pages: task.pages,
            due: task.due,
            time: task.time,
            reminder: task.reminder,
            repeat: task.repeat,
            subtasks: task
                .subtasks
                .into_iter()
                .map(|s| (s.title, s.done))
                .collect(),
            done: task.done,
            order: task.order,
        }
    }
}

impl From<FfiPersonalTasks> for Data {
    fn from(data: FfiPersonalTasks) -> Self {
        Self {
            tasks: data.tasks.into_iter().map(Todo::from).collect(),
            lists: data.lists,
        }
    }
}

fn refused(message: String) -> VaultError {
    VaultError::WriteRefused { message }
}

#[uniffi::export]
impl VaultHandle {
    /// The personal tasks. A task file this version cannot read is an error, so that no save drops it.
    pub fn personal_tasks(&self) -> Result<FfiPersonalTasks, VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        let data = personal::load(&root).map_err(|message| VaultError::Io {
            path: "Basa Tasks".into(),
            message,
        })?;
        Ok(FfiPersonalTasks {
            tasks: data.tasks.into_iter().map(FfiTodo::from).collect(),
            lists: data.lists,
        })
    }

    /// Writes what differs between `before`, the tasks as they were read, and `after`. A task or the list names that
    /// changed on disk since then refuse the whole save (`WriteRefused`). Both may hold only the tasks concerned;
    /// a task in `before` alone is deleted.
    pub fn personal_save(
        &self,
        before: FfiPersonalTasks,
        after: FfiPersonalTasks,
    ) -> Result<(), VaultError> {
        let root = lock(&self.shared.vault).root().to_path_buf();
        personal::save(&root, &before.into(), &after.into()).map_err(refused)
    }
}

/// The date written at an end of a quick entry ("Review tomorrow 3pm", "내일 오후 3시 검토"), and the text without it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiQuickDue {
    /// Empty when the entry is a date alone.
    pub title: String,
    /// `YYYY-MM-DD`.
    pub due: String,
    /// `HH:MM`, local.
    pub time: Option<String>,
}

/// Reads the date of a quick entry relative to the caller's local day `today` (`YYYY-MM-DD`). `None`: the text is all
/// title.
#[uniffi::export]
pub fn quick_due(text: String, today: String) -> Option<FfiQuickDue> {
    basa_core::tasks::quick_due(&text, &today).map(|(title, due, time)| FfiQuickDue {
        title,
        due,
        time,
    })
}

/// A new task with its own id. Nothing is written.
#[uniffi::export]
pub fn personal_new(title: String) -> FfiTodo {
    Todo::new(title).into()
}

/// The task after its checkbox was tapped: a repeating one moves to its next date. Nothing is written.
#[uniffi::export]
pub fn personal_toggled(task: FfiTodo) -> FfiTodo {
    let mut task = Todo::from(task);
    task.toggle();
    task.into()
}

/// The task moved to the day `due`, at `minutes` of the day when given; its reminder keeps its lead. No day removes the
/// time, the reminder and the repeat. Nothing is written.
#[uniffi::export]
pub fn personal_rescheduled(task: FfiTodo, due: Option<String>, minutes: Option<i32>) -> FfiTodo {
    let mut task = Todo::from(task);
    match (due, minutes) {
        (Some(day), Some(minutes)) => task.reschedule_at(day, minutes),
        (day, _) => task.reschedule(day),
    }
    task.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_vault::session::OpenOptions;

    #[test]
    fn a_quick_entry_gives_its_date_and_the_title_without_it() {
        let read = |text: &str| quick_due(text.into(), "2099-01-04".into());
        let review = |title: &str, day: &str, time: Option<&str>| {
            Some(FfiQuickDue {
                title: title.into(),
                due: day.into(),
                time: time.map(Into::into),
            })
        };
        assert_eq!(
            read("Check draft today"),
            review("Check draft", "2099-01-04", None)
        );
        assert_eq!(
            read("내일 오후 3시 검토"),
            review("검토", "2099-01-05", Some("15:00"))
        );
        let weekdays = |text: &str| quick_due(text.into(), "2026-12-28".into());
        assert_eq!(
            weekdays("call the bank friday 3pm"),
            review("call the bank", "2027-01-01", Some("15:00"))
        );
        assert_eq!(
            weekdays("다음 주 금요일 오후 3시 검토"),
            review("검토", "2027-01-08", Some("15:00"))
        );
        assert_eq!(read("Read today's paper"), None);
    }

    #[test]
    fn a_save_names_only_the_tasks_it_changes_and_refuses_a_stale_one() {
        let dir = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let vault = VaultHandle::open_with(
            dir.path().to_str().unwrap(),
            OpenOptions {
                state_root: Some(state.path().to_path_buf()),
            },
        )
        .unwrap();
        let only = |task: &FfiTodo| FfiPersonalTasks {
            tasks: vec![task.clone()],
            lists: Vec::new(),
        };
        let (first, second) = (personal_new("Call".into()), personal_new("Write".into()));
        vault
            .personal_save(
                FfiPersonalTasks::default(),
                FfiPersonalTasks {
                    tasks: vec![first.clone(), second.clone()],
                    lists: Vec::new(),
                },
            )
            .unwrap();
        let done = personal_toggled(first.clone());
        vault.personal_save(only(&first), only(&done)).unwrap();
        assert!(matches!(
            vault.personal_save(only(&first), FfiPersonalTasks::default()),
            Err(VaultError::WriteRefused { .. })
        ));
        vault
            .personal_save(only(&second), FfiPersonalTasks::default())
            .unwrap();
        assert_eq!(vault.personal_tasks().unwrap().tasks, vec![done]);
    }
}
