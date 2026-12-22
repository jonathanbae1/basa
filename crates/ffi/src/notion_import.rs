//! Publish a new vault only after the shared Notion importer has finished writing it.

use crate::{VaultError, convert::now_ms};
use basa_core::report::Report;
use basa_vault::import_apply::{
    Export, ExportError, apply_plan_to_staging, plan_notion_import, read_notion_export,
};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use windows::{directory_id, publish};

/// Import a Markdown & CSV ZIP or its unpacked folder into an absent vault path.
/// Returns conversion notes; any skipped content or write error prevents publication.
#[uniffi::export]
pub fn import_notion_vault(
    source: String,
    target: String,
    active_vault: Option<String>,
) -> Result<Vec<String>, VaultError> {
    let target = resolve_target(Path::new(&target))?;
    let parent = target.parent().unwrap();
    #[cfg(windows)]
    let _parent = windows::pin_directory(parent, 0)?;
    if let Some(active) = active_vault.as_deref() {
        // Compare directory identities, not spellings: both paths can have aliases.
        let active = directory_id(Path::new(active))?;
        for ancestor in parent.ancestors() {
            if directory_id(ancestor)? == active {
                return Err(refused("Choose a location outside the open workspace."));
            }
        }
    }
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err(occupied(&target)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(path_error(&target, &error)),
    }
    let source = Path::new(&source);
    // The shared folder walk rejects links among the children. Check the selected
    // root too: on Windows symlink_metadata includes junctions as name surrogates.
    #[cfg(windows)]
    if fs::symlink_metadata(source)
        .map_err(|error| path_error(source, &error))?
        .is_symlink()
    {
        return Err(refused("Choose the original export, not a link to it."));
    }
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
            "The export could not be imported in full: {first}. No workspace was created."
        )));
    }
    if plan.pages.is_empty() {
        return Err(refused(
            "The export has no importable pages. No workspace was created.",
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

#[cfg(unix)]
fn directory_id(path: &Path) -> Result<(u64, u64), VaultError> {
    let meta = fs::metadata(path).map_err(|error| path_error(path, &error))?;
    Ok((meta.dev(), meta.ino()))
}

fn resolve_target(target: &Path) -> Result<PathBuf, VaultError> {
    let invalid_name = || refused("Choose a location and a name for the new workspace.");
    let name = target.file_name().ok_or_else(invalid_name)?;
    #[cfg(windows)]
    if !name.to_str().is_some_and(windows::valid_name) {
        return Err(invalid_name());
    }
    let parent = target
        .parent()
        .filter(|_| target.is_absolute())
        .ok_or_else(invalid_name)?;
    let resolved = fs::canonicalize(parent).map_err(|error| path_error(parent, &error))?;
    Ok(resolved.join(name))
}

fn in_staged_vault<T>(
    target: &Path,
    write: impl FnOnce(&Path) -> Result<T, VaultError>,
) -> Result<T, VaultError> {
    let parent = target
        .parent()
        .filter(|p| target.is_absolute() && !p.as_os_str().is_empty())
        .ok_or_else(|| refused("Choose a location and a name for the new workspace."))?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".basa-notion-import-");
    #[cfg(unix)]
    builder.permissions(fs::Permissions::from_mode(0o700));
    let stage = builder
        .tempdir_in(parent)
        .map_err(|error| path_error(parent, &error))?;
    let result = (|| {
        #[cfg(windows)]
        let source = &windows::pin_directory(
            stage.path(),
            windows_sys::Win32::Storage::FileSystem::DELETE,
        )?;
        #[cfg(unix)]
        let source = stage.path();
        let value = write(stage.path())?;
        publish(source, target)?;
        Ok(value)
    })();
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

#[cfg(unix)]
fn publish(stage: &Path, target: &Path) -> Result<(), VaultError> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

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

#[cfg(windows)]
mod windows {
    use super::{Path, VaultError, fs, io, occupied, path_error, refused};
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
        FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_READ, FileIdInfo, FileRenameInfo,
        GetFileInformationByHandleEx, SetFileInformationByHandle,
    };

    // canonicalize returns a verbatim path. Don't let joining a drive prefix escape it,
    // or publish a name the shell would interpret as a stream, device or different entry.
    pub(super) fn valid_name(name: &str) -> bool {
        if name.ends_with([' ', '.']) || name.contains([':', '/', '\\', '\0']) {
            return false;
        }
        let stem = name.split('.').next().unwrap().trim_end_matches(' ');
        !["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
            .iter()
            .any(|device| stem.eq_ignore_ascii_case(device))
            && !stem.split_at_checked(3).is_some_and(|(prefix, number)| {
                (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
                    && matches!(
                        number,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
            })
    }

    // Follow links here, including a junction used to open the active vault.
    pub(super) fn directory_id(path: &Path) -> Result<(u64, [u8; 16]), VaultError> {
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .map_err(|error| path_error(path, &error))?;
        let mut id = FILE_ID_INFO::default();
        // SAFETY: the live directory handle and the output buffer match FileIdInfo.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(path_error(path, &io::Error::last_os_error()));
        }
        Ok((id.VolumeSerialNumber, id.FileId.Identifier))
    }

    // Deny rename/delete and opening the directory itself for modification while
    // the importer uses its path. Never pin the referent of a substituted junction.
    pub(super) fn pin_directory(path: &Path, access: u32) -> Result<fs::File, VaultError> {
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | access)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|error| path_error(path, &error))?;
        if !file
            .metadata()
            .map_err(|error| path_error(path, &error))?
            .is_dir()
        {
            return Err(refused(format!("{} is not a directory.", path.display())));
        }
        Ok(file)
    }

    pub(super) fn publish(stage: &fs::File, target: &Path) -> Result<(), VaultError> {
        let name = target.as_os_str().encode_wide();
        let bytes = name.clone().count() * size_of::<u16>();
        let size = size_of::<FILE_RENAME_INFO>() + bytes;
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        // SAFETY: word alignment covers FILE_RENAME_INFO. Its trailing WCHAR[1]
        // plus `bytes` holds the entire name and a NUL. The zeroed header leaves
        // ReplaceIfExists false and RootDirectory null for this absolute path.
        let ok = unsafe {
            (*info).FileNameLength = bytes as u32;
            let dst = (&raw mut (*info).FileName).cast::<u16>();
            for (index, unit) in name.enumerate() {
                dst.add(index).write(unit);
            }
            SetFileInformationByHandle(
                stage.as_raw_handle(),
                FileRenameInfo,
                info.cast(),
                size as u32,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::AlreadyExists || fs::symlink_metadata(target).is_ok() {
            Err(occupied(target))
        } else {
            Err(path_error(target, &error))
        }
    }
}

fn occupied(target: &Path) -> VaultError {
    refused(format!(
        "{} already exists. Choose a new workspace name.",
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
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[cfg(windows)]
    #[test]
    fn staging_cannot_be_replaced_during_import() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("Imported");
        let stage = in_staged_vault(&target, |stage| {
            fs::write(stage.join("Page.md"), "original").unwrap();
            assert!(fs::rename(stage, temp.path().join("Moved")).is_err());
            Ok(stage.to_owned())
        })
        .unwrap();
        assert!(!stage.exists());
        assert_eq!(fs::read(target.join("Page.md")).unwrap(), b"original");
    }

    #[cfg(windows)]
    #[test]
    fn rejects_names_that_change_meaning_with_a_verbatim_parent() {
        let temp = tempfile::tempdir().unwrap();
        for name in [
            "Imported.",
            "Imported ",
            "Imported:stream",
            "NUL.txt",
            "com1",
        ] {
            assert!(resolve_target(&temp.path().join(name)).is_err(), "{name}");
        }
    }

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

        let export = root.join("Export");
        fs::create_dir(&export).unwrap();
        let alias = export.join("Alias");
        #[cfg(unix)]
        symlink(target.join("Projects"), &alias).unwrap();
        #[cfg(windows)]
        {
            // A junction exercises name-surrogate handling without developer mode
            // or symlink privileges. No user-supplied path goes through cmd.
            use std::os::windows::process::CommandExt;
            let junction = std::process::Command::new("cmd.exe")
                .current_dir(root)
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .args([
                    "/d",
                    "/c",
                    "mklink",
                    "/J",
                    r"Export\Alias",
                    r"Imported\Projects",
                ])
                .output()
                .unwrap();
            assert!(junction.status.success(), "{junction:?}");
            assert!(import(&alias, &root.join("Linked")).is_err());
        }
        fs::write(export.join("Page.md"), "# Page").unwrap();
        let partial = root.join("Partial");
        let error = import(&export, &partial).unwrap_err().to_string();
        assert!(error.contains("Alias"), "{error}");
        assert!(!partial.exists());
        let nested = alias.join("Nested");
        let error = import_notion_vault(
            archive.to_str().unwrap().into(),
            nested.to_str().unwrap().into(),
            Some(target.to_str().unwrap().into()),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("outside the open workspace"), "{error}");
        assert!(!nested.exists());

        #[cfg(windows)]
        {
            let outside = root.join("가져온 보관함");
            fs::remove_dir(&alias).unwrap();
            import_notion_vault(
                export.to_str().unwrap().into(),
                outside.to_str().unwrap().into(),
                Some(target.to_str().unwrap().into()),
            )
            .unwrap();
            assert!(outside.join("Page.md").is_file());
        }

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
