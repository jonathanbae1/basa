//! The lists the sidebar and the Tags, Tag and Tasks views show: tags with counts, the pages of
//! a tag, every open and done task, and the favorites. Pure functions
//! over the index, as in `convert`.

use basa_core::favorites;
use basa_core::model::{PageMeta, WorkspaceState};
use basa_core::tags::{collect_tags, pages_with_tag};
use basa_core::tasks::{TaskRef, collect_reminders, collect_tasks};
use basa_core::tree::ancestors_of;

use crate::{FfiPageRef, FfiTag, FfiTask};

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

pub(crate) fn page_ref(state: &WorkspaceState, page: &PageMeta) -> FfiPageRef {
    let mut path: Vec<String> = ancestors_of(&state.pages, &page.id)
        .into_iter()
        .map(|ancestor| ancestor.display_title().to_owned())
        .collect();
    path.reverse();
    FfiPageRef {
        id: page.id.clone(),
        title: page.display_title().to_owned(),
        icon: page.icon.clone(),
        path,
        updated_at: page.updated_at,
    }
}

/// Every tag of the pages that are neither trashed nor archived, with the number of pages that
/// carry exactly that tag (`list_tags` counts the same way), sorted by name ignoring case.
pub(crate) fn tags(state: &WorkspaceState) -> Vec<FfiTag> {
    collect_tags(state)
        .into_iter()
        .map(|summary| FfiTag {
            name: summary.tag,
            count: count(summary.pages.len()),
        })
        .collect()
}

/// List pages with the exact tag or a descendant tag, most recently updated first, then by path.
pub(crate) fn pages_tagged(state: &WorkspaceState, tag: &str) -> Vec<FfiPageRef> {
    pages_with_tag(state, tag)
        .into_iter()
        .map(|page| page_ref(state, page))
        .collect()
}

/// The tasks of every page that is not trashed, archived or hiding its tasks, page by page in
/// the core's order and in document order within a page. `index` is the number
/// `task.setChecked` takes.
pub(crate) fn tasks(state: &WorkspaceState) -> Vec<FfiTask> {
    task_rows(state, collect_tasks(state))
}

pub(crate) fn reminders(state: &WorkspaceState) -> Vec<FfiTask> {
    task_rows(state, collect_reminders(state))
}

fn task_rows(state: &WorkspaceState, tasks: Vec<TaskRef>) -> Vec<FfiTask> {
    tasks
        .into_iter()
        .filter_map(|task| {
            let page = state.pages.get(&task.page_id)?;
            let tags = task.tags();
            Some(FfiTask {
                page_id: task.page_id,
                page_title: page.display_title().to_owned(),
                page_icon: page.icon.clone(),
                index: count(task.index),
                text: task.text,
                due: task.due,
                remind_at: task.remind_at,
                tags,
                own_tags: task.own_tags,
                page_tags: task.page_tags,
                checked: task.checked,
            })
        })
        .collect()
}

/// The starred pages that are not in the trash, in favorite order (FORMAT FAV-2).
pub(crate) fn favorite_pages(state: &WorkspaceState) -> Vec<FfiPageRef> {
    favorites::favorites(&state.pages)
        .into_iter()
        .map(|page| page_ref(state, page))
        .collect()
}
