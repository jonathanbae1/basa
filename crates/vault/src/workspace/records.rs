//! A folder's overview layout and its connections as portable records under `Basa Workspace/`.
//! The desktop app reads and writes the same files, so their paths, fields and ordering are fixed.
//! A local path stays on the device that owns it and never enters a shared record.
use std::{collections::BTreeMap, fs, io, path::Path};

use basa_core::ids::is_valid_id;
use serde::{Deserialize, Serialize};

use super::{DIR, VERSION, has_dir, invalid, read, valid_layout, valid_text, write};
use crate::{
    lock::LockGuard,
    ops::{self, VaultOp},
    read::sha256_hex,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Repo,
    Directory,
    Web,
}

/// One folder's layout as the FFI reports it: `error` is set when its record cannot be read,
/// and the caller must not overwrite it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLayout {
    pub folder_id: String,
    pub sections: Vec<String>,
    pub error: Option<String>,
}

/// One shared connection of a folder. Only a web link carries a URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderConnection {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub url: Option<String>,
}

fn keyed<'a>(path: &'a str, kind: &str) -> Option<&'a str> {
    let prefix = format!("{DIR}/{kind}-");
    path.strip_prefix(&prefix)
        .and_then(|tail| tail.strip_suffix(".json"))
        .filter(|key| {
            key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// The SHA-256 of a folder's page id, which keys its layout record.
pub fn folder_key(folder: &str) -> String {
    sha256_hex(folder.as_bytes())
}

/// A web address made safe to open and store: `http` or `https` only, a host, and no
/// embedded credentials. A bare `example.com/docs` becomes `https://example.com/docs`.
fn web_address(input: &str) -> Option<(String, String)> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                host
            } else {
                authority
            }
        });
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return None;
    }
    let name = host.strip_prefix("www.").unwrap_or(host).to_owned();
    Some((url, name))
}

#[derive(Serialize, Deserialize)]
struct FolderLayoutRecord {
    version: u8,
    folder: String,
    sections: Vec<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

fn read_folder(
    root: &Path,
    path: &str,
    key: &str,
) -> Result<(Vec<String>, BTreeMap<String, serde_json::Value>), String> {
    let Some(record) = read::<FolderLayoutRecord>(root, path).map_err(|e| e.to_string())? else {
        return Ok((Vec::new(), BTreeMap::new()));
    };
    if record.version != VERSION
        || !is_valid_id(&record.folder)
        || !valid_layout(&record.sections)
        || folder_key(&record.folder) != key
    {
        return Err(format!("Invalid or unsupported {path}"));
    }
    Ok((record.sections, record.extra))
}

/// The layouts of `folder_ids` in the order requested. A missing record is the default layout;
/// a record that cannot be read carries its error and no sections.
pub fn folder_layouts(root: &Path, folder_ids: &[String]) -> Vec<FolderLayout> {
    folder_ids
        .iter()
        .map(|folder_id| {
            let key = folder_key(folder_id);
            let path = format!("{DIR}/folder-{key}.json");
            match read_folder(root, &path, &key) {
                Ok((sections, _)) => FolderLayout {
                    folder_id: folder_id.clone(),
                    sections,
                    error: None,
                },
                Err(error) => FolderLayout {
                    folder_id: folder_id.clone(),
                    sections: Vec::new(),
                    error: Some(error),
                },
            }
        })
        .collect()
}

/// Replaces `before` with `sections` under the vault lock. A record that changed or cannot be
/// read is refused; unknown fields of the existing record survive.
pub fn save_folder_layout(
    root: &Path,
    folder_id: &str,
    before: &[String],
    sections: &[String],
) -> io::Result<()> {
    if !is_valid_id(folder_id) || !valid_layout(sections) {
        return Err(invalid("Invalid folder layout"));
    }
    let key = folder_key(folder_id);
    let path = format!("{DIR}/folder-{key}.json");
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    let Ok((current, extra)) = read_folder(guard.root(), &path, &key) else {
        return Err(invalid(
            "This folder's layout changed on another device. Review the updated layout and try again.",
        ));
    };
    if current != before {
        return Err(invalid(
            "This folder's layout changed on another device. Review the updated layout and try again.",
        ));
    }
    write(
        guard.root(),
        &path,
        &FolderLayoutRecord {
            version: VERSION,
            folder: folder_id.to_owned(),
            sections: sections.to_vec(),
            extra,
        },
    )
}

/// This type cannot carry a local path. Only web links may have a URL.
#[derive(Serialize, Deserialize)]
struct ConnectionRecord {
    version: u8,
    folder: String,
    id: String,
    kind: Kind,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

fn parse_kind(kind: &str) -> io::Result<Kind> {
    match kind {
        "repo" => Ok(Kind::Repo),
        "directory" => Ok(Kind::Directory),
        "web" => Ok(Kind::Web),
        _ => Err(invalid("Invalid or unsupported workspace connection")),
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Repo => "repo",
        Kind::Directory => "directory",
        Kind::Web => "web",
    }
}

impl ConnectionRecord {
    fn new(folder: &str, connection: &FolderConnection) -> io::Result<Self> {
        Ok(Self {
            version: VERSION,
            folder: folder.to_owned(),
            id: connection.id.clone(),
            kind: parse_kind(&connection.kind)?,
            name: connection.name.clone(),
            url: connection.url.clone(),
            extra: BTreeMap::new(),
        })
    }

