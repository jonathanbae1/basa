//! The shared settings of a workspace: its name, icon, color and Home layout. Each is one synced file under
//! `Basa Workspace/`, so an offline change of one cannot overwrite another device's change of the rest.
//! A save names the value it replaces and is refused when the file holds another.
use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{lock::LockGuard, ops, read::read_file};

pub mod records;

pub const DIR: &str = "Basa Workspace";
pub const LABEL: &str = "Basa Workspace/name.json";
pub const ICON: &str = "Basa Workspace/icon.json";
pub const COLOR: &str = "Basa Workspace/color.json";
pub const HOME: &str = "Basa Workspace/home.json";
pub const VERSION: u8 = 1;

pub fn invalid(reason: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_string())
}

// Refuse symlinks and Windows junctions even when their destinations are inside the vault.
fn present(path: &Path, directory: bool) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(invalid("Workspace metadata cannot use a reparse point"));
        }
    }
    if (directory && meta.is_dir()) || (!directory && meta.is_file()) {
        Ok(true)
    } else {
        Err(invalid(format!(
            "Unexpected workspace metadata entry: {}",
            path.display()
        )))
    }
}

/// Whether the workspace has a metadata folder; an entry of another type there is an error.
pub fn has_dir(root: &Path) -> io::Result<bool> {
    present(&root.join(DIR), true)
}

/// The record at `path`, or `None` when the file does not exist.
pub fn read<T: DeserializeOwned>(root: &Path, path: &str) -> io::Result<Option<T>> {
    if !has_dir(root)? || !present(&root.join(path), false)? {
        return Ok(None);
    }
    let bytes = read_file(root, path).map_err(invalid)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| invalid(format!("{path}: {e}")))
}

/// Writes one record. The caller holds the vault lock.
pub fn write(root: &Path, path: &str, record: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(record).map_err(invalid)?;
    bytes.push(b'\n');
    ops::write_atomic(root, path, &bytes)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    version: u8,
    label: String,
}

pub fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

pub fn label(root: &Path) -> io::Result<Option<String>> {
    match read::<Name>(root, LABEL)? {
        None => Ok(None),
        Some(name) if name.version == VERSION && valid_text(&name.label) => Ok(Some(name.label)),
        Some(_) => Err(invalid(format!("Invalid or unsupported {LABEL}"))),
    }
}

pub fn rename(root: &Path, before: Option<&str>, name: &str) -> io::Result<()> {
    if !valid_text(name) {
        return Err(invalid("Enter a workspace name"));
    }
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    if label(guard.root())?.as_deref() != before {
        return Err(invalid(
            "Workspace name changed on another device. Reopen Rename Workspace.",
        ));
    }
    write(
        guard.root(),
        LABEL,
        &Name {
            version: VERSION,
            label: name.into(),
        },
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HomeLayout {
    version: u8,
    sections: Vec<String>,
}

/// Whether a layout is a list of distinct section ids, a hidden one marked with `-` before its id.
pub fn valid_layout(sections: &[String]) -> bool {
    sections.len() <= 32
        && sections.iter().enumerate().all(|(index, section)| {
            let id = section.strip_prefix('-').unwrap_or(section);
            !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !sections[..index]
                    .iter()
                    .any(|previous| previous.trim_start_matches('-') == id)
        })
}

/// The ids of the Home sections in their order, a hidden one with a `-` before it. Empty: the default layout.
/// Keep ids the caller does not know when it saves: a newer version wrote them.
pub fn home(root: &Path) -> io::Result<Vec<String>> {
    match read::<HomeLayout>(root, HOME)? {
        None => Ok(Vec::new()),
        Some(layout) if layout.version == VERSION && valid_layout(&layout.sections) => {
            Ok(layout.sections)
        }
        Some(_) => Err(invalid(format!("Invalid or unsupported {HOME}"))),
    }
}

pub fn save_home(root: &Path, before: &[String], sections: &[String]) -> io::Result<()> {
    if !valid_layout(sections) {
        return Err(invalid("Invalid Home layout"));
    }
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    if home(guard.root())? != before {
        return Err(invalid(
            "Home changed on another device. Review the updated layout and try again.",
        ));
    }
    write(
        guard.root(),
        HOME,
        &HomeLayout {
            version: VERSION,
            sections: sections.to_vec(),
        },
    )
}

// An explicit default is a record too: an old local preference must not bring a removed icon back.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    version: u8,
    value: String,
}

/// The stored value of `ICON` or `COLOR`. An empty icon and the color `automatic` are explicit defaults.
pub fn choice(root: &Path, path: &str) -> io::Result<Option<String>> {
    match read::<Choice>(root, path)? {
        None => Ok(None),
        Some(c) if c.version == VERSION => Ok(Some(c.value)),
        Some(_) => Err(invalid(format!("Unsupported version of {path}"))),
    }
}

/// Stores `value` in place of `previous`. Returns whether it wrote.
pub fn save_choice(
    root: &Path,
    path: &str,
    previous: Option<&str>,
    value: &str,
) -> io::Result<bool> {
    if previous == Some(value) {
        return Ok(false);
    }
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    let current = choice(guard.root(), path)?;
    if current.as_deref() != previous && current.as_deref() != Some(value) {
        return Err(invalid(
            "Workspace appearance changed on another device. Choose again.",
        ));
    }
    let record = Choice {
        version: VERSION,
        value: value.to_owned(),
    };
    write(guard.root(), path, &record)?;
    Ok(true)
}
