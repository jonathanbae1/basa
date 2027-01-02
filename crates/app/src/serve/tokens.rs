//! Bearer tokens of the hub: `<hub state>/tokens.json` keeps the SHA-256 of
//! each token, a random immutable device id, the name (the writer and the `<device>` of
//! conflict copy names) and `revoked`. The server compares the file's identity on every request and
//! reloads it when it changed, so a revocation takes effect on the next request.

use super::files::{random_hex, sha256_hex, write_atomic};
use super::platform::file_identity;
use crate::door::args::{reserved_writer, valid_writer};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenEntry {
    /// Random and immutable: ops and receipts are keyed by it, never by the name.
    pub device: String,
    pub name: String,
    /// SHA-256 of the token, lowercase hex.
    pub hash: String,
    /// A token for an agent: it may use the HTTP door and `/mcp`, not the sync routes.
    #[serde(default)]
    pub agent: bool,
    /// The person gave this writer the schema grant: `create_database`, `add_property`, `update_property` and
    /// `save_view`.
    /// Absent in a token file written before it existed, which means no grant.
    #[serde(default, skip_serializing_if = "is_false")]
    pub schema: bool,
    #[serde(default)]
    pub revoked: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TokenFile {
    tokens: Vec<TokenEntry>,
}

/// Who a request's bearer token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub device: String,
    pub name: String,
    pub agent: bool,
    pub schema: bool,
}

pub fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

pub fn load(path: &Path) -> io::Result<Vec<TokenEntry>> {
    let text = fs::read_to_string(path)?;
    let file: TokenFile = serde_json::from_str(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {e}", path.display()),
        )
    })?;
    Ok(file.tokens)
}

fn store(path: &Path, tokens: Vec<TokenEntry>) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(&TokenFile { tokens }).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

/// Runs `change` on the token list under an exclusive lock on a sibling file, so two commands
/// never lose each other's change. A list is written back only when `change` returns `Ok`.
fn locked_update<T>(
    path: &Path,
    change: impl FnOnce(&mut Vec<TokenEntry>) -> Result<T, String>,
) -> Result<T, String> {
    let lock = File::create(path.with_extension("json.lock"))
        .map_err(|e| format!("cannot open the token lock: {e}"))?;
    lock.lock()
        .map_err(|e| format!("cannot lock the token file: {e}"))?;
    let mut tokens = load(path).map_err(|e| format!("cannot read the token file: {e}"))?;
    let result = change(&mut tokens)?;
    store(path, tokens).map_err(|e| format!("cannot write the token file: {e}"))?;
    Ok(result)
}

/// A new token for `name`: the entry and the token, which is shown once and kept only as a hash.
pub fn add(
    path: &Path,
    name: &str,
    agent: bool,
    schema: bool,
) -> Result<(TokenEntry, String), String> {
    if !valid_writer(name) {
        return Err(format!(
            "the name {name:?} does not match [A-Za-z0-9_-]{{1,32}}"
        ));
    }
    if reserved_writer(name) {
        return Err(format!(
            "the name {name:?} is reserved for Basa itself (app, sync, hub)"
        ));
    }
    locked_update(path, |tokens| {
        if tokens.iter().any(|t| !t.revoked && t.name == name) {
            return Err(format!("a live token is already named {name}"));
        }
        let token = format!(
            "basa_{}",
            random_hex(32).map_err(|e| format!("no random bytes: {e}"))?
        );
        let entry = TokenEntry {
            device: random_hex(16).map_err(|e| format!("no random bytes: {e}"))?,
            name: name.to_string(),
            hash: token_hash(&token),
            agent,
            schema,
            revoked: false,
        };
        tokens.push(entry.clone());
        Ok((entry, token))
    })
}

/// Revokes every live token named `name_or_device` (a name, or a device id). Returns the entries.
pub fn revoke(path: &Path, name_or_device: &str) -> Result<Vec<TokenEntry>, String> {
    locked_update(path, |tokens| {
        let mut hit = Vec::new();
        for token in tokens.iter_mut() {
            if token.name == name_or_device || token.device == name_or_device {
                token.revoked = true;
                hit.push(token.clone());
            }
        }
        if hit.is_empty() {
            return Err(format!("no token is named {name_or_device}"));
        }
        Ok(hit)
    })
}

/// What identifies the token file's content on disk: a write is a rename, so the inode differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
    inode: u64,
}

fn stamp_of(path: &Path) -> io::Result<Stamp> {
    let meta = fs::metadata(path)?;
    Ok(Stamp {
        modified: meta.modified()?,
        len: meta.len(),
        inode: file_identity(&meta),
    })
}

struct Loaded {
    stamp: Option<Stamp>,
    by_hash: Arc<HashMap<String, Principal>>,
}