    fn validate(&self) -> io::Result<()> {
        let target_ok = match (&self.kind, &self.url) {
            (Kind::Web, Some(url)) => web_address(url).is_some_and(|(normalized, host)| {
                normalized == *url && host == self.name && !url.contains(['?', '#'])
            }),
            (Kind::Directory | Kind::Repo, None) => !self.name.contains(['/', '\\']),
            _ => false,
        };
        if self.version != VERSION
            || !is_valid_id(&self.folder)
            || !is_valid_id(&self.id)
            || !valid_text(&self.name)
            || !target_ok
        {
            return Err(invalid("Invalid or unsupported workspace connection"));
        }
        Ok(())
    }

    fn path(&self) -> String {
        let key = sha256_hex(format!("{}\0{}", self.folder, self.id).as_bytes());
        format!("{DIR}/connection-{key}.json")
    }

    fn into_connection(self) -> FolderConnection {
        FolderConnection {
            id: self.id,
            kind: kind_name(self.kind).to_owned(),
            name: self.name,
            url: self.url,
        }
    }

    fn same_known(&self, other: &Self) -> bool {
        self.version == other.version
            && self.folder == other.folder
            && self.id == other.id
            && self.kind == other.kind
            && self.name == other.name
            && self.url == other.url
    }
}

fn same_target(a: &str, b: &str) -> bool {
    a.trim_end_matches(['/', '\\']) == b.trim_end_matches(['/', '\\'])
}

fn connections(root: &Path) -> io::Result<Vec<ConnectionRecord>> {
    if !has_dir(root)? {
        return Ok(Vec::new());
    }
    let mut links = Vec::new();
    for file in fs::read_dir(root.join(DIR))? {
        let name = file?.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = format!("{DIR}/{name}");
        if keyed(&path, "connection").is_none() {
            continue;
        }
        let Some(link) = read::<ConnectionRecord>(root, &path)? else {
            continue;
        };
        link.validate()?;
        if link.path() != path {
            return Err(invalid(format!("Invalid connection in {path}")));
        }
        links.push(link);
    }
    Ok(links)
}

/// The shared connections of one folder, by name then id.
pub fn folder_connections(root: &Path, folder_id: &str) -> io::Result<Vec<FolderConnection>> {
    let mut links: Vec<_> = connections(root)?
        .into_iter()
        .filter(|record| record.folder == folder_id)
        .map(ConnectionRecord::into_connection)
        .collect();
    links.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(links)
}

/// Adds one shared connection. A duplicate id or web link, or a record that cannot be read, is refused.
pub fn add_folder_connection(
    root: &Path,
    folder_id: &str,
    connection: &FolderConnection,
) -> io::Result<()> {
    let record = ConnectionRecord::new(folder_id, connection)?;
    record.validate()?;
    let path = record.path();
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    let root = guard.root();
    if read::<ConnectionRecord>(root, &path)?.is_some() {
        return Err(invalid("This connection already exists"));
    }
    if record.kind == Kind::Web
        && let Some(url) = record.url.as_deref()
        && connections(root)?.iter().any(|existing| {
            existing.folder == folder_id
                && existing.kind == Kind::Web
                && existing
                    .url
                    .as_deref()
                    .is_some_and(|other| same_target(other, url))
        })
    {
        return Err(invalid("This connection already exists"));
    }
    write(root, &path, &record)
}

/// Removes the connection in `before` under the vault lock. A record that changed or cannot be read
/// is refused. The record's unknown fields are discarded along with the whole record.
pub fn remove_folder_connection(
    root: &Path,
    folder_id: &str,
    before: &FolderConnection,
) -> io::Result<()> {
    let expected = ConnectionRecord::new(folder_id, before)?;
    expected.validate()?;
    let path = expected.path();
    let guard = LockGuard::acquire(root).map_err(io::Error::other)?;
    let root = guard.root();
    let Some(current) = read::<ConnectionRecord>(root, &path)? else {
        return Err(invalid(
            "Connection changed on another device. Reopen Connections.",
        ));
    };
    if !current.same_known(&expected) {
        return Err(invalid(
            "Connection changed on another device. Reopen Connections.",
        ));
    }
    ops::apply(root, &[VaultOp::Remove { path }]).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use std::fs;

    fn web(id: &str, name: &str, url: &str) -> FolderConnection {
        FolderConnection {
            id: id.into(),
            kind: "web".into(),
            name: name.into(),
            url: Some(url.into()),
        }
    }

    fn repo(id: &str, name: &str) -> FolderConnection {
        FolderConnection {
            id: id.into(),
            kind: "repo".into(),
            name: name.into(),
            url: None,
        }
    }

    #[test]
    fn records_are_byte_compatible_with_the_desktop() {
        let root = TempDir::new("workspace-records");
        let layout = ["files".to_owned(), "-activity".to_owned()];
        save_folder_layout(root.path(), "docs", &[], &layout).unwrap();
        let layout_path = root.path().join(
            "Basa Workspace/folder-46b42b4229cd7a39c564e780bb665a8bde4fdf722007e8473f167fe53ed4b995.json",
        );
        assert_eq!(
            fs::read(layout_path).unwrap(),
            b"{\"version\":1,\"folder\":\"docs\",\"sections\":[\"files\",\"-activity\"]}\n"
        );

        let public = web("public", "example.org", "https://example.org/notes");
        add_folder_connection(root.path(), "docs", &public).unwrap();
        let web_path = root.path().join(
            "Basa Workspace/connection-d370a140434ffc88a21168e739b20db3dd67492d1fddbb242685c5874d09a864.json",
        );
        assert_eq!(
            fs::read(web_path).unwrap(),
            b"{\"version\":1,\"folder\":\"docs\",\"id\":\"public\",\"kind\":\"web\",\"name\":\"example.org\",\"url\":\"https://example.org/notes\"}\n"
        );

        add_folder_connection(root.path(), "docs", &repo("Project", "Project")).unwrap();
        let repo_path = root.path().join(
            "Basa Workspace/connection-b5a351086a6eb9b3e25565203e645412956123ac79f9fb862ef52e06d7110dc4.json",
        );
        assert_eq!(
            fs::read(repo_path).unwrap(),
            b"{\"version\":1,\"folder\":\"docs\",\"id\":\"Project\",\"kind\":\"repo\",\"name\":\"Project\"}\n"
        );
    }

    #[test]
    fn a_stale_layout_save_is_refused() {
        let root = TempDir::new("workspace-records");
        let first = ["files".to_owned()];
        save_folder_layout(root.path(), "docs", &[], &first).unwrap();
        let path = root
            .path()
            .join("Basa Workspace")
            .join(format!("folder-{}.json", folder_key("docs")));
        let saved = fs::read(&path).unwrap();
        let error = save_folder_layout(root.path(), "docs", &[], &["other".into()]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), saved);
    }

