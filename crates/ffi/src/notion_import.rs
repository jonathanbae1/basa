//! Publish a new vault only after the shared Notion importer has finished writing it.

use crate::{VaultError, convert::now_ms};
use basa_core::report::Report;
use basa_vault::import_apply::{
    Export, ExportError, apply_plan, plan_notion_import, read_notion_export,
};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// Import a Markdown & CSV ZIP or its unpacked folder into an absent vault path.
/// Returns conversion notes; any skipped content or write error prevents publication.
#[uniffi::export]
pub fn import_notion_vault(source: String, target: String) -> Result<Vec<String>, VaultError> {
    let target = Path::new(&target);
    match fs::symlink_metadata(target) {
        Ok(_) => return Err(occupied(target)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(path_error(target, &error)),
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
    let applied = in_staged_vault(target, |root| {
        apply_plan(root, &plan).map_err(|error| refused(error.to_string()))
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
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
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
