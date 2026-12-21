//! Focused field patches and the task checkbox edit.

use serde_json::Value;

use crate::commands::{
    Command, PageFiles, Planned, invalid, parse_writable, patch, require_file, require_page, write,
};
use crate::favorites;
use crate::model::{PageId, PageMeta, WorkspaceState};
use crate::ops::{Change, RejectCode, Rejection};
use crate::page_file::{js_trim, valid_cover};
use crate::tasks::{ToggleError, set_task_checked_in_bytes};
use crate::tree::Pages;

fn icon(value: Option<&str>) -> Result<Option<String>, Rejection> {
    let value = value.filter(|s| !s.is_empty());
    if value.is_some_and(|s| s.chars().nth(16).is_some()) {
        return Err(invalid("invalid_icon", "invalid page icon"));
    }
    Ok(value.map(str::to_owned))
}

fn cover(value: Option<&str>) -> Result<Option<String>, Rejection> {
    let Some(value) = value.map(js_trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    valid_cover(&Value::String(value.to_owned()))
        .map(Some)
        .ok_or_else(|| invalid("invalid_cover", "invalid cover"))
}

/// The primary page comes first; secondary writes always have their own bases.
fn favorite_changes(
    pages: &Pages,
    page: &PageMeta,
    favorite: bool,
    index: Option<usize>,
) -> Result<Vec<(PageId, Option<String>)>, Rejection> {
    if !favorite {
        return Ok(vec![(page.id.clone(), None)]);
    }
    if page.favorite && index.is_none() {
        return Ok(Vec::new());
    }
    let placement = favorites::place(pages, &page.id, index)
        .map_err(|error| invalid("invalid_index", error.to_string()))?;
    let mut keys = Vec::with_capacity(placement.rewrites.len() + 1);
    if page.favorite_key.as_deref() != Some(&placement.key) {
        keys.push((page.id.clone(), Some(placement.key)));
    }
    keys.extend(
        placement
            .rewrites
            .into_iter()
            .map(|(id, key)| (id, Some(key))),
    );
    Ok(keys)
}

pub(crate) fn plan(
    state: &WorkspaceState,
    files: &PageFiles,
    command: &Command,
) -> Option<Result<Vec<Planned>, Rejection>> {
    if !matches!(
        command,
        Command::PageSetFolder { .. }
            | Command::PageSetIcon { .. }
            | Command::PageSetCover { .. }
            | Command::PageSetFavorite { .. }
            | Command::PageSetHideTasks { .. }
            | Command::TaskSetChecked { .. }
            | Command::TaskSetDue { .. }
    ) {
        return None;
    }
    Some((|| {
        let id = command.page_id().unwrap();
        let page = require_page(&state.pages, id)?;
        if matches!(command, Command::PageSetHideTasks { hide, .. } if *hide == page.hide_tasks)
            || matches!(command, Command::PageSetFavorite { favorite: true, index: None, .. } if page.favorite)
        {
            return Ok(Vec::new());
        }
        let file = require_file(files, id)?;
        parse_writable(file)?;
        Ok(match command {
            Command::PageSetFolder { folder, .. } => {
                vec![patch(file, "basaFolder", folder.then_some(true).into())]
            }
            Command::PageSetIcon { icon: value, .. } => {
                vec![patch(file, "icon", icon(value.as_deref())?.into())]
            }
            Command::PageSetCover { cover: value, .. } => {
                vec![patch(file, "cover", cover(value.as_deref())?.into())]
            }
            Command::PageSetHideTasks { hide, .. } => {
                vec![patch(file, "hideTasks", hide.then_some(true).into())]
            }
            Command::TaskSetDue {
                index,
                due,
                remind_at,
                ..
            } => {
                crate::task_due::set_due(&file.bytes, *index, due.as_deref(), remind_at.as_deref())?
                    .into_iter()
                    .map(|bytes| write(file, Change::Replace { bytes }))
                    .collect()
            }
            Command::TaskSetChecked { index, checked, .. } => {
                let next =
                    set_task_checked_in_bytes(&file.bytes, *index, *checked).map_err(|error| {
                        match error {
                            ToggleError::OutOfRange { index, len } => invalid(
                                "invalid_index",
                                format!("the page has {len} tasks and no task {index}"),
                            ),
                            ToggleError::NotLocated => {
                                invalid("unsupported_task", "the task has no source checkbox")
                            }
                            ToggleError::Unreadable => Rejection::new(
                                RejectCode::ReadOnly,
                                "read_only",
                                "the page has no editable document",
                            ),
                        }
                    })?;
                next.into_iter()
                    .map(|bytes| write(file, Change::Replace { bytes }))
                    .collect()
            }
            Command::PageSetFavorite {
                favorite, index, ..
            } => {
                let mut steps = Vec::new();
                for (target, key) in favorite_changes(&state.pages, page, *favorite, *index)? {
                    let file = if &target == id {
                        file
                    } else {
                        files
                            .get(&target)
                            .filter(|sibling| parse_writable(sibling).is_ok())
                            .ok_or_else(|| {
                                Rejection::new(
                                    RejectCode::ReadOnly,
                                    "read_only_sibling",
                                    format!(
                                        "favorite {target} is read-only and cannot be renumbered"
                                    ),
                                )
                            })?
                    };
                    steps.push(patch(file, "favorite", key.into()));
                }
                steps
            }
            _ => unreachable!(),
        })
    })())
}

pub(crate) fn reduce(
    pages: &mut Pages,
    command: &Command,
) -> Option<Result<Vec<PageId>, Rejection>> {
    if !matches!(
        command,
        Command::PageSetFolder { .. }
            | Command::PageSetIcon { .. }
            | Command::PageSetCover { .. }
            | Command::PageSetFavorite { .. }
            | Command::PageSetHideTasks { .. }
            | Command::TaskSetChecked { .. }
            | Command::TaskSetDue { .. }
    ) {
        return None;
    }
    Some((|| {
        let id = command.page_id().unwrap();
        let page = require_page(pages, id)?;
        if let Command::PageSetFavorite {
            favorite, index, ..
        } = command
        {
            if !favorite && !page.favorite && page.favorite_key.is_none() {
                return Ok(Vec::new());
            }
            return Ok(favorite_changes(pages, page, *favorite, *index)?
                .into_iter()
                .map(|(target, key)| {
                    let page = pages.get_mut(&target).unwrap();
                    page.favorite = key.is_some();
                    page.favorite_key = key;
                    target
                })
                .collect());
        }
        let page = pages.get_mut(id).unwrap();
        page.updated_at = match command {
            Command::PageSetFolder { folder, now, .. } => {
                if *folder {
                    page.extra.insert("basaFolder".into(), Value::Bool(true));
                } else {
                    page.extra.remove("basaFolder");
                }
                *now
            }
            Command::PageSetIcon {
                icon: value, now, ..
            } => {
                page.icon = icon(value.as_deref())?;
                *now
            }
            Command::PageSetCover {
                cover: value, now, ..
            } => {
                let next = cover(value.as_deref())?;
                if page.cover == next {
                    return Ok(Vec::new());
                }
                page.cover = next;
                *now
            }
            Command::PageSetHideTasks { hide, now, .. } => {
                if page.hide_tasks == *hide {
                    return Ok(Vec::new());
                }
                page.hide_tasks = *hide;
                *now
            }
            Command::TaskSetChecked { now, .. } | Command::TaskSetDue { now, .. } => *now,
            _ => unreachable!(),
        };
        Ok(vec![id.clone()])
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{PageFile, plan, reduce};
    use serde_json::{Map, json};

    fn fixture(path: &str, bytes: Option<&[u8]>) -> (WorkspaceState, PageFiles) {
        let page = PageMeta::new("p".into(), None, path.into());
        let state = WorkspaceState {
            pages: Pages::from([(page.id.clone(), page)]),
            ..Default::default()
        };
        let mut files = PageFiles::default();
        if let Some(bytes) = bytes {
            files.files.insert(
                "p".into(),
                PageFile {
                    path: path.into(),
                    revision: "caller".into(),
                    bytes: bytes.to_vec(),
                },
            );
        }
        (state, files)
    }

    #[test]
    fn cover_counts_utf16_but_icon_counts_scalars() {
        let (state, files) = fixture("P.md", Some(b""));
        for (tag, key, size, valid, error) in [
            ("page.setCover", "cover", 250, true, "invalid_cover"),
            ("page.setCover", "cover", 251, false, "invalid_cover"),
            ("page.setIcon", "icon", 16, true, "invalid_icon"),
            ("page.setIcon", "icon", 17, false, "invalid_icon"),
        ] {
            let value = "😀".repeat(size);
            let command =
                serde_json::from_value(json!({"type":tag,"id":"p","now":1,(key):value})).unwrap();
            let result = plan(&state, &files, &command);
            if valid {
                let steps = result.unwrap();
                let [Planned::Write(write)] = steps.as_slice() else {
                    panic!("{steps:?}")
                };
                assert_eq!(
                    write.change,
                    Change::FrontmatterPatch {
                        set: Map::from_iter([(key.into(), value.into())])
                    }
                );
            } else {
                assert_eq!(result.unwrap_err().reason(), Some(error));
            }
        }
    }

    #[test]
    fn hide_forecasts_folder_metadata_but_cannot_patch_a_folder() {
        let (mut state, files) = fixture("P", None);
        let hide = Command::PageSetHideTasks {
            id: "p".into(),
            hide: true,
            now: 2.0,
        };
        assert_eq!(
            plan(&state, &files, &hide).unwrap_err().reason(),
            Some("not_found")
        );
        let overlay = reduce(&state.pages, &[hide]).unwrap();
        state
            .pages
            .insert("p".into(), overlay["p"].clone().unwrap());
        assert!(state.pages["p"].hide_tasks);
        let (_, files) = fixture("P.md", Some(b"---\nhideTasks: true\n---\n"));
        let show = Command::PageSetHideTasks {
            id: "p".into(),
            hide: false,
            now: 3.0,
        };
        let steps = plan(&state, &files, &show).unwrap();
        let [Planned::Write(write)] = steps.as_slice() else {
            panic!("{steps:?}")
        };
        assert_eq!(
            write.change,
            Change::FrontmatterPatch {
                set: Map::from_iter([("hideTasks".into(), Value::Null)])
            }
        );
        assert!(
            !reduce(&state.pages, &[show]).unwrap()["p"]
                .as_ref()
                .unwrap()
                .hide_tasks
        );
    }

    #[test]
    fn checked_noop_and_unlocatable_checkbox_are_distinct() {
        let (state, files) = fixture("P.md", Some(b"* [X] already checked\r\n"));
        let checked = Command::TaskSetChecked {
            page_id: "p".into(),
            index: 0,
            checked: true,
            now: 42.0,
        };
        assert!(plan(&state, &files, &checked).unwrap().is_empty());
        assert_eq!(
            reduce(&state.pages, std::slice::from_ref(&checked)).unwrap()["p"]
                .as_ref()
                .unwrap()
                .updated_at,
            42.0
        );
        let (state, files) = fixture("P.md", Some("* [ ]\u{a0}task\n".as_bytes()));
        assert_eq!(
            plan(&state, &files, &checked).unwrap_err().reason(),
            Some("unsupported_task")
        );
    }
}