/// The live tokens, reloaded when the file changes. A file that cannot be read or parsed admits
/// nobody: a revocation must never fail open.
pub struct TokenStore {
    path: PathBuf,
    loaded: Mutex<Loaded>,
}

impl TokenStore {
    pub fn new(path: PathBuf) -> TokenStore {
        TokenStore {
            path,
            loaded: Mutex::new(Loaded {
                stamp: None,
                by_hash: Arc::new(HashMap::new()),
            }),
        }
    }

    fn current(&self) -> Arc<HashMap<String, Principal>> {
        let mut loaded = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let stamp = stamp_of(&self.path).ok();
        if stamp.is_some() && stamp == loaded.stamp {
            return loaded.by_hash.clone();
        }
        let by_hash = match load(&self.path) {
            Ok(tokens) => tokens
                .into_iter()
                .filter(|t| !t.revoked)
                .map(|t| {
                    (
                        t.hash,
                        Principal {
                            device: t.device,
                            name: t.name,
                            agent: t.agent,
                            schema: t.schema,
                        },
                    )
                })
                .collect(),
            Err(error) => {
                eprintln!(
                    "basa serve: the token file cannot be read, no token is accepted: {error}"
                );
                HashMap::new()
            }
        };
        loaded.stamp = stamp;
        loaded.by_hash = Arc::new(by_hash);
        loaded.by_hash.clone()
    }

    /// The principal of a presented token, when its hash is live in the file as it is now.
    pub fn lookup(&self, token: &str) -> Option<Principal> {
        self.current().get(&token_hash(token)).cloned()
    }

    /// The names of the live agent tokens (`token add --agent`): the writers whose hub writes a device adopts under
    /// their own name. A device's token is not among them; its pushes are adopted elsewhere as `sync`.
    pub fn agent_names(&self) -> HashSet<String> {
        self.current()
            .values()
            .filter(|p| p.agent)
            .map(|p| p.name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("basa-tokens-{label}-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokens.json");
        store(&path, Vec::new()).unwrap();
        path
    }

    #[test]
    fn a_token_is_kept_as_a_hash_and_a_name_is_unique_among_live_tokens() {
        let path = temp_file("add");
        let (entry, token) = add(&path, "mac", false, false).unwrap();
        assert!(token.starts_with("basa_") && token.len() == 5 + 64);
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains(&token),
            "the token itself must not be stored"
        );
        assert!(text.contains(&entry.hash));
        assert!(
            add(&path, "mac", false, false)
                .unwrap_err()
                .contains("already")
        );
        assert!(add(&path, "bad name", false, false).is_err());
        revoke(&path, "mac").unwrap();
        let (second, _) = add(&path, "mac", false, false).unwrap();
        assert_ne!(second.device, entry.device, "a device id is never reused");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_revocation_reaches_a_running_store_on_the_next_lookup() {
        let path = temp_file("revoke");
        let (_, one) = add(&path, "one", false, false).unwrap();
        let (_, two) = add(&path, "two", true, false).unwrap();
        let store = TokenStore::new(path.clone());
        assert_eq!(store.lookup(&one).unwrap().name, "one");
        assert!(store.lookup(&two).unwrap().agent);
        assert!(store.lookup("basa_nope").is_none());
        revoke(&path, "one").unwrap();
        assert!(store.lookup(&one).is_none());
        assert_eq!(store.lookup(&two).unwrap().name, "two");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_unreadable_token_file_admits_nobody() {
        let path = temp_file("broken");
        let (_, token) = add(&path, "one", false, false).unwrap();
        let store = TokenStore::new(path.clone());
        assert!(store.lookup(&token).is_some());
        fs::write(&path, "not json").unwrap();
        assert!(store.lookup(&token).is_none());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_schema_flag_is_the_persons_and_a_token_file_without_it_means_no_grant() {
        let path = temp_file("schema");
        let legacy = format!(
            "{{\"tokens\":[{{\"device\":\"d1\",\"name\":\"agent\",\"hash\":\"{}\",\"agent\":true}}]}}\n",
            token_hash("basa_agent")
        );
        fs::write(&path, legacy).unwrap();
        let store = TokenStore::new(path.clone());
        let agent = store.lookup("basa_agent").unwrap();
        assert!(
            agent.agent && !agent.schema,
            "a token file written before the flag grants nothing"
        );
        let (granted, token) = add(&path, "builder", true, true).unwrap();
        assert!(granted.schema);
        assert!(store.lookup(&token).unwrap().schema);
        assert!(
            !store.lookup("basa_agent").unwrap().schema,
            "adding a token leaves the others as they were"
        );
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.matches("\"schema\"").count(),
            1,
            "only the granted entry names the flag: {text}"
        );
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
