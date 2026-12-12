//! Publish a new vault only after the shared Notion importer has finished writing it.

use crate::{VaultError, convert::now_ms};
use basa_core::report::Report;
use basa_vault::import_apply::{
    Export, ExportError, apply_plan_to_staging, plan_notion_import, read_notion_export,
};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Import a Markdown & CSV ZIP or its unpacked folder into an absent vault path.
/// Returns conversion notes; any skipped content or write error prevents publication.
#[uniffi::export]
pub fn import_notion_vault(
    source: String,
    target: String,
    active_vault: Option<String>,
) -> Result<Vec<String>, VaultError> {
    let target = resolve_target(Path::new(&target), active_vault.as_deref().map(Path::new))?;
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err(occupied(&target)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(path_error(&target, &error)),
    }
    let source = Path::new(&source);
    let Export {
        entries,
        mut skipped,
    } = read_notion_export(source).map_err(|error| match error {
        ExportError::Io { path, source } => path_error(&path, &source),
        other => VaultError::InvalidArgument {
            name: "export".into(),
            message: format!("{} {other}", source.display()),
        },
    })?;
    let mut plan = plan_notion_import(&entries, now_ms(), None)
        .map_err(|error| refused(format!("Could not make page IDs: {error}")))?;
    drop(entries);
    skipped.append(&mut plan.reports);
    if let Some(first) = skipped.iter().find_map(omission) {
        return Err(refused(format!(
            "The export could not be imported in full: {first}. No vault was created."
        )));
    }
    if plan.pages.is_empty() {
        return Err(refused(
            "The export has no importable pages. No vault was created.",
        ));
    }
    let applied = in_staged_vault(&target, |root| {
        apply_plan_to_staging(root, &plan).map_err(|error| refused(error.to_string()))
    })?;
    skipped.extend(applied.reports);
    Ok(skipped.into_iter().filter_map(conversion_note).collect())
}

fn omission(report: &Report) -> Option<String> {
    match report {
        Report::NotImported { entry, cause } | Report::ScanSkipped { path: entry, cause } => {
            Some(format!("{entry}: {cause}"))
        }
        Report::InputTooLarge { source, limit, .. } => Some(format!(
            "{source} exceeds the import limit of {limit} bytes"
        )),
        Report::ReadOnly { path, .. } => Some(format!("{path} cannot be converted")),
        _ => None,
    }
}

fn conversion_note(report: Report) -> Option<String> {
    match report {
        Report::ValueKeptAsText { page, property, .. } => {
            Some(format!("{page}: {property} was kept as text."))
        }
        Report::Other { message, .. } => Some(message),
        _ => None,
    }
}

fn resolve_target(target: &Path, active_vault: Option<&Path>) -> Result<PathBuf, VaultError> {
    let invalid_name = || refused("Choose a location and a name for the new vault.");
    let name = target.file_name().ok_or_else(invalid_name)?;
    let parent = target
        .parent()
        .filter(|_| target.is_absolute())
        .ok_or_else(invalid_name)?;
    let resolved = fs::canonicalize(parent).map_err(|error| path_error(parent, &error))?;
    if let Some(active_vault) = active_vault {
        let active =
            fs::metadata(active_vault).map_err(|error| path_error(active_vault, &error))?;
        // Identity works even when the filesystem admits different spellings of the same folder.
        for path in resolved.ancestors() {
            let ancestor = fs::metadata(path).map_err(|error| path_error(path, &error))?;
            if (active.dev(), active.ino()) == (ancestor.dev(), ancestor.ino()) {
                return Err(refused("Choose a location outside the open vault."));
            }
        }
    }
    Ok(resolved.join(name))
}

fn in_staged_vault<T>(
    target: &Path,
    write: impl FnOnce(&Path) -> Result<T, VaultError>,
) -> Result<T, VaultError> {
    let parent = target
        .parent()
        .filter(|p| target.is_absolute() && !p.as_os_str().is_empty())
        .ok_or_else(|| refused("Choose a location and a name for the new vault."))?;
    let stage = tempfile::Builder::new()
        .prefix(".basa-notion-import-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
        .map_err(|error| path_error(parent, &error))?;
    let result = write(stage.path()).and_then(|value| {
        publish(stage.path(), target)?;
        Ok(value)
    });
    match result {
        Ok(value) => {
            // The directory has moved; do not let TempDir remove anything at the old name.
            let _ = stage.keep();
            Ok(value)
        }
        Err(error) => {
            let path = stage.path().to_path_buf();
            stage.close().map_err(|cleanup| {
                refused(format!(
                    "{error}. The temporary folder {} could not be removed: {cleanup}",
                    path.display()
                ))
            })?;
            Err(error)
        }
    }
}

fn publish(stage: &Path, target: &Path) -> Result<(), VaultError> {
    let from =
        CString::new(stage.as_os_str().as_bytes()).map_err(|error| refused(error.to_string()))?;
    let to =
        CString::new(target.as_os_str().as_bytes()).map_err(|error| refused(error.to_string()))?;
    // SAFETY: both paths are live, NUL-terminated strings. Exclusive rename never replaces an
    // occupied destination, even if its name became occupied while the import was writing.
    #[cfg(target_vendor = "apple")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::AlreadyExists {
        Err(occupied(target))
    } else {
        Err(path_error(target, &error))
    }
}

