//! Ordered editor command batches and sidebar reorder.

use std::collections::BTreeMap;
use std::sync::Arc;

use basa_core::commands::{self, Command, PageFile, PageFiles, Planned};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::IndexResolver;
use basa_core::markdown::Resolver;
use basa_core::ops::{Change, OnConflict, Outcome, Snapshot, WriteRequest};
use basa_vault::duplicate::{CopyParent, CopyTarget};
use basa_vault::session::PageRef;
use serde_json::{Value, json};

use crate::edit::folder_page_file;
use crate::{FfiChangeOrigin, Shared, VaultError, lock, repeat, trash, tree_ops};

/// `page.setFolder(true)` on a page that is only a directory: writes the marker file beside the
/// directory with the page's id, its order key when it has one, and `basaFolder: true`, so that a
/// vault on another device reads the same page as a folder. It is a creation write (`base: None`):
/// the vault refuses it when a file is there already, however the index came to miss it.
fn create_folder_marker(
    vault: &mut basa_vault::session::Vault,
    page_id: &str,
) -> Result<(String, Option<String>, bool), String> {
    let meta = vault
        .index()
        .state
        .pages
        .get(page_id)
        .ok_or_else(|| "page not found".to_owned())?;
    let path = folder_page_file(&meta.path);
    let mut set = serde_json::Map::new();
    set.insert("id".into(), json!(page_id));
    if let Some(key) = &meta.order_key {
        set.insert("order".into(), json!(key));
    }
    set.insert("basaFolder".into(), Value::Bool(true));
    let outcome = vault.write(WriteRequest {
        path,
        base: None,
        change: Change::Replace {
            bytes: patch_frontmatter(b"", &set).bytes,
        },
        writer: "app".into(),
        resolves: Vec::new(),
        snapshot: Snapshot::IfDue,
        on_conflict: OnConflict::default(),
        tag: None,
        conflict_name: None,
    });
    if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
        return Err(outcome
            .message
            .unwrap_or_else(|| format!("write {:?}", outcome.outcome)));
    }
    Ok((outcome.path, outcome.revision, outcome.noop))
}