    #[test]
    fn unknown_fields_survive_a_save() {
        let root = TempDir::new("workspace-records");
        let dir = root.path().join("Basa Workspace");
        fs::create_dir(&dir).unwrap();
        let layout_path = dir.join(format!("folder-{}.json", folder_key("docs")));
        fs::write(
            &layout_path,
            r#"{"version":1,"folder":"docs","sections":["files"],"future":{"x":1}}"#,
        )
        .unwrap();
        let layouts = folder_layouts(root.path(), &["docs".into()]);
        assert_eq!(
            layouts,
            [FolderLayout {
                folder_id: "docs".into(),
                sections: vec!["files".into()],
                error: None,
            }]
        );
        let after = ["-files".to_owned(), "activity".to_owned()];
        save_folder_layout(root.path(), "docs", &["files".into()], &after).unwrap();
        assert_eq!(
            fs::read_to_string(&layout_path).unwrap(),
            "{\"version\":1,\"folder\":\"docs\",\"sections\":[\"-files\",\"activity\"],\"future\":{\"x\":1}}\n"
        );
    }

    #[test]
    fn a_private_url_or_local_path_is_refused() {
        let root = TempDir::new("workspace-records");
        for connection in [
            web("secret", "example.org", "https://example.org/?token=secret"),
            web("fragment", "example.org", "https://example.org/#secret"),
            repo("path", "/confidential/Project"),
            FolderConnection {
                id: "url".into(),
                kind: "directory".into(),
                name: "Project".into(),
                url: Some("/confidential/Project".into()),
            },
        ] {
            let error = add_folder_connection(root.path(), "docs", &connection).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        assert!(!root.path().join("Basa Workspace").exists());
    }

    #[test]
    fn a_corrupt_record_is_reported_and_not_overwritten() {
        let root = TempDir::new("workspace-records");
        let dir = root.path().join("Basa Workspace");
        fs::create_dir(&dir).unwrap();
        let layout_path = dir.join(format!("folder-{}.json", folder_key("docs")));
        let corrupt = r#"{"version":2,"folder":"docs","sections":[]}"#;
        fs::write(&layout_path, corrupt).unwrap();
        let layouts = folder_layouts(root.path(), &["docs".into()]);
        assert_eq!(layouts.len(), 1);
        assert!(layouts[0].sections.is_empty());
        assert!(layouts[0].error.is_some());
        assert!(save_folder_layout(root.path(), "docs", &[], &["other".into()]).is_err());
        assert_eq!(fs::read_to_string(&layout_path).unwrap(), corrupt);

        let key = sha256_hex(b"docs\0public");
        let connection_path = dir.join(format!("connection-{key}.json"));
        let bad_connection = r#"{"version":2,"folder":"docs","id":"public","kind":"web","name":"example.org","url":"https://example.org"}"#;
        fs::write(&connection_path, bad_connection).unwrap();
        assert!(folder_connections(root.path(), "docs").is_err());
        assert_eq!(
            fs::read_to_string(&connection_path).unwrap(),
            bad_connection
        );
    }

    #[test]
    fn a_duplicate_connection_is_refused() {
        let root = TempDir::new("workspace-records");
        let public = web("public", "example.org", "https://example.org/notes");
        add_folder_connection(root.path(), "docs", &public).unwrap();
        assert!(add_folder_connection(root.path(), "docs", &public).is_err());
        let other_id = web("other", "example.org", "https://example.org/notes");
        assert!(add_folder_connection(root.path(), "docs", &other_id).is_err());
    }
}
