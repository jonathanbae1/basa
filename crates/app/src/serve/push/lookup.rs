use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use basa_core::envelope::MAX_PAGE_BYTES;
use basa_core::ops::{Revision, revision_of};
use basa_core::vault_paths::{basename, dirname, is_in_trash, join_path};
use basa_sync::paths::path_key;
use basa_vault::journal::utc_date;
use basa_vault::session::Vault;

use super::super::files::sha256_file;
use super::super::hub::Hub;

/// The entry of folder `dir` named `name`, or else named with the same key (sorted, so the answer is
/// the same every time), as it is spelled on disk.
fn same_name(root: &Path, dir: &str, name: &str) -> io::Result<Option<String>> {
    let key = path_key(name);
    let entries = match fs::read_dir(root.join(dir)) {
        Ok(entries) => entries,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    let mut same_key = Vec::new();
    for entry in entries {
        let entry_name = entry?.file_name();
        let Some(entry_name) = entry_name.to_str() else {
            continue;
        };
        if entry_name == name {
            return Ok(Some(entry_name.to_owned()));
        }
        if path_key(entry_name) == key {
            same_key.push(entry_name.to_owned());
        }
    }
    same_key.sort();
    Ok(same_key.into_iter().next())
}

/// `dir` with each folder that exists spelled as it is on disk (a folder with the key of the one
/// named, when that one is not there). The first folder that does not exist ends the walk and the rest
/// is kept as written.
fn canonical_dir(root: &Path, dir: &str) -> io::Result<String> {
    let mut resolved = String::new();
    let mut parts = dir.split('/').filter(|part| !part.is_empty());
    while let Some(part) = parts.next() {
        if let Some(found) = same_name(root, &resolved, part)? {
            resolved = join_path(&[&resolved, &found]);
        } else {
            resolved = join_path(&[&resolved, part]);
            for rest in parts {
                resolved = join_path(&[&resolved, rest]);
            }
            break;
        }
    }
    Ok(resolved)
}

/// `rel` with the folders spelled as they are on disk; the name is kept as written.
pub(super) fn canonical_path(root: &Path, rel: &str) -> io::Result<String> {
    Ok(join_path(&[
        &canonical_dir(root, dirname(rel))?,
        basename(rel),
    ]))
}

/// The spelling on disk of the file or folder that `rel` names, by key in each folder: the exact
/// spelling when it is there, else another spelling of the same key.
pub(super) fn occupant(root: &Path, rel: &str) -> io::Result<Option<String>> {
    let dir = canonical_dir(root, dirname(rel))?;
    Ok(same_name(root, &dir, basename(rel))?.map(|found| join_path(&[&dir, &found])))
}

/// `<stem> <n>.<ext>` in `rel`'s folder.
fn numbered(rel: &str, n: u32) -> String {
    let dir = dirname(rel);
    let name = basename(rel);
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    join_path(&[dir, &format!("{stem} {n}{extension}")])
}

/// `rel` when nothing there has its key, else the first of `<stem> 2`, `<stem> 3`, ... that is free.
pub(super) fn free_path(root: &Path, rel: &str) -> io::Result<String> {
    free_path_where(&canonical_path(root, rel)?, |candidate| {
        Ok(occupant(root, candidate)?.is_some())
    })
}

pub(super) fn free_path_where(
    rel: &str,
    mut taken: impl FnMut(&str) -> io::Result<bool>,
) -> io::Result<String> {
    if !taken(rel)? {
        return Ok(rel.to_owned());
    }
    for n in 2..=10_000 {
        let candidate = numbered(rel, n);
        if !taken(&candidate)? {
            return Ok(candidate);
        }
    }
    Err(io::Error::other(format!("no free name near {rel}")))
}

/// `<stem> (conflict <writer> <date> <time>).md` for a page (UTC), `<stem> (conflict <writer>
/// <date>).<ext>` for another file, numbered ` 2`, ` 3` while the name exists. Taken from the
/// time the hub first received the op, so that every attempt at the op uses one name.
pub(super) fn conflict_name(
    root: &Path,
    path: &str,
    writer: &str,
    received_ms: u64,
    page: bool,
) -> io::Result<String> {
    let file = basename(path);
    let (stem, extension) = match file.rfind('.') {
        Some(dot) if dot > 0 => file.split_at(dot),
        _ => (file, ""),
    };
    let md = page || extension.eq_ignore_ascii_case(".md");
    let extension = if page { ".md" } else { extension };
    let secs = received_ms / 1000 % 86_400;
    let stamp = if md {
        format!(
            "{} {:02}{:02}{:02}",
            utc_date(received_ms),
            secs / 3600,
            secs / 60 % 60,
            secs % 60
        )
    } else {
        utc_date(received_ms)
    };
    let folder = root.join(dirname(path));
    for n in 1..=10_000u32 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let name = format!("{stem} (conflict {writer} {stamp}{suffix}){extension}");
        match fs::symlink_metadata(folder.join(&name)) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(name);
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free conflict copy name"))
}

pub(super) fn revision_at(root: &Path, rel: &str) -> Option<Revision> {
    sha256_file(&root.join(rel)).ok()
}

pub(super) enum Found {
    Live(String),
    /// In `.trash/`.
    Trashed(String),
    Gone,
}

/// Where page `id` is on the hub. The index is refreshed once when the page is not found: the hub's
/// watcher may not have seen a direct change yet, and the answer decides whether a page is recreated.
pub(super) fn find_page(root: &Path, vault: &mut Vault, id: &str) -> Found {
    let look = |vault: &Vault| {
        let index = vault.index();
        let meta = index.state.pages.get(id)?;
        if index.folder_only.contains(id) || fs::symlink_metadata(root.join(&meta.path)).is_err() {
            return None;
        }
        Some(if is_in_trash(&meta.path) {
            Found::Trashed(meta.path.clone())
        } else {
            Found::Live(meta.path.clone())
        })
    };
    if let Some(found) = look(vault) {
        return found;
    }
    vault.refresh(&[], &[]);
    look(vault).unwrap_or(Found::Gone)
}

pub(super) enum Blob {
    Bytes(Vec<u8>),
    Missing,
    TooLarge,
}

/// The bytes of a page revision: the upload, else a revision the vault holds (its base store), else a
/// Markdown file of the hub that has it.
pub(super) fn page_blob(hub: &Hub, vault: &Vault, rev: &str) -> io::Result<Blob> {
    let incoming = hub.dirs.incoming().join(rev);
    match fs::metadata(&incoming) {
        Ok(meta) => {
            if meta.len() > MAX_PAGE_BYTES as u64 {
                return Ok(Blob::TooLarge);
            }
            let bytes = fs::read(&incoming)?;
            if revision_of(&bytes) == rev {
                return Ok(Blob::Bytes(bytes));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    if let Some(bytes) = vault.read_revision(rev) {
        return Ok(Blob::Bytes(bytes));
    }
    for file in hub
        .snapshot()
        .files
        .get(rev)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if file.size > MAX_PAGE_BYTES as u64 {
            return Ok(Blob::TooLarge);
        }
        if let Ok(bytes) = fs::read(hub.root.join(&file.path))
            && revision_of(&bytes) == rev
        {
            return Ok(Blob::Bytes(bytes));
        }
    }
    Ok(Blob::Missing)
}

/// A file that holds the revision: the upload, else a file of the hub that has it.
pub(super) fn blob_file(hub: &Hub, rev: &str) -> Option<PathBuf> {
    let incoming = hub.dirs.incoming().join(rev);
    if incoming.is_file() {
        return Some(incoming);
    }
    hub.snapshot()
        .files
        .get(rev)
        .into_iter()
        .flatten()
        .map(|file| hub.root.join(&file.path))
        .find(|path| sha256_file(path).is_ok_and(|found| found == rev))
}

/// Can a write against `base` be merged on the hub? The page at `path` holds it, or the vault's base
/// store does, or the device uploaded it (then it is stored first).
pub(super) fn base_available(hub: &Hub, vault: &Vault, path: &str, base: &str) -> io::Result<bool> {
    if revision_at(&hub.root, path).is_some_and(|current| current == base) {
        return Ok(true);
    }
    if vault.read_revision(base).is_some() {
        return Ok(true);
    }
    match fs::read(hub.dirs.incoming().join(base)) {
        Ok(bytes) if revision_of(&bytes) == base => {
            vault.retain(&bytes)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Temp;
    use super::*;

    #[test]
    fn a_taken_name_is_numbered_by_key_not_by_spelling() {
        let dir = Temp::new();
        dir.write("A/Notes.md", b"x");
        dir.write("A/Notes 2.md", b"x");
        assert_eq!(free_path(&dir.0, "A/Fresh.md").unwrap(), "A/Fresh.md");
        assert_eq!(free_path(&dir.0, "A/Notes.md").unwrap(), "A/Notes 3.md");
        // another spelling of the same key is the same name
        assert_eq!(free_path(&dir.0, "A/NOTES.md").unwrap(), "A/NOTES 3.md");
        assert_eq!(
            occupant(&dir.0, "A/notes.md").unwrap().as_deref(),
            Some("A/Notes.md")
        );
        assert_eq!(
            occupant(&dir.0, "A/Notes.md").unwrap().as_deref(),
            Some("A/Notes.md")
        );
        assert_eq!(occupant(&dir.0, "missing/Notes.md").unwrap(), None);
        // a name without an extension is numbered at its end
        dir.write("Readme", b"x");
        assert_eq!(free_path(&dir.0, "Readme").unwrap(), "Readme 2");
    }

    #[test]
    fn conflict_names_follow_the_conflict_name_grammar_and_skip_names_that_exist() {
        let dir = Temp::new();
        let at = 1_794_650_400_000; // 2026-11-14 10:00:00 UTC
        let page = conflict_name(&dir.0, "P/Plan.md", "mac", at, true).unwrap();
        assert_eq!(page, "Plan (conflict mac 2026-11-14 100000).md");
        assert!(basa_core::vault_paths::is_conflict_copy(&page));
        dir.write(&format!("P/{page}"), b"x");
        let second = conflict_name(&dir.0, "P/Plan.md", "mac", at, true).unwrap();
        assert_eq!(second, "Plan (conflict mac 2026-11-14 100000 2).md");
        assert!(basa_core::vault_paths::is_conflict_copy(&second));
        // another file keeps its extension and has no time
        assert_eq!(
            conflict_name(&dir.0, "img/cat.png", "mac", at, false).unwrap(),
            "cat (conflict mac 2026-11-14).png"
        );
    }
}
