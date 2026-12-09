//! The vault's own folder (`vault_paths::OWN_DIR`), where Basa keeps what it stores inside a vault besides pages and
//! attachments. A vault written before 2026-12 has an older folder instead (`basa_core::legacy_layout`), which
//! `Vault::open` renames once when it holds nothing but Basa's files.
//!
//! When the older folder stays (another app still uses it, or the vault is read-only), Basa reads its files there
//! until it has written its own: a file is read from the own folder first and from the older folder when the own
//! folder has none. Basa writes only into the own folder, never into the older one.
//!
//! Neither folder is synced: the sync walk and the hub leave hidden paths out. So each device renames its own copy,
//! and a device still on an older build keeps reading its older folder.

use basa_core::legacy_layout;
use basa_core::report::Report;
use basa_core::vault_paths::OWN_DIR;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::lock::LockGuard;

/// Where Basa reads its file `name` in the vault at `root`: in the own folder when it is there, else in the older
/// folder when it is there (a vault whose older folder was kept), else in the own folder.
pub fn file_to_read(root: &Path, name: &str) -> PathBuf {
    let own = root.join(OWN_DIR).join(name);
    let older = root.join(legacy_layout::FOLDER).join(name);
    if own.symlink_metadata().is_err() && older.is_file() {
        older
    } else {
        own
    }
}

/// Where Basa writes its file `name` in the vault at `root`: always the own folder. The caller creates the folder.
pub fn file_to_write(root: &Path, name: &str) -> PathBuf {
    root.join(OWN_DIR).join(name)
}

/// Renames the older folder to the own folder when the own folder is missing and the older one is a folder, not a
/// link, holding nothing but files Basa reads (`legacy_layout::can_adopt`). It runs under the vault lock, so two
/// processes opening the vault at once rename it once. A vault Basa may not write to keeps the older folder without
/// a report; any other failure is a report, and the older folder is read in place.
pub(crate) fn adopt_older_folder(root: &Path) -> Option<Report> {
    let older = root.join(legacy_layout::FOLDER);
    match can_rename(root, &older) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(e) => return kept(e),
    }
    let _guard = match LockGuard::acquire(root) {
        Ok(guard) => guard,
        Err(e) => return kept(io::Error::other(e)),
    };
    // Another process may have renamed it while this one waited for the lock.
    match can_rename(root, &older) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(e) => return kept(e),
    }
    match fs::rename(&older, root.join(OWN_DIR)) {
        Ok(()) => None,
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => kept(e),
    }
}

fn can_rename(root: &Path, older: &Path) -> io::Result<bool> {
    match root.join(OWN_DIR).symlink_metadata() {
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match older.symlink_metadata() {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    }
    // The first check runs before the lock, so another process may rename the folder while it is listed here: gone
    // is then the outcome this one wanted, not a failure.
    let entries = match fs::read_dir(older) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => names.push(entry.file_name()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        }
    }
    Ok(legacy_layout::can_adopt(
        names.iter().map(|name| name.to_str().unwrap_or("")),
    ))
}