pub(crate) fn execute(shared: &Arc<Shared>, request_json: String) -> String {
    let parsed: Result<Value, _> = serde_json::from_str(&request_json);
    let request = match parsed {
        Ok(value) => value,
        Err(error) => return json!({"type":"commandResult", "commandId":"", "ok":false, "failedIndex":0, "error":error.to_string(), "revisions":{}, "writePaths":[]}).to_string(),
    };
    let id = request
        .get("commandId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut revisions = BTreeMap::<String, String>::new();
    let mut write_paths = Vec::<String>::new();
    // Ids a trash operation changed or removed beyond the pages whose revision it reports.
    let mut changed_ids = Vec::<String>::new();
    let mut removed_ids = Vec::<String>::new();
    let mut failure: Option<(usize, String)> = None;
    // What `templates.runDue` did (`repeat.rs`); `null` for a batch without it.
    let mut repeat_report: Option<Value> = None;
    let commands = request.get("commands").and_then(Value::as_array);
    let bases = request.get("bases").and_then(Value::as_object);
    let valid = request.get("type").and_then(Value::as_str) == Some("execute") && !id.is_empty();
    if let (true, Some(commands), Some(bases)) = (valid, commands, bases) {
        let mut vault = lock(&shared.vault);
        for (index, value) in commands.iter().enumerate() {
            let result = (|| -> Result<(), String> {
                let command: Command =
                    serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                let page_id = command.page_id().cloned().unwrap_or_default();
                // A page absent from `bases` uses its file's current revision: the host's own
                // commands (sidebar, menus) carry no mirror revision (spec/BRIDGE.md).
                if matches!(command, Command::TaskSetDue { .. })
                    && !revisions.contains_key(&page_id)
                    && !matches!(bases.get(&page_id), Some(Value::String(_)))
                {
                    return Err("task.setDue requires a page revision".into());
                }
                let base = match revisions.get(&page_id) {
                    Some(revision) => Some(revision.clone()),
                    None => match bases.get(&page_id) {
                        Some(Value::Null) => None,
                        Some(Value::String(revision)) => Some(revision.clone()),
                        None => vault
                            .index()
                            .state
                            .pages
                            .get(&page_id)
                            .filter(|_| !vault.index().folder_only.contains(&page_id))
                            .and_then(|_| vault.read_page(&PageRef::Id(page_id.clone())).ok())
                            .map(|read| read.revision),
                        _ => return Err(format!("invalid base revision for {page_id}")),
                    },
                };
                if let Command::PageReorder { new_index, .. } = &command {
                    let outcome = vault.reorder(&page_id, *new_index, "app");
                    let mut paths: Vec<_> = outcome
                        .revisions
                        .keys()
                        .filter_map(|id| {
                            vault
                                .index()
                                .state
                                .pages
                                .get(id)
                                .map(|page| page.path.clone())
                        })
                        .collect();
                    paths.sort();
                    write_paths.extend(paths);
                    revisions.extend(outcome.revisions);
                    if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
                        return Err(outcome.message.unwrap_or_else(|| "reorder refused".into()));
                    }
                    return Ok(());
                }
                if matches!(command, Command::PageSetFolder { folder: true, .. })
                    && vault.index().folder_only.contains(&page_id)
                {
                    let (path, revision, noop) = create_folder_marker(&mut vault, &page_id)?;
                    if !noop {
                        write_paths.push(path);
                    }
                    if let Some(revision) = revision {
                        revisions.insert(page_id, revision);
                    }
                    return Ok(());
                }
                let mut files = PageFiles::default();
                // The templates that repeat: their files are what `repeat-last` is written on.
                if matches!(command, Command::TemplatesRunDue { .. }) {
                    let state = &vault.index().state;
                    let due: Vec<String> = basa_core::templates::list_templates(state)
                        .into_iter()
                        .filter(|template| {
                            basa_core::recurring::recurrence_of(state, template).is_some()
                                && !vault.index().folder_only.contains(&template.id)
                        })
                        .map(|template| template.id.clone())
                        .collect();
                    for template in due {
                        if let Ok(read) = vault.read_page(&PageRef::Id(template.clone())) {
                            files.files.insert(
                                template,
                                PageFile {
                                    path: read.path,
                                    revision: read.revision,
                                    bytes: read.bytes,
                                },
                            );
                        }
                    }
                }
                if vault.index().state.pages.contains_key(&page_id)
                    && !vault.index().folder_only.contains(&page_id)
                {
                    let read = vault
                        .read_page(&PageRef::Id(page_id.clone()))
                        .map_err(|e| e.to_string())?;
                    if matches!(
                        command,
                        Command::TaskSetDue { .. } | Command::TaskSetChecked { .. }
                    ) && base.as_ref() != Some(&read.revision)
                    {
                        return Err("stale task revision; refresh the page".into());
                    }
                    if matches!(command, Command::PageRename { .. })
                        && base.as_ref() != Some(&read.revision)
                    {
                        return Err("stale base revision for rename".into());
                    }
                    files.files.insert(
                        page_id.clone(),
                        PageFile {
                            path: read.path,
                            revision: base.clone().unwrap_or_default(),
                            bytes: read.bytes,
                        },
                    );
                }
                // A star may rebalance the other favorites' keys: their files and current
                // revisions are what those writes are built on (FORMAT FAV-3).
                if matches!(command, Command::PageSetFavorite { favorite: true, .. }) {
                    let others: Vec<String> =
                        basa_core::favorites::favorites(&vault.index().state.pages)
                            .into_iter()
                            .map(|p| p.id.clone())
                            .filter(|other| *other != page_id)
                            .collect();
                    for other in others {
                        if vault.index().folder_only.contains(&other) {
                            continue;
                        }
                        if let Ok(read) = vault.read_page(&PageRef::Id(other.clone())) {
                            files.files.insert(
                                other,
                                PageFile {
                                    path: read.path,
                                    revision: read.revision,
                                    bytes: read.bytes,
                                },
                            );
                        }
                    }
                }
                if let Command::PageLinkMention {
                    page_id, target_id, ..
                } = &command
                {
                    // The link is written as the target's title: it must reach the target from the source's
                    // folder, which the core cannot tell without the vault's link index.
                    let index = vault.index();
                    let reaches = index
                        .state
                        .pages
                        .get(page_id)
                        .zip(index.state.pages.get(target_id))
                        .is_some_and(|(source, target)| {
                            let dir = basa_core::vault_paths::dirname(&source.path);
                            IndexResolver::new(index, dir).resolve_page(target.display_title())
                                == Some(target_id.clone())
                        });
                    if !reaches {
                        return Err("the title does not name the page alone".into());
                    }
                }
                let planned = commands::plan(&vault.index().state, &files, &command)
                    .map_err(|e| e.message)?;
                for step in planned {
                    match step {
                        Planned::Write(mut write) => {
                            // The addressed page's write carries the batch's base; a write the plan
                            // made on another page (a favorite's rebalance) keeps its own.
                            let own = files
                                .files
                                .get(&page_id)
                                .is_none_or(|file| file.path == write.path);
                            let target = if own {
                                page_id.clone()
                            } else {
                                vault
                                    .index()
                                    .state
                                    .pages
                                    .iter()
                                    .find(|(_, page)| page.path == write.path)
                                    .map_or_else(|| page_id.clone(), |(id, _)| id.clone())
                            };
                            if own {
                                write.base.clone_from(&base);
                            }
                            if matches!(
                                command,
                                Command::TaskSetDue { .. } | Command::TaskSetChecked { .. }
                            ) {
                                write.on_conflict = basa_core::ops::OnConflict::Reject;
                            }
                            if matches!(write.change, basa_core::ops::Change::Trash) {
                                // The subpages go to the trash with the page: their paths change.
                                changed_ids.extend(
                                    basa_core::tree::descendants_of(
                                        &vault.index().state.pages,
                                        &page_id,
                                    )
                                    .into_iter()
                                    .map(|page| page.id.clone()),
                                );
                            }
                            let outcome = vault.write(write);
                            if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
                                return Err(outcome
                                    .message
                                    .unwrap_or_else(|| format!("write {:?}", outcome.outcome)));
                            }
                            if !outcome.noop {
                                write_paths.push(outcome.path);
                            }
                            if let Some(revision) = outcome.revision {
                                revisions.insert(target, revision);
                            }
                        }
                        Planned::Rename { id, title, .. } => {
                            let outcome = vault.rename_page(&id, &title, "app");
                            if outcome.revisions.contains_key(&id) {
                                write_paths.push(outcome.path.clone());
                            }
                            write_paths.extend(
                                outcome
                                    .retargeted
                                    .iter()
                                    .filter(|write| {
                                        matches!(write.outcome, Outcome::Applied | Outcome::Merged)
                                            && !write.noop
                                    })
                                    .map(|write| write.path.clone()),
                            );
                            revisions.extend(outcome.revisions);
                            if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
                                return Err(outcome
                                    .message
                                    .unwrap_or_else(|| format!("rename {:?}", outcome.outcome)));
                            }
                        }
                        Planned::TrashFolder { id } => {
                            let outcome = vault.trash_folder_page(&id, "app");
                            trash::settle(
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                                &mut removed_ids,
                            )?;
                        }
                        Planned::Restore { id } => {
                            let outcome = vault.restore_page(&id, "app");
                            trash::settle(
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                                &mut removed_ids,
                            )?;
                        }
                        Planned::DeleteForever { id } => {
                            let outcome = vault.delete_page_forever(&id, "app");
                            trash::settle(
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                                &mut removed_ids,
                            )?;
                        }
                        Planned::EmptyTrash => {
                            let outcome = vault.empty_trash("app");
                            trash::settle(
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                                &mut removed_ids,
                            )?;
                        }
                        Planned::Move {
                            id,
                            parent_id,
                            index,
                        } => {
                            let outcome = vault.move_page(&id, parent_id.as_ref(), index, "app");
                            tree_ops::settle(
                                &vault,
                                &id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::Duplicate { id, new_id } => {
                            let outcome = vault.duplicate_page(&id, &new_id, "app");
                            tree_ops::settle(
                                &vault,
                                &new_id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::CreateFromTemplate {
                            template_id,
                            new_id,
                            parent_id,
                            title,
                            values,
                        } => {
                            let target = CopyTarget::Into {
                                parent: parent_id.map_or(CopyParent::Top, CopyParent::Page),
                                title,
                                fill: Some(values),
                                // the copy is a page, not a template
                                keys: serde_json::Map::from_iter([(
                                    "templateFor".to_owned(),
                                    Value::Null,
                                )]),
                            };
                            let outcome = vault.copy_page(&template_id, &new_id, &target, "app");
                            tree_ops::settle(
                                &vault,
                                &new_id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::SaveAsTemplate {
                            id,
                            new_id,
                            title,
                            template_for,
                        } => {
                            let target = CopyTarget::Into {
                                parent: CopyParent::Templates,
                                title,
                                fill: None,
                                keys: serde_json::Map::from_iter([(
                                    "templateFor".to_owned(),
                                    template_for.map_or(Value::Null, Value::String),
                                )]),
                            };
                            let outcome = vault.copy_page(&id, &new_id, &target, "app");
                            tree_ops::settle(
                                &vault,
                                &new_id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::CreateTemplate {
                            new_id,
                            title,
                            template_for,
                        } => {
                            let outcome =
                                vault.create_template(&new_id, &title, &template_for, "app");
                            tree_ops::settle(
                                &vault,
                                &new_id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::CreateFromFolder {
                            new_id,
                            parent_id,
                            title,
                            values,
                            starter,
                        } => {
                            let outcome = vault.create_from_folder(
                                &new_id,
                                parent_id.as_ref(),
                                &title,
                                &values,
                                &starter,
                                "app",
                            );
                            tree_ops::settle(
                                &vault,
                                &new_id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::ApplyTemplate {
                            id,
                            template_id,
                            title,
                            values,
                        } => {
                            let target = CopyTarget::Onto {
                                title,
                                fill: Some(values),
                                // the page is a page, not a template
                                keys: serde_json::Map::from_iter([(
                                    "templateFor".to_owned(),
                                    Value::Null,
                                )]),
                            };
                            let outcome = vault.copy_page(&template_id, &id, &target, "app");
                            tree_ops::settle(
                                &vault,
                                &id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::ApplyFromFolder {
                            id,
                            title,
                            values,
                            starter,
                        } => {
                            let outcome =
                                vault.apply_from_folder(&id, &title, &values, &starter, "app");
                            tree_ops::settle(
                                &vault,
                                &id,
                                outcome,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            )?;
                        }
                        Planned::RunDue(plan) => {
                            let report = repeat::run(
                                &mut vault,
                                *plan,
                                &mut write_paths,
                                &mut revisions,
                                &mut changed_ids,
                            );
                            repeat_report = Some(report.json);
                            if let Some(error) = report.failure {
                                return Err(error);
                            }
                        }
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                failure = Some((index, error));
                break;
            }
        }
        if !revisions.is_empty() || !changed_ids.is_empty() || !removed_ids.is_empty() {
            let mut changed: Vec<String> = revisions.keys().cloned().chain(changed_ids).collect();
            changed.sort();
            changed.dedup();
            changed.retain(|id| !removed_ids.contains(id));
            shared.publish(
                &vault,
                changed,
                removed_ids,
                Vec::new(),
                FfiChangeOrigin::Coordinated,
            );
        }
    } else {
        failure = Some((0, "invalid execute request".into()));
    }
    let mut result = match failure {
        Some((index, error)) => {
            json!({"type":"commandResult", "commandId":id, "ok":false, "failedIndex":index, "error":error, "revisions":revisions, "writePaths":write_paths})
        }
        None => {
            json!({"type":"commandResult", "commandId":id, "ok":true, "revisions":revisions, "writePaths":write_paths})
        }
    };
    if let (Some(report), Some(object)) = (repeat_report, result.as_object_mut()) {
        object.insert("repeat".to_owned(), report);
    }
    result.to_string()
}

pub(crate) fn reorder(
    shared: &Arc<Shared>,
    page_id: String,
    new_index: u32,
) -> Result<String, VaultError> {
    let mut vault = lock(&shared.vault);
    let outcome = vault.reorder(&page_id, new_index as usize, "app");
    if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
        return Err(VaultError::WriteRefused {
            message: outcome
                .message
                .unwrap_or_else(|| format!("reorder {:?}", outcome.outcome)),
        });
    }
    if !outcome.revisions.is_empty() {
        shared.publish(
            &vault,
            outcome.revisions.keys().cloned().collect(),
            vec![],
            vec![],
            FfiChangeOrigin::Coordinated,
        );
    }
    Ok(json!({"revisions":outcome.revisions}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VaultHandle;
    use basa_vault::session::OpenOptions;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }

    fn fixture() -> (Arc<VaultHandle>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-x2-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let vault = root.join("vault");
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/vaults/m4-db/input"),
            &vault,
        );
        let handle = VaultHandle::open_with(
            vault.to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        (handle, root)
    }

    fn revision(handle: &VaultHandle, id: &str) -> String {
        lock(&handle.shared.vault)
            .read_page(&PageRef::Id(id.into()))
            .unwrap()
            .revision
    }

    fn run(handle: &VaultHandle, commands: Value, bases: Value) -> Value {
        serde_json::from_str(&execute(
            &handle.shared,
            json!({"type":"execute","commandId":"test","commands":commands,"bases":bases})
                .to_string(),
        ))
        .unwrap()
    }

    #[test]
    fn property_patch_preserves_other_lines() {
        let (handle, root) = fixture();
        let path = root.join("vault/Opportunities/Fictional Company 01.md");
        let before = fs::read_to_string(&path).unwrap();
        let result = run(
            &handle,
            json!([{"type":"page.setProperties","id":"m4-opportunity-01","values":{"company":"Changed"},"now":0}]),
            json!({"m4-opportunity-01":revision(&handle,"m4-opportunity-01")}),
        );
        assert_eq!(result["ok"], true, "{result}");
        let after = fs::read_to_string(path).unwrap();
        assert_eq!(
            after,
            before.replace(
                "\"Company\": \"Fictional Company 01\"",
                "\"Company\": \"Changed\""
            )
        );
        assert!(result["revisions"]["m4-opportunity-01"].is_string());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refused_second_command_keeps_first() {
        let (handle, root) = fixture();
        let result = run(
            &handle,
            json!([
                {"type":"page.setProperties","id":"m4-opportunity-01","values":{"company":"Changed"},"now":0},
                {"type":"page.setFields","id":"m4-opportunity-01","extra":{"order":"bad"},"now":0}
            ]),
            json!({"m4-opportunity-01":revision(&handle,"m4-opportunity-01")}),
        );
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["failedIndex"], 1);
        assert!(result["revisions"]["m4-opportunity-01"].is_string());
        assert_eq!(
            result["writePaths"],
            json!(["Opportunities/Fictional Company 01.md"])
        );
        assert!(
            fs::read_to_string(root.join("vault/Opportunities/Fictional Company 01.md"))
                .unwrap()
                .contains("Changed")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn option_creation_precedes_row_assignment() {
        let (handle, root) = fixture();
        let database = lock(&handle.shared.vault).index().state.pages["m4-opportunities"]
            .database
            .clone()
            .unwrap();
        let mut database = serde_json::to_value(database).unwrap();
        let properties = database["properties"].as_array_mut().unwrap();
        let status = properties.iter_mut().find(|p| p["id"] == "status").unwrap();
        status["options"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"status-new","name":"New option","color":"blue"}));
        let result = run(
            &handle,
            json!([
                {"type":"database.set","id":"m4-opportunities","database":database,"now":0},
                {"type":"page.setProperties","id":"m4-opportunity-01","values":{"status":"status-new"},"now":0}
            ]),
            json!({"m4-opportunities":revision(&handle,"m4-opportunities"),"m4-opportunity-01":revision(&handle,"m4-opportunity-01")}),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            result["writePaths"],
            json!(["Opportunities.md", "Opportunities/Fictional Company 01.md"])
        );
        assert!(
            fs::read_to_string(root.join("vault/Opportunities/Fictional Company 01.md"))
                .unwrap()
                .contains("New option")
        );
        fs::remove_dir_all(root).unwrap();
    }
    /// What the editor mirror shows for a page: the snapshot a property undo step restores.
    fn snapshot(handle: &VaultHandle, id: &str) -> (Value, Value, Value) {
        let vault = lock(&handle.shared.vault);
        let page = &vault.index().state.pages[id];
        (
            serde_json::to_value(&page.database).unwrap(),
            serde_json::to_value(&page.properties).unwrap(),
            serde_json::to_value(&page.extra).unwrap(),
        )
    }

    /// The `database:` definition a database page's front matter carries, wherever its bytes put it.
    fn database_of_bytes(bytes: &[u8]) -> Value {
        let read = basa_core::page_file::read_page_text(std::str::from_utf8(bytes).unwrap());
        serde_json::to_value(read.database).unwrap()
    }

    fn database_of(path: &Path) -> Value {
        database_of_bytes(&fs::read(path).unwrap())
    }

    fn option_batch(handle: &VaultHandle) -> Value {
        let mut database = snapshot(handle, "m4-opportunities").0;
        let status = database["properties"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|p| p["id"] == "status")
            .unwrap();
        status["options"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"m4-new-option","name":"M4 New Option","color":"gray"}));
        json!([
            {"type":"database.set","id":"m4-opportunities","database":database,"now":1},
            {"type":"page.setProperties","id":"m4-opportunity-01","values":{"status":"m4-new-option"},"now":1}
        ])
    }

    /// The batch `stepProperties` sends: the database definition and `page.setFields` for each page it snapshotted.
    fn undo_batch(before_db: &(Value, Value, Value), before_row: &(Value, Value, Value)) -> Value {
        json!([
            {"type":"database.set","id":"m4-opportunities","database":before_db.0,"now":2},
            {"type":"page.setFields","id":"m4-opportunities","properties":before_db.1,"extra":before_db.2,"now":2},
            {"type":"page.setFields","id":"m4-opportunity-01","properties":before_row.1,"extra":before_row.2,"now":2}
        ])
    }

    #[test]
    fn undo_batch_restores_database_definition_and_row_bytes() {
        let (handle, root) = fixture();
        let db_path = root.join("vault/Opportunities.md");
        let row_path = root.join("vault/Opportunities/Fictional Company 01.md");
        let (old_db, old_row) = (fs::read(&db_path).unwrap(), fs::read(&row_path).unwrap());
        let before_db = snapshot(&handle, "m4-opportunities");
        let before_row = snapshot(&handle, "m4-opportunity-01");
        let applied = run(
            &handle,
            option_batch(&handle),
            json!({"m4-opportunities":revision(&handle,"m4-opportunities"),"m4-opportunity-01":revision(&handle,"m4-opportunity-01")}),
        );
        assert_eq!(applied["ok"], true, "{applied}");
        assert_ne!(fs::read(&db_path).unwrap(), old_db);
        let undone = run(
            &handle,
            undo_batch(&before_db, &before_row),
            json!({"m4-opportunities":applied["revisions"]["m4-opportunities"],"m4-opportunity-01":applied["revisions"]["m4-opportunity-01"]}),
        );
        assert_eq!(undone["ok"], true, "{undone}");
        assert_eq!(fs::read(&row_path).unwrap(), old_row, "row bytes");
        assert_eq!(
            database_of(&db_path),
            database_of_bytes(&old_db),
            "database definition"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn created_row_renames_through_execute_and_retargets_links() {
        let (handle, root) = fixture();
        let links = root.join("vault/Links.md");
        let original = "---\nid: m4-links\n---\n\nBefore.\n\n[[M4 New Row]]\n\nAfter.\n";
        fs::write(&links, original).unwrap();
        drop(handle);
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        let created = run(
            &handle,
            json!([{"type":"page.create","id":"m4-created-row","parentId":"m4-opportunities","title":"M4 New Row","properties":{},"now":0}]),
            json!({"m4-created-row":null}),
        );
        assert_eq!(created["ok"], true, "{created}");
        assert_eq!(
            created["writePaths"],
            json!(["Opportunities/M4 New Row.md"])
        );
        let renamed = run(
            &handle,
            json!([{"type":"page.rename","id":"m4-created-row","title":"M4 Renamed Row","now":1}]),
            json!({"m4-created-row":created["revisions"]["m4-created-row"]}),
        );
        assert_eq!(renamed["ok"], true, "{renamed}");
        assert!(root.join("vault/Opportunities/M4 Renamed Row.md").is_file());
        assert!(!root.join("vault/Opportunities/M4 New Row.md").exists());
        assert_eq!(
            fs::read_to_string(&links).unwrap(),
            original.replace("[[M4 New Row]]", "[[M4 Renamed Row]]")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