fn occupied(target: &Path) -> VaultError {
    refused(format!(
        "{} already exists. Choose a new vault name.",
        target.display()
    ))
}

fn refused(message: impl Into<String>) -> VaultError {
    VaultError::WriteRefused {
        message: message.into(),
    }
}

fn path_error(path: &Path, error: &io::Error) -> VaultError {
    VaultError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VaultHandle;
    use basa_core::{importer::plan::ImportPlan, model::PageMeta};
    use std::os::unix::fs::symlink;

    #[test]
    fn notion_import_publishes_only_complete_new_vaults() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let archive = root.join("Export.zip");
        fs::write(
            &archive,
            include_bytes!("../../../spec/fixtures/vaults/notion-db/input.zip"),
        )
        .unwrap();
        let import = |source: &Path, target: &Path| {
            import_notion_vault(
                source.to_str().unwrap().into(),
                target.to_str().unwrap().into(),
                None,
            )
        };
        let target = root.join("Imported");
        import(&archive, &target).unwrap();
        let vault = VaultHandle::open_in(
            target.to_str().unwrap().into(),
            root.join("state").to_str().unwrap().into(),
        )
        .unwrap();
        let tree = vault.page_tree();
        let child = tree.iter().find(|node| node.title == "하위 문서").unwrap();
        assert_eq!(child.path, "Projects/Tracker/Row 1/하위 문서.md");
        let before = fs::read(target.join(&child.path)).unwrap();
        assert!(import(&archive, &target).is_err());
        assert_eq!(fs::read(target.join(&child.path)).unwrap(), before);

        let alias = root.join("Alias");
        symlink(target.join("Projects"), &alias).unwrap();
        let nested = alias.join("Nested");
        let error = import_notion_vault(
            archive.to_str().unwrap().into(),
            nested.to_str().unwrap().into(),
            Some(target.to_str().unwrap().into()),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("outside the open vault"), "{error}");
        assert!(!nested.exists());

        let spelling = root.join("Spelling Check");
        fs::create_dir(&spelling).unwrap();
        let names = ["Café.md", "Cafe\u{301}.md"];
        fs::write(spelling.join(names[0]), b"").unwrap();
        let aliases_on_volume = spelling.join(names[1]).exists();
        let plan = ImportPlan {
            pages: names
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    let mut page = PageMeta::new(format!("TestPage{i}"), None, name.into());
                    // Reflect a planned import: otherwise both empty files serialize
                    // with only `title: Untitled`, even on a byte-sensitive volume.
                    page.id_stored = true;
                    page
                })
                .collect(),
            ..ImportPlan::default()
        };
        let normalized = root.join("Normalized");
        let result = in_staged_vault(&normalized, |root| {
            apply_plan_to_staging(root, &plan).map_err(|error| refused(error.to_string()))
        });
        if aliases_on_volume {
            assert!(result.unwrap_err().to_string().contains(names[1]));
            assert!(!normalized.exists());
        } else {
            result.unwrap();
            assert_ne!(
                fs::read(normalized.join(names[0])).unwrap(),
                fs::read(normalized.join(names[1])).unwrap(),
            );
        }

        let broken = root.join("Broken Export");
        fs::create_dir(&broken).unwrap();
        fs::write(broken.join("Readable.md"), "# Readable").unwrap();
        fs::write(broken.join("Unreadable.md"), [0xff]).unwrap();
        let absent = root.join("Not Published");
        let error = import(&broken, &absent).unwrap_err().to_string();
        assert!(error.contains("Unreadable.md"), "{error}");
        assert!(!absent.exists());

        // Simulate a late target collision after there is already content in staging.
        let error = in_staged_vault(&absent, |staging| {
            fs::write(staging.join("Part.md"), "# Staged").unwrap();
            fs::create_dir(&absent).unwrap();
            Ok(())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("already exists"), "{error}");
        assert!(fs::read_dir(absent).unwrap().next().is_none());
        assert!(!fs::read_dir(root).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".basa-notion-import-")
        }));
    }
}