/// The report for an older folder left in place, or none when Basa may not write to the vault.
fn kept(error: io::Error) -> Option<Report> {
    if matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
    ) {
        return None;
    }
    Some(Report::Other {
        code: "legacy_folder_kept".into(),
        message: format!(
            "{} was not renamed to {OWN_DIR} and is read in place: {error}",
            legacy_layout::FOLDER
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;

    fn older(name: &str) -> String {
        format!("{}/{name}", legacy_layout::FOLDER)
    }

    #[test]
    fn an_older_folder_holding_only_files_basa_reads_becomes_the_own_folder_once() {
        let dir = TempDir::new("own-adopt");
        dir.write(&older("workspace.json"), b"{}");
        dir.write(&older("property-types.json"), b"{\"types\":{}}");
        assert_eq!(
            file_to_read(dir.path(), "property-types.json"),
            dir.path().join(older("property-types.json"))
        );
        assert_eq!(adopt_older_folder(dir.path()), None);
        assert!(!dir.path().join(legacy_layout::FOLDER).exists());
        assert_eq!(
            fs::read(dir.path().join(".basa/workspace.json")).unwrap(),
            b"{}"
        );
        assert_eq!(
            fs::read(dir.path().join(".basa/property-types.json")).unwrap(),
            b"{\"types\":{}}"
        );
        assert_eq!(
            file_to_read(dir.path(), "property-types.json"),
            dir.path().join(".basa/property-types.json")
        );
        assert_eq!(adopt_older_folder(dir.path()), None);
    }

    #[test]
    fn an_older_folder_another_app_still_uses_is_read_in_place() {
        let dir = TempDir::new("own-in-use");
        dir.write(&older("workspace.json"), b"{}");
        dir.write(&older("history/1.md"), b"x");
        assert_eq!(adopt_older_folder(dir.path()), None);
        assert!(
            dir.path()
                .join(legacy_layout::FOLDER)
                .join("history")
                .is_dir()
        );
        assert!(!dir.path().join(OWN_DIR).exists());
        assert_eq!(
            file_to_read(dir.path(), "workspace.json"),
            dir.path().join(older("workspace.json"))
        );
    }

    #[test]
    fn a_kept_older_folder_is_read_until_basa_writes_its_own_file_and_is_never_written() {
        let dir = TempDir::new("own-kept-write");
        dir.write(&older("property-types.json"), b"older");
        dir.write(&older("history/1.md"), b"x");
        assert_eq!(adopt_older_folder(dir.path()), None);
        assert_eq!(
            fs::read(file_to_read(dir.path(), "property-types.json")).unwrap(),
            b"older"
        );
        let target = file_to_write(dir.path(), "property-types.json");
        assert_eq!(target, dir.path().join(".basa/property-types.json"));
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"basa").unwrap();
        assert_eq!(
            fs::read(file_to_read(dir.path(), "property-types.json")).unwrap(),
            b"basa"
        );
        assert_eq!(
            fs::read(dir.path().join(older("property-types.json"))).unwrap(),
            b"older"
        );
        // a file only the older folder holds is still read there
        dir.write(&older("workspace.json"), b"{}");
        assert_eq!(
            file_to_read(dir.path(), "workspace.json"),
            dir.path().join(older("workspace.json"))
        );
    }

    #[test]
    fn with_both_folders_nothing_moves_and_the_own_folder_wins() {
        let dir = TempDir::new("own-both");
        dir.write(&older("property-types.json"), b"old");
        dir.write(".basa/property-types.json", b"new");
        assert_eq!(adopt_older_folder(dir.path()), None);
        assert_eq!(
            fs::read(dir.path().join(older("property-types.json"))).unwrap(),
            b"old"
        );
        assert_eq!(
            file_to_read(dir.path(), "property-types.json"),
            dir.path().join(".basa/property-types.json")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_named_like_the_older_folder_is_not_renamed() {
        let dir = TempDir::new("own-link");
        dir.write("real/workspace.json", b"{}");
        std::os::unix::fs::symlink("real", dir.path().join(legacy_layout::FOLDER)).unwrap();
        assert_eq!(adopt_older_folder(dir.path()), None);
        assert!(
            dir.path()
                .join(legacy_layout::FOLDER)
                .symlink_metadata()
                .unwrap()
                .is_symlink()
        );
        assert!(!dir.path().join(OWN_DIR).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_vault_keeps_the_older_folder_without_a_report() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("own-read-only");
        dir.write(&older("workspace.json"), b"{}");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let report = adopt_older_folder(dir.path());
        let still_there = dir.path().join(legacy_layout::FOLDER).is_dir();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(report, None);
        assert!(still_there);
        assert_eq!(
            file_to_read(dir.path(), "workspace.json"),
            dir.path().join(older("workspace.json"))
        );
        assert_eq!(
            file_to_write(dir.path(), "workspace.json"),
            dir.path().join(".basa/workspace.json")
        );
    }

    #[test]
    fn two_openers_at_once_rename_the_folder_once() {
        let dir = TempDir::new("own-race");
        dir.write(&older("workspace.json"), b"{}");
        let root = dir.path().to_path_buf();
        let reports: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || adopt_older_folder(&root))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert_eq!(reports, [None, None, None, None]);
        assert_eq!(fs::read(root.join(".basa/workspace.json")).unwrap(), b"{}");
        assert!(!root.join(legacy_layout::FOLDER).exists());
    }
}
