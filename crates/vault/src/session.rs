//! Own the live vault index, refreshes and coordinated operations under the vault’s
//! state and lock contract (FORMAT ST).
//!

use crate::base_store::{self, FileBaseStore};
use crate::history::History;
use crate::journal::Journal;
use crate::{ops, paths, read, scan};
use basa_core::envelope::{self, Page};
use basa_core::load::{self, IndexResolver, Loaded, PathIndex, VaultScan};
use basa_core::model::{DocNode, PageId};
use basa_core::ops::{
    BaseStore, OnConflict, Outcome, RejectCode, Revision, WriteOutcome, WriteRequest, WriterClass,
    revision_of,
};
use basa_core::page_file;
use basa_core::report::{ReadOnlyReason, Report};
use basa_core::vault_paths;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The path index of this vault's state directory (ST-2).
const INDEX_FILE: &str = "index.json";

#[derive(Debug)]
pub enum VaultError {
    /// The path is not a directory.
    NotADirectory(PathBuf),
    /// The local state directory would be inside the vault (ST).
    StateInsideVault(PathBuf),
    NotFound(String),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A batch was committed and cannot be finished now; the vault is not served until it is.
    BatchPending {
        id: String,
        cause: String,
    },
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::NotADirectory(p) => write!(f, "not a directory: {}", p.display()),
            VaultError::StateInsideVault(p) => {
                write!(f, "state directory inside the workspace: {}", p.display())
            }
            VaultError::NotFound(what) => write!(f, "not found: {what}"),
            VaultError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            VaultError::BatchPending { id, cause } => {
                write!(f, "batch {id} is committed and cannot be finished: {cause}")
            }
        }
    }
}

impl std::error::Error for VaultError {}

/// How a door names a page: its id or its vault-relative path (`spec/AGENT-API.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageRef {
    Id(PageId),
    Path(String),
}

/// A page as read through any door. `revision` is already in the base store.
#[derive(Debug, Clone)]
pub struct PageRead {
    pub id: PageId,
    pub path: String,
    pub title: String,
    pub revision: Revision,
    pub bytes: Vec<u8>,
    pub page: Page,
    pub read_only: Option<ReadOnlyReason>,
    /// Names of this page's conflict copies.
    pub conflict_copies: Vec<String>,
}

impl PageRead {
    pub fn doc(&self) -> Option<&DocNode> {
        self.page.doc.as_ref()
    }
}

#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    /// Overrides the local state root (`BASA_STATE_DIR`, ST-1); tests point it at a temp dir.
    pub state_root: Option<PathBuf>,
}

/// The result of `Vault::today` (DAY rules, `spec/FORMAT.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyNote {
    pub id: PageId,
    pub path: String,
    /// True when this call created the note; a second call creates nothing.
    pub created: bool,
    pub revision: Revision,
}

/// The result of `Vault::rename_page`: the page's own file and
/// folder move, and every linking block of other pages is rewritten, under one lock. `outcome`
/// is `Applied` when the rename happened, `Rejected` when it was refused before anything moved
/// (then `code` and `message` say why and nothing changed), `Conflict` when the page itself
/// conflicted. A linking page whose rewrite failed is named in `retargeted`; the rename stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenameOutcome {
    pub outcome: Outcome,
    /// The page's path after the call; unchanged when the rename was refused.
    pub path: String,
    /// The revision after the call of every page the operation wrote: the renamed page and each
    /// linking page.
    pub revisions: BTreeMap<PageId, Revision>,
    /// One write outcome per linking page, in the order they were written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retargeted: Vec<WriteOutcome>,
    pub code: Option<RejectCode>,
    pub message: Option<String>,
    /// Failures after the commit point, as `WriteOutcome::warnings`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl RenameOutcome {
    pub fn rejected(path: &str, code: RejectCode, message: impl Into<String>) -> Self {
        RenameOutcome {
            outcome: Outcome::Rejected,
            path: path.to_string(),
            revisions: BTreeMap::new(),
            retargeted: Vec::new(),
            code: Some(code),
            message: Some(message.into()),
            warnings: Vec::new(),
        }
    }
}

/// The result of `Vault::reorder` (FORMAT KEY-10): `Applied` with the revision of every page
/// whose file was written, or `Rejected` with a `code` and `message` and no file changed. A
/// refusal for a read-only keyed sibling carries `detail: {"reason": "read_only_sibling",
/// "page": <id>}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReorderOutcome {
    pub outcome: Outcome,
    pub revisions: BTreeMap<PageId, Revision>,
    pub code: Option<RejectCode>,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ReorderOutcome {
    pub fn rejected(code: RejectCode, message: impl Into<String>) -> Self {
        ReorderOutcome {
            outcome: Outcome::Rejected,
            revisions: BTreeMap::new(),
            code: Some(code),
            message: Some(message.into()),
            detail: None,
            warnings: Vec::new(),
        }
    }
}

/// A stored attachment, in the JSON of the bridge's `FileMeta` (`spec/BRIDGE.md`,
/// `crates/wasm/js/core.ts`): `{id, name, type, size, createdAt}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    /// The vault-relative path of the stored file; the editor's `FileId`.
    pub id: String,
    /// The file name as stored (after the name rules of `core::vault_paths`).
    pub name: String,
    /// The MIME type of the file.
    #[serde(rename = "type")]
    pub kind: String,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub created_at: i64,
}

/// One open vault. Not `Sync`-shared across threads by itself; callers wrap it as needed.
pub struct Vault {
    /// The canonical vault folder.
    pub(crate) root: PathBuf,
    /// The canonical local state directory, outside the vault (ST-1).
    pub(crate) state_dir: PathBuf,
    pub(crate) index: Loaded,
    /// The base store of the state directory.
    pub(crate) base: FileBaseStore,
    /// The journal of the state directory.
    pub(crate) journal: Journal,
    /// The page history of the state directory; the write path uses it.
    #[allow(dead_code)]
    pub(crate) history: History,
    /// Revision of every page file the last scan listed; `None` for a file it did not read.
    /// What `refresh` compares against.
    revisions: BTreeMap<String, Option<Revision>>,
    /// The bytes of the files the last scan read, for the next scan to reuse where a file did not change.
    scan_cache: scan::ScanCache,
    /// Indexed path to id.
    by_path: HashMap<String, PageId>,
    ids: IdSource,
    /// What relevance search derived of pages; `refresh` marks it.
    pub(crate) search: std::sync::Mutex<crate::retrieval::index::SearchCache>,
}

// ---------------------------------------------------------------------------------------------
// Page ids (ID-2)
// ---------------------------------------------------------------------------------------------

/// Generates page ids by ID-2: 12 random bytes in base64url, 16 characters. The bytes come from
/// the operating system's CSPRNG: `/dev/urandom`, opened once, on Unix (`os_random` on Windows).
/// Where that cannot be read (another platform, an exhausted descriptor table),
/// a call falls back to a hash of the process's randomly keyed `RandomState`, the clock and a counter.
/// The fallback is not a CSPRNG; ids are identifiers, not secrets, and the loader still regenerates
/// an id that collides with a known one.
struct IdSource {
    urandom: Option<File>,
    counter: u64,
}

impl IdSource {
    fn new() -> Self {
        #[cfg(unix)]
        let urandom = File::open("/dev/urandom").ok();
        #[cfg(not(unix))]
        let urandom = None;
        IdSource {
            urandom,
            counter: 0,
        }
    }

    fn next_id(&mut self) -> PageId {
        let mut bytes = [0u8; 12];
        let from_os = match self.urandom.as_mut() {
            Some(device) => device.read_exact(&mut bytes).is_ok(),
            None => cfg!(windows) && crate::os_random::fill(&mut bytes).is_ok(),
        };
        if !from_os {
            self.fallback_bytes(&mut bytes);
        }
        base64url(&bytes)
    }

    fn fallback_bytes(&mut self, bytes: &mut [u8; 12]) {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let nanos = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |elapsed| elapsed.as_nanos());
        let mut chunks = [0u8; 16];
        for (i, chunk) in chunks.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            // A new `RandomState` carries new random keys.
            let mut hasher = RandomState::new().build_hasher();
            self.counter += 1;
            hasher.write_u64(self.counter);
            hasher.write_u128(nanos);
            hasher.write_u32(std::process::id());
            hasher.write_usize(i);
            *chunk = hasher.finish().to_le_bytes();
        }
        bytes.copy_from_slice(&chunks[..12]);
    }
}

/// RFC 4648 section 5 without padding; `bytes` is a multiple of 3 long, so no padding arises.
fn base64url(bytes: &[u8; 12]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(16);
    for group in bytes.as_chunks::<3>().0 {
        let n = u32::from(group[0]) << 16 | u32::from(group[1]) << 8 | u32::from(group[2]);
        for shift in [18, 12, 6, 0] {
            out.push(char::from(ALPHABET[(n >> shift & 0x3f) as usize]));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn io_error(path: &Path, source: io::Error) -> VaultError {
    VaultError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// A failed read of the vault file `rel`: a path that is malformed, outside the vault or gone names
/// no page; a file over LIM-3 and everything else is an `Io` error.
fn read_error(error: paths::Error, rel: &str) -> VaultError {
    match error {
        paths::Error::Invalid { .. } | paths::Error::Outside { .. } => {
            VaultError::NotFound(rel.to_owned())
        }
        paths::Error::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => {
            VaultError::NotFound(rel.to_owned())
        }
        paths::Error::Io { path, source } => VaultError::Io { path, source },
        too_large @ paths::Error::TooLarge { .. } => VaultError::Io {
            path: PathBuf::from(rel),
            source: io::Error::new(io::ErrorKind::InvalidData, too_large.to_string()),
        },
    }
}

fn revisions_of(scan: &VaultScan) -> BTreeMap<String, Option<Revision>> {
    scan.files
        .iter()
        .map(|file| (file.path.clone(), file.bytes.as_deref().map(revision_of)))
        .collect()
}

fn by_path_of(index: &Loaded) -> HashMap<String, PageId> {
    index
        .state
        .pages
        .values()
        .map(|meta| (meta.path.clone(), meta.id.clone()))
        .collect()
}

/// The path index kept in the state directory. `Ok(None)` when there is none yet; a file that does
/// not parse is also `None`, with a report saying so (ST-3: the index can be rebuilt).
fn read_path_index(state_dir: &Path) -> Result<(Option<PathIndex>, Option<Report>), VaultError> {
    let path = state_dir.join(INDEX_FILE);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((None, None)),
        Err(e) => return Err(io_error(&path, e)),
    };
    match serde_json::from_slice(&bytes) {
        Ok(index) => Ok((Some(index), None)),
        Err(e) => Ok((
            None,
            Some(Report::Other {
                code: "index_unreadable".into(),
                message: format!("{} is not a path index and is rebuilt: {e}", path.display()),
            }),
        )),
    }
}

/// Persists the path index atomically in the state directory, outside the vault.
pub(crate) fn save_path_index(state_dir: &Path, index: &PathIndex) -> Result<(), VaultError> {
    let path = state_dir.join(INDEX_FILE);
    let bytes =
        serde_json::to_vec_pretty(index).map_err(|e| io_error(&path, io::Error::other(e)))?;
    ops::write_atomic(state_dir, INDEX_FILE, &bytes).map_err(|e| io_error(&path, e))
}

/// The names of the conflict copies of the page file at `path`, sorted: files in its folder
/// named `<stem> (conflict <writer> <date> <time>[ n]).md`.
/// `root` is the canonical vault root. This reads only the directory, so a
/// history view can list preserved copies without opening an editor session.
pub fn conflict_copies_of(root: &Path, path: &str) -> Result<Vec<String>, VaultError> {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let Some(stem) = name.strip_suffix(".md") else {
        return Ok(Vec::new());
    };
    let folder = if dir.is_empty() {
        root.to_path_buf()
    } else {
        paths::resolve(root, dir).map_err(|e| read_error(e, dir))?
    };
    let mut copies = Vec::new();
    for entry in fs::read_dir(&folder).map_err(|e| io_error(&folder, e))? {
        let entry = entry.map_err(|e| io_error(&folder, e))?;
        let file_type = entry.file_type().map_err(|e| io_error(&entry.path(), e))?;
        let Some(copy) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if file_type.is_file()
            && vault_paths::is_conflict_copy(&copy)
            && copy
                .strip_suffix(".md")
                .and_then(|copy_stem| copy_stem.rsplit_once(" (conflict "))
                .is_some_and(|(original, _)| original == stem)
        {
            copies.push(copy);
        }
    }
    copies.sort();
    Ok(copies)
}

/// The path of the page a conflict copy at `path` copies.
fn conflict_original_path(path: &str) -> Option<String> {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (original, _) = name.strip_suffix(".md")?.rsplit_once(" (conflict ")?;
    Some(vault_paths::join_path(&[dir, &format!("{original}.md")]))
}

impl Vault {
    /// Scan and load the vault. Writes nothing inside the vault except, once, renaming an
    /// older vault's own folder to `.basa` (`own_folder`); may create the local state directory
    /// outside it (ST), where the path index is kept and persisted.
    ///
    /// A path that is not an existing directory is `NotADirectory`.
    pub fn open(root: &Path, options: OpenOptions) -> Result<Vault, VaultError> {
        let root = match paths::canonical_root(root) {
            Ok(root) => root,
            Err(paths::Error::Invalid { .. }) => {
                return Err(VaultError::NotADirectory(root.to_path_buf()));
            }
            Err(paths::Error::Io { source, .. })
                if matches!(
                    source.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Err(VaultError::NotADirectory(root.to_path_buf()));
            }
            Err(error) => return Err(read_error(error, &root.to_string_lossy())),
        };
        let state_dir =
            base_store::state_dir_for(&root, options.state_root.as_deref()).map_err(|e| {
                match base_store::is_state_inside_vault(&e) {
                    Some(inside) => VaultError::StateInsideVault(inside.state_dir.clone()),
                    None => io_error(&root, e),
                }
            })?;
        fs::create_dir_all(&state_dir).map_err(|e| io_error(&state_dir, e))?;
        let state_dir = fs::canonicalize(&state_dir).map_err(|e| io_error(&state_dir, e))?;
        let base = FileBaseStore::new(&state_dir).map_err(|e| io_error(&state_dir, e))?;
        let journal = Journal::open(&state_dir).map_err(|e| io_error(&state_dir, e))?;
        let history = History::new(&state_dir);
        // A batch that a killed process left committed is finished before anything reads the vault.
        crate::batch::settle_on_open(&root, &state_dir, &base, &journal)?;

        let (stored, unreadable) = read_path_index(&state_dir)?;
        let previous = stored.clone().unwrap_or_default();
        // A group of sync moves that a crashed process left half done is finished before the
        // scan, which would not see a page parked under a hidden name.
        let recovered = crate::sync_ops::recovery::recover_on_open(&root, &state_dir);
        let adopted = crate::own_folder::adopt_older_folder(&root);
        let mut scan_cache = scan::ScanCache::default();
        let mut scan = scan::scan_cached(&root, &mut scan_cache).map_err(|e| read_error(e, ""))?;
        let mut ids = IdSource::new();
        let mut index = load::load(&scan, &previous, &mut || ids.next_id());
        index.reports.extend(unreadable);
        index.reports.extend(recovered);
        index.reports.extend(adopted);
        if stored.as_ref() != Some(&index.path_index) {
            save_path_index(&state_dir, &index.path_index)?;
        }
        let revisions = revisions_of(&scan);
        scan_cache.keep(&mut scan);
        Ok(Vault {
            root,
            state_dir,
            revisions,
            scan_cache,
            by_path: by_path_of(&index),
            index,
            base,
            journal,
            history,
            ids,
            search: std::sync::Mutex::default(),
        })
    }

    /// A copy of this vault for a batch to plan its calls on (`batch`): `root` holds hard links of this vault's files
    /// and `state_dir` is its own, so no write of the copy reaches this vault's files or journal. The copy shares this
    /// vault's base store and history, which only hold content, and starts from this vault's path index so a page
    /// without an `id:` has the same id in both.
    pub(crate) fn scratch(&self, root: &Path, state_dir: &Path) -> Result<Vault, VaultError> {
        let root = fs::canonicalize(root).map_err(|e| io_error(root, e))?;
        let state_dir = fs::canonicalize(state_dir).map_err(|e| io_error(state_dir, e))?;
        let base = FileBaseStore::new(&self.state_dir).map_err(|e| io_error(&self.state_dir, e))?;
        let journal = Journal::open(&state_dir).map_err(|e| io_error(&state_dir, e))?;
        let history = History::new(&self.state_dir);
        let scan = scan::scan(&root).map_err(|e| read_error(e, ""))?;
        let mut ids = IdSource::new();
        let index = load::load(&scan, &self.index.path_index, &mut || ids.next_id());
        save_path_index(&state_dir, &index.path_index)?;
        Ok(Vault {
            root,
            state_dir,
            revisions: revisions_of(&scan),
            scan_cache: scan::ScanCache::default(),
            by_path: by_path_of(&index),
            index,
            base,
            journal,
            history,
            ids,
            search: std::sync::Mutex::default(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The local state directory of this vault (ST-1).
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Run `f` while holding the vault lock, for work that must be ordered against every
    /// writer of this vault, such as publishing `sync/state.json`. The lock is released
    /// when `f` returns. A thread holds at most one guard, so `f` must not call a method that
    /// takes the lock itself (`write`, `sync_move_group`, ...).
    pub fn with_lock<T>(
        &self,
        f: impl FnOnce(&crate::lock::LockGuard) -> T,
    ) -> Result<T, crate::lock::LockError> {
        let guard = crate::lock::LockGuard::acquire(&self.root)?;
        Ok(f(&guard))
    }

    /// Like `retain`, and the bytes are on disk before this returns (`fsync` of the entry and
    /// its directory), for a revision that `sync/state.json` is about to name.
    pub fn retain_synced(&self, bytes: &[u8]) -> io::Result<Revision> {
        self.base.put_synced(bytes)
    }

    /// The current index.
    pub fn index(&self) -> &Loaded {
        &self.index
    }

    /// For the states a folder on disk cannot show, such as a cycle.
    #[cfg(test)]
    pub(crate) fn index_mut(&mut self) -> &mut Loaded {
        &mut self.index
    }

    /// The revision of the page file at `path` as the last scan read it, with no file access: the revision the
    /// current index was built from. `None` for a path the scan did not list or did not read.
    pub fn scanned_revision(&self, path: &str) -> Option<&Revision> {
        self.revisions.get(path)?.as_ref()
    }

    /// Whether the page file at `path` is still the one the index was built from. A file the last scan can vouch for
    /// (SC-17) is not read again; any other is read and hashed. Unlike `read_page`, nothing is stored.
    pub fn is_current(&self, path: &str) -> bool {
        let Some(revision) = self.scanned_revision(path) else {
            return false;
        };
        // A folder above it may have become a link that leads out of the vault.
        paths::resolve(&self.root, path).is_ok_and(|file| self.scan_cache.vouches_for(path, &file))
            || read::read_file(&self.root, path)
                .is_ok_and(|bytes| read::sha256_hex(&bytes) == *revision)
    }

    /// Every finding since open: scan, read-only pages, duplicate ids, import.
    pub fn reports(&self) -> &[Report] {
        &self.index.reports
    }

    /// Resolve a page reference to its id. A path matches the indexed path exactly. A conflict
    /// copy is not a page and resolves to nothing; `read_page` alone reads it (SCAN-1).
    pub fn resolve(&self, page: &PageRef) -> Option<PageId> {
        match page {
            PageRef::Id(id) => self.index.state.pages.contains_key(id).then(|| id.clone()),
            PageRef::Path(path) => self.by_path.get(path).cloned(),
        }
    }

    /// Read a page from disk: stores its exact bytes in the base store, then returns the
    /// revision.
    ///
    /// The path of a conflict copy is also accepted (`spec/AGENT-API.md` 3.1). Its `id` is the
    /// id of the page it copies, `""` when that page is not indexed; it lists no conflict copies.
    /// A folder-only page has no file: `NotFound`. A page file over LIM-3 is never read: `Io`
    /// (`InvalidData`), as `PageRead` has no revision to hold.
    pub fn read_page(&self, page: &PageRef) -> Result<PageRead, VaultError> {
        let (path, id, title, conflict_copies) = match self.resolve(page) {
            Some(id) => {
                let meta = &self.index.state.pages[&id];
                if self.index.folder_only.contains(&id) {
                    return Err(VaultError::NotFound(format!(
                        "{} (a folder-only page has no file)",
                        meta.path
                    )));
                }
                let copies = conflict_copies_of(&self.root, &meta.path)?;
                (
                    meta.path.clone(),
                    id,
                    Some(meta.display_title().to_owned()),
                    copies,
                )
            }
            None => match page {
                PageRef::Path(path) if vault_paths::is_conflict_copy(path) => {
                    let id = conflict_original_path(path)
                        .and_then(|original| self.by_path.get(&original).cloned())
                        .unwrap_or_default();
                    (path.clone(), id, None, Vec::new())
                }
                PageRef::Path(what) => return Err(VaultError::NotFound(what.clone())),
                PageRef::Id(what) => return Err(VaultError::NotFound(what.clone())),
            },
        };
        let bytes = read::read_file(&self.root, &path).map_err(|e| read_error(e, &path))?;
        // the bytes are stored before the revision leaves this function.
        let revision = self
            .base
            .put(&bytes)
            .map_err(|e| io_error(self.base.dir(), e))?;
        let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let parsed = envelope::parse_page(
            &bytes,
            &IndexResolver::new(&self.index, dir),
            envelope::LIMITS,
        );
        let title = title.unwrap_or_else(|| {
            let (text, _, _) = envelope::decode(&bytes);
            let stem = vault_paths::strip_extension(vault_paths::basename(&path));
            page_file::read_page_text(&text)
                .title
                .unwrap_or_else(|| stem.to_owned())
        });
        Ok(PageRead {
            id,
            path,
            title,
            revision,
            read_only: parsed.read_only,
            page: parsed,
            bytes,
            conflict_copies,
        })
    }

    /// The bytes of a stored revision, if still stored (`spec/AGENT-API.md` `read_revision`).
    /// A base store that cannot be read answers `None` like one that does not hold the revision:
    /// the signature has no way to tell them apart.
    pub fn read_revision(&self, revision: &str) -> Option<Vec<u8>> {
        self.base.get(revision).ok().flatten()
    }

    /// Provenance of `revision` at `path` as this process observed it:
    /// `Coordinated` when the journal has a committed record for it, `Direct` when this
    /// process's watcher saw it arrive through `refresh`, `None` when unknown (also when the
    /// journal cannot be read).
    pub fn class_of(&self, path: &str, revision: &str) -> Option<WriterClass> {
        self.journal.class_of(path, Some(revision)).ok().flatten()
    }

    /// The writer of the committed record that left each `(path, revision)` in the vault, `None` where the journal
    /// has none (a direct write, or older than the journal's seven days).
    pub fn writers_of(&self, items: &[(&str, &str)]) -> io::Result<Vec<Option<String>>> {
        self.journal.writers(items)
    }

    /// Re-scan after file changes (watcher batch or a write); returns the ids changed and removed.
    ///
    /// The whole vault is scanned again and compared with the previous scan by page id, path and
    /// file revision, so the hint paths of a watcher batch are not needed and an edit the watcher
    /// missed is found too. A page is *changed* when its id is new, its path moved or its file's
    /// bytes differ; *removed* when its id is gone. Every page file whose bytes changed or that
    /// disappeared, and whose new state no committed journal record explains, is marked direct.
    /// Failures cannot be returned: they are added to `reports()` and the previous index
    /// stays (a failed scan), or the index is current but not saved (a failed save).
    pub fn refresh(
        &mut self,
        changed: &[String],
        removed: &[String],
    ) -> (Vec<PageId>, Vec<PageId>) {
        let _ = (changed, removed);
        let search = self
            .search
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut scan = match scan::scan_cached(&self.root, &mut self.scan_cache) {
            Ok(scan) => scan,
            Err(error) => {
                self.index.reports.push(Report::Other {
                    code: "refresh_failed".into(),
                    message: format!("the workspace could not be scanned again: {error}"),
                });
                search.scan_failed();
                return (Vec::new(), Vec::new());
            }
        };
        let revisions = revisions_of(&scan);
        let ids = &mut self.ids;
        let mut index = load::load(&scan, &self.index.path_index, &mut || ids.next_id());
        self.scan_cache.keep(&mut scan);

        let old = &self.index.state.pages;
        let new = &index.state.pages;
        let changed_ids: Vec<PageId> = new
            .iter()
            .filter(|(id, meta)| match old.get(*id) {
                None => true,
                Some(before) => {
                    before.path != meta.path
                        || self.revisions.get(&meta.path) != revisions.get(&meta.path)
                }
            })
            .map(|(id, _)| id.clone())
            .collect();
        let removed_ids: Vec<PageId> = old
            .keys()
            .filter(|id| !new.contains_key(*id))
            .cloned()
            .collect();

        for path in self.revisions.keys().chain(revisions.keys()) {
            let (before, after) = (self.revisions.get(path), revisions.get(path));
            if before == after {
                continue;
            }
            let revision = match after {
                Some(Some(revision)) => Some(revision.as_str()),
                Some(None) => continue, // present but not read: there is no revision to name
                None => None,
            };
            match self.journal.class_of(path, revision) {
                Ok(Some(WriterClass::Coordinated)) => {}
                Ok(_) => self.journal.mark_direct(path, revision),
                Err(error) => index.reports.push(Report::Other {
                    code: "journal_unreadable".into(),
                    message: format!("{path} changed and its writer is unknown: {error}"),
                }),
            }
        }

        if index.path_index != self.index.path_index
            && let Err(error) = save_path_index(&self.state_dir, &index.path_index)
        {
            index.reports.push(Report::Other {
                code: "index_not_saved".into(),
                message: error.to_string(),
            });
        }
        self.by_path = by_path_of(&index);
        self.revisions = revisions;
        self.index = index;
        let trashed = changed_ids.iter().any(|id| {
            self.index.state.pages.get(id).is_some_and(|page| {
                page.trashed_at.is_some() || vault_paths::is_in_trash(&page.path)
            })
        });
        search.refreshed(trashed || !removed_ids.is_empty());
        (changed_ids, removed_ids)
    }

    /// Open or create the daily note for `date` (`YYYY-MM-DD`, the caller's local date) through
    /// the coordinated write path, creating `Journal.md` first when needed (DAY rules).
    pub fn today(&mut self, date: &str, writer: &str) -> Result<DailyNote, VaultError> {
        crate::write::today(self, date, writer)
    }

    /// The coordinated write path.
    pub fn write(&mut self, request: WriteRequest) -> WriteOutcome {
        crate::write::write(self, request)
    }

    /// Store exact bytes in the base store and return their revision. The editor session
    /// uses it for the incoming version of a merged write, so that the revision it acknowledges
    /// is one a later write can merge against. Writes nothing in the vault.
    pub fn retain(&self, bytes: &[u8]) -> io::Result<Revision> {
        self.base.put(bytes)
    }

    /// Replace the bytes of the existing conflict copy `copy` of the page at `page_path` (a bare
    /// file name in the page's folder) under the vault lock: base store, journal, temp
    /// file, fsync, rename. The editor session uses it to bring a copy up to the editor's whole
    /// document (review R1). A copy that does not exist or is not a copy of this page is
    /// `NotFound`; identical bytes write nothing.
    pub fn rewrite_conflict_copy(
        &mut self,
        page_path: &str,
        copy: &str,
        bytes: &[u8],
        writer: &str,
    ) -> Result<Revision, VaultError> {
        use crate::journal::{Change as JournalChange, Kind};
        if !crate::write::copy_belongs_to(page_path, copy) {
            return Err(VaultError::NotFound(format!(
                "{copy} is not a conflict copy of {page_path}"
            )));
        }
        let dir = page_path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let rel = vault_paths::join_path(&[dir, copy]);
        let guard = crate::lock::LockGuard::acquire(&self.root)
            .map_err(|error| io_error(&self.root, io::Error::other(error.to_string())))?;
        let old = read::read_file(&self.root, &rel).map_err(|e| read_error(e, &rel))?;
        let old_revision = revision_of(&old);
        let revision = self
            .base
            .put(bytes)
            .map_err(|e| io_error(self.base.dir(), e))?;
        if revision == old_revision {
            return Ok(revision);
        }
        let change = JournalChange {
            path: rel.clone(),
            old: Some(old_revision),
            new: Some(revision.clone()),
            kind: Kind::ConflictCopy,
            writer: writer.to_owned(),
            op: None,
        };
        self.journal
            .intent(&guard, &change)
            .map_err(|e| io_error(&self.root, e))?;
        ops::write_atomic(&self.root, &rel, bytes).map_err(|e| io_error(&self.root, e))?;
        // The rename was the commit point; a journal failure after it is not an error here, as in
        // the write path (a `journal` warning there).
        let _ = self.journal.commit(&guard, &change);
        drop(guard);
        self.refresh(&[rel], &[]);
        Ok(revision)
    }

    /// Rename page `id` to `title`: its file and folder move, and every block that links to the
    /// old title is rewritten, under one lock.
    pub fn rename_page(&mut self, id: &PageId, title: &str, writer: &str) -> RenameOutcome {
        crate::rename::rename_page(self, id, title, writer, None, None)
    }

    /// Like `move_page_expecting`, refuse a stale or fileless page under the vault lock.
    pub fn rename_page_expecting(
        &mut self,
        id: &PageId,
        title: &str,
        writer: &str,
        expected: &Revision,
    ) -> RenameOutcome {
        crate::rename::rename_page(self, id, title, writer, Some(expected), None)
    }

    /// Put page `id` at `new_index` among its siblings by writing `order:` keys (KEY-10) under
    /// one lock.
    pub fn reorder(&mut self, id: &PageId, new_index: usize, writer: &str) -> ReorderOutcome {
        crate::reorder::reorder(self, id, new_index, writer)
    }

    /// Copy page `id` and its subpages beside it, under one lock: the copy of the page is
    /// `new_id`, titled `<title> (copy)`; every other copied page gets a new id of the vault's.
    /// The outcome has the shape of a rename's: the path of the copy, the revision of every page
    /// written (the copies first) and one write outcome per page whose links were rewritten.
    pub fn duplicate_page(&mut self, id: &PageId, new_id: &PageId, writer: &str) -> RenameOutcome {
        crate::duplicate::duplicate_page(self, id, new_id, writer)
    }

    /// Copy page `id` and its subpages as `new_id` to the place `target` says, under one lock: last under a page
    /// or the Templates page (made when the vault has none), titled and filled as the target says. The outcome is
    /// `duplicate_page`'s; a Templates page the call made is among its `revisions`.
    pub fn copy_page(
        &mut self,
        id: &PageId,
        new_id: &PageId,
        target: &crate::duplicate::CopyTarget,
        writer: &str,
    ) -> RenameOutcome {
        crate::duplicate::copy_page(self, id, new_id, target, writer)
    }

    /// An empty template `new_id` of the database `template_for`, last under the Templates page (made when the vault
    /// has none), under one lock. The outcome has the shape of a rename's.
    pub fn create_template(
        &mut self,
        new_id: &PageId,
        title: &str,
        template_for: &PageId,
        writer: &str,
    ) -> RenameOutcome {
        crate::duplicate::create_template(self, new_id, title, template_for, writer)
    }

    /// Copy a starter (`basa_core::starter::read_starter`) into the vault as `new_id`, last under `parent` (`None`: the top
    /// level), titled `title`, under one lock: the root, its rows and subpages with their values, and its templates
    /// under the Templates page (made when the vault has none), with `templateFor` pointing at the copy of their database.
    /// The outcome has the shape of a rename's: the root's path and the revision of every page written.
    pub fn create_from_folder(
        &mut self,
        new_id: &PageId,
        parent: Option<&PageId>,
        title: &str,
        values: &basa_core::templates::TemplateValues,
        starter: &basa_core::starter::Starter,
        writer: &str,
    ) -> RenameOutcome {
        crate::starter::create_from_folder(self, new_id, parent, title, values, starter, writer)
    }

    /// Fill the empty page `id` from a starter, under one lock: the starter's root becomes the page's body and
    /// frontmatter (the page keeps its id, its file and its place), its rows and subpages go below the page and its
    /// templates under the Templates page. Refused when the page has a body, frontmatter other than a new page's or
    /// subpages. The outcome has the shape of `create_from_folder`'s.
    pub fn apply_from_folder(
        &mut self,
        id: &PageId,
        title: &str,
        values: &basa_core::templates::TemplateValues,
        starter: &basa_core::starter::Starter,
        writer: &str,
    ) -> RenameOutcome {
        crate::starter::apply_from_folder(self, id, title, values, starter, writer)
    }

    /// Move page `id`, its subpages and its conflict copies under `parent` (`None`: the top
    /// level), at `index` among the new siblings (absent: last), under one lock. The
    /// outcome has the shape of a rename's: the page's path, the revision of every page written
    /// and one write outcome per page whose links were rewritten.
    pub fn move_page(
        &mut self,
        id: &PageId,
        parent: Option<&PageId>,
        index: Option<usize>,
        writer: &str,
    ) -> RenameOutcome {
        crate::move_page::move_page(
            self,
            id,
            parent,
            index,
            writer,
            crate::move_page::Expected::default(),
        )
    }

    /// `move_page` for a caller that read the page at `expected`: the page's file is read under the vault lock
    /// and must still be at that revision. Otherwise nothing moves and nothing is journaled, and the outcome is
    /// `Rejected` with `RejectCode::Conflict`, a message naming the revision the file has and that revision in
    /// `revisions` under `id`. A folder-only page has no file to hold a revision and is refused (`Invalid`).
    pub fn move_page_expecting(
        &mut self,
        id: &PageId,
        parent: Option<&PageId>,
        index: Option<usize>,
        writer: &str,
        expected: &Revision,
    ) -> RenameOutcome {
        crate::move_page::move_page(
            self,
            id,
            parent,
            index,
            writer,
            crate::move_page::Expected {
                revision: Some(expected),
                route: None,
            },
        )
    }

    /// Move a folder-only page, which has no file for `Change::Trash`, and everything below it
    /// into `.trash/` under the vault lock.
    pub fn trash_folder_page(&mut self, id: &PageId, writer: &str) -> crate::trash::TrashOutcome {
        crate::trash::trash_folder_page(self, id, writer)
    }

    /// Bring a page in `.trash/` back, with its subpages and conflict copies, under the old
    /// parent if a page that is not in the trash still has its folder, else at the top level.
    pub fn restore_page(&mut self, id: &PageId, writer: &str) -> crate::trash::TrashOutcome {
        crate::trash::restore_page(self, id, writer)
    }

    /// Delete a page in `.trash/`, its subpages, conflict copies and local history for good.
    pub fn delete_page_forever(&mut self, id: &PageId, writer: &str) -> crate::trash::TrashOutcome {
        crate::trash::delete_page_forever(self, id, writer)
    }

    /// Delete every entry of `.trash/` for good, stopping at the first failure.
    pub fn empty_trash(&mut self, writer: &str) -> crate::trash::TrashOutcome {
        crate::trash::empty_trash(self, writer)
    }

    /// The pages at the top of the trash, newest first, with where a restore would put each.
    pub fn trash_entries(&self) -> Vec<crate::trash::TrashEntry> {
        crate::trash::trash_entries(self)
    }

    /// The versions of page `page` whose bytes can be read: the file now first, then the
    /// journal's changes (7 days) and history snapshots, newest first.
    pub fn versions(&self, page: &PageId) -> Result<Vec<crate::versions::Version>, VaultError> {
        crate::versions::versions(self, page)
    }

    /// The bytes of one version of a page: the file, the base store or a history snapshot.
    pub fn version_bytes(&self, page: &PageId, revision: &str) -> Result<Vec<u8>, VaultError> {
        crate::versions::version_bytes(self, page, revision)
    }

    /// Put the bytes of `revision` back as a coordinated whole-page write built on the current
    /// file. What it replaces is snapshotted, so the restore is itself undone by another.
    /// A write that lands between the read and the locked write and overlaps the restore is a
    /// conflict copy (`Copy`) or a rejection with code `conflict` (`Reject`).
    pub fn restore_version(
        &mut self,
        page: &PageId,
        revision: &str,
        writer: &str,
        on_conflict: OnConflict,
    ) -> WriteOutcome {
        crate::versions::restore_version(self, page, revision, writer, on_conflict)
    }

    /// Put the bytes of `revision` back only when the page is still at `expected_current`, the
    /// revision that was reviewed; otherwise refuse with `conflict` and change nothing.
    pub fn restore_version_if_current(
        &mut self,
        page: &PageId,
        revision: &str,
        expected_current: &str,
        writer: &str,
        on_conflict: OnConflict,
    ) -> WriteOutcome {
        crate::versions::restore_version_if_current(
            self,
            page,
            revision,
            expected_current,
            writer,
            on_conflict,
        )
    }

    /// Undo the change `old` to `new` on the file as it is now, by a three-way merge with
    /// `new` as the base. A creation (`old` is `None`) and a conflict are refused and
    /// change nothing.
    pub fn revert_change(
        &mut self,
        page: &PageId,
        old: Option<&str>,
        new: &str,
        writer: &str,
    ) -> WriteOutcome {
        crate::versions::revert_change(self, page, old, new, writer)
    }

    /// Changes written by someone other than the app at or after `since_ms`, newest first. A journal that cannot be
    /// read is an error, never an empty list.
    pub fn agent_changes(
        &self,
        since_ms: u64,
    ) -> Result<Vec<crate::versions::AgentChange>, VaultError> {
        crate::versions::agent_changes(self, since_ms)
    }

    /// Make a group of renames, all or nothing: every move's precondition
    /// is checked first, and if one fails none is made. The renames are ordered so that none runs
    /// onto an occupied name, and a cycle (a swap) or a case-only rename goes through a hidden
    /// `.basa-sync-*` name that does not outlive the call. Each rename is journaled like a rename
    /// (`deleted` and `created`), with `tag` as `op` on every line. No link and no page content is
    /// rewritten. Results are in the order of `moves`.
    pub fn sync_move_group(
        &mut self,
        moves: &[crate::sync_ops::SyncMove],
        writer: &str,
        tag: Option<&str>,
    ) -> Vec<crate::sync_ops::SyncMoveResult> {
        crate::sync_ops::move_group(self, moves, writer, tag)
    }

    /// Write the non-Markdown file at `path` from the file `source`, streamed, under the lock.
    /// `base` is the revision the writer last saw (`None` creates). If the file still
    /// holds `base` it is replaced; if it is gone it is created again (`detail.restored`); if it
    /// holds something else, the incoming file is kept beside it as
    /// `name (conflict <writer> <date>).ext` and the outcome is `conflict`.
    pub fn sync_put_file(
        &mut self,
        path: &str,
        base: Option<Revision>,
        source: &Path,
        writer: &str,
        tag: Option<&str>,
    ) -> WriteOutcome {
        self.sync_put_file_with(path, base, source, writer, tag, OnConflict::Copy, None)
    }

    /// `sync_put_file` with `on_conflict` and the conflict copy's exact file name (`conflict_name`,
    /// a bare name in the file's folder): `Reject` writes no copy and changes nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_put_file_with(
        &mut self,
        path: &str,
        base: Option<Revision>,
        source: &Path,
        writer: &str,
        tag: Option<&str>,
        on_conflict: OnConflict,
        conflict_name: Option<&str>,
    ) -> WriteOutcome {
        crate::sync_ops::put_file(
            self,
            &crate::sync_ops::PutFile {
                path,
                base: base.as_deref(),
                source,
                writer,
                tag,
                on_conflict,
                conflict_name,
            },
        )
    }

    /// Delete the file at `path` if it still holds `base`. Already gone is `applied` with
    /// `noop`; any other content is `conflict` with no copy and nothing removed (the edit wins).
    /// A folder left empty is removed, never the root or `.trash/`.
    pub fn sync_delete(
        &mut self,
        path: &str,
        base: Revision,
        writer: &str,
        tag: Option<&str>,
    ) -> WriteOutcome {
        crate::sync_ops::delete(self, path, &base, writer, tag)
    }

    /// Store an uploaded file under `attachments/`. The name is made safe and unique by
    /// the rules of `core::vault_paths`; the result names what was stored.
    pub fn store_attachment(
        &mut self,
        name: &str,
        bytes: &[u8],
        writer: &str,
    ) -> Result<FileMeta, VaultError> {
        crate::attach::store_attachment(self, name, bytes, writer)
    }

    /// Store the files of a capture under `attachments/`, named from the capture receipt and each
    /// file's slot so a replay reuses them. Preflights every source before any write and never
    /// overwrites an existing different file (`attach::store_capture_files`).
    pub fn store_capture_files(
        &mut self,
        receipt: &str,
        files: &[crate::attach::CaptureFile],
        writer: &str,
    ) -> Result<Vec<FileMeta>, VaultError> {
        crate::attach::store_capture_files(self, receipt, files, writer)
    }

    /// A page id (ID-2) that no indexed page has, for the write path's lazy and daily-note ids, and for the pages
    /// `templates.runDue` makes (the ffi draws them, the core command names none).
    pub fn next_page_id(&mut self) -> PageId {
        loop {
            let id = self.ids.next_id();
            if !self.index.state.pages.contains_key(&id) {
                return id;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use basa_core::envelope::{GroupConstruct, check_spans};
    use basa_core::page_file::is_valid_id;
    use std::collections::BTreeMap;
    use std::time::SystemTime;

    /// Path, size, modification time and SHA-256 of every entry under `root` (ST-4).
    fn snapshot(root: &Path) -> BTreeMap<String, (u64, SystemTime, String)> {
        fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, (u64, SystemTime, String)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::metadata(&path).unwrap();
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned();
                let hash = if meta.is_dir() {
                    visit(root, &path, out);
                    String::new()
                } else {
                    read::sha256_hex(&fs::read(&path).unwrap())
                };
                out.insert(rel, (meta.len(), meta.modified().unwrap(), hash));
            }
        }
        let mut out = BTreeMap::new();
        visit(root, root, &mut out);
        out
    }

    struct Fixture {
        outer: TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let outer = TempDir::new("session");
            outer.write(
                "vault/Alpha.md",
                b"---\nid: \"alpha-id\"\n---\n# Alpha\n\nSee [[Beta]].\n",
            );
            outer.write("vault/Beta.md", b"Plain beta without frontmatter.\n");
            outer.write("vault/Notes/Gamma.md", b"Gamma\r\n\r\n- one\r\n- two\r\n");
            outer.write("vault/Notes/pic.png", b"\x89PNG");
            Fixture { outer }
        }

        fn root(&self) -> PathBuf {
            self.outer.path().join("vault")
        }

        fn options(&self) -> OpenOptions {
            OpenOptions {
                state_root: Some(self.outer.path().join("state")),
            }
        }

        fn open(&self) -> Vault {
            Vault::open(&self.root(), self.options()).unwrap()
        }
    }

    #[test]
    fn retain_stores_the_bytes_and_returns_their_revision_without_touching_the_vault() {
        let fixture = Fixture::new();
        let vault = fixture.open();
        let before = snapshot(&fixture.root());
        let bytes = b"---\nid: \"alpha-id\"\n---\nAn incoming version nobody wrote to disk.\n";
        let revision = vault.retain(bytes).unwrap();
        assert_eq!(revision, revision_of(bytes));
        assert_eq!(vault.read_revision(&revision).as_deref(), Some(&bytes[..]));
        assert_eq!(
            vault.retain(bytes).unwrap(),
            revision,
            "retaining twice is the same revision"
        );
        assert_eq!(snapshot(&fixture.root()), before);
    }

    #[test]
    fn ids_are_16_valid_base64url_characters_and_differ() {
        let mut source = IdSource::new();
        let ids: Vec<PageId> = (0..64).map(|_| source.next_id()).collect();
        for id in &ids {
            assert_eq!(id.len(), 16, "{id}");
            assert!(is_valid_id(id), "{id}");
        }
        let distinct: std::collections::BTreeSet<_> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len());
        // the fallback gives valid, distinct ids as well
        let mut fallback = IdSource {
            urandom: None,
            counter: 0,
        };
        let a = fallback.next_id();
        let b = fallback.next_id();
        assert!(is_valid_id(&a) && a.len() == 16 && a != b);
    }

    #[test]
    fn base64url_matches_rfc_4648_section_5() {
        assert_eq!(base64url(&[0; 12]), "AAAAAAAAAAAAAAAA");
        assert_eq!(
            base64url(&[0xfb, 0xff, 0xbf, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            "-_-_AAAAAAAAAAAA"
        );
        assert_eq!(base64url(b"Many hands. "), "TWFueSBoYW5kcy4g");
    }

    #[test]
    fn open_reads_the_vault_and_writes_nothing_inside_it() {
        let fixture = Fixture::new();
        let before = snapshot(&fixture.root());
        let vault = fixture.open();
        assert_eq!(snapshot(&fixture.root()), before, "open changed the vault");
        assert_eq!(vault.root(), fs::canonicalize(fixture.root()).unwrap());
        assert!(!vault.state_dir().starts_with(vault.root()));
        let paths: Vec<_> = vault
            .index()
            .state
            .pages
            .values()
            .map(|p| p.path.as_str())
            .collect();
        for expected in ["Alpha.md", "Beta.md", "Notes/Gamma.md"] {
            assert!(paths.contains(&expected), "{expected} in {paths:?}");
        }
        assert_eq!(
            vault.resolve(&PageRef::Path("Alpha.md".into())).as_deref(),
            Some("alpha-id")
        );
        assert_eq!(
            vault.resolve(&PageRef::Id("alpha-id".into())).as_deref(),
            Some("alpha-id")
        );
        assert_eq!(vault.resolve(&PageRef::Id("nope".into())), None);
        assert_eq!(vault.resolve(&PageRef::Path("alpha.md".into())), None);
        // the path index lives in the state directory
        assert!(vault.state_dir().join("index.json").is_file());
        assert!(vault.state_dir().join("base").is_dir());
    }

    #[test]
    fn read_page_stores_the_exact_bytes_before_returning_the_revision() {
        let fixture = Fixture::new();
        let vault = fixture.open();
        let before = snapshot(&fixture.root());
        for path in ["Alpha.md", "Beta.md", "Notes/Gamma.md"] {
            let read = vault.read_page(&PageRef::Path(path.into())).unwrap();
            let disk = fs::read(fixture.root().join(path)).unwrap();
            assert_eq!(read.bytes, disk, "{path}");
            assert_eq!(read.revision, read::sha256_hex(&disk), "{path}");
            assert_eq!(
                vault.base.get(&read.revision).unwrap().as_deref(),
                Some(&disk[..])
            );
            assert_eq!(vault.read_revision(&read.revision), Some(disk.clone()));
            assert_eq!(read.path, path);
            check_spans(
                &read.page,
                disk.len(),
                &[GroupConstruct::List, GroupConstruct::Table],
            )
            .unwrap();
            assert!(read.read_only.is_none(), "{path}");
            assert!(read.conflict_copies.is_empty());
            assert_eq!(
                vault
                    .read_page(&PageRef::Id(read.id.clone()))
                    .unwrap()
                    .revision,
                read.revision
            );
        }
        assert_eq!(
            vault
                .read_page(&PageRef::Path("Alpha.md".into()))
                .unwrap()
                .title,
            "Alpha"
        );
        assert_eq!(snapshot(&fixture.root()), before, "reads changed the vault");
        assert_eq!(vault.read_revision(&"0".repeat(64)), None);
        assert_eq!(vault.read_revision("short"), None);
    }

    #[test]
    fn read_page_of_something_unknown_is_not_found() {
        let fixture = Fixture::new();
        let vault = fixture.open();
        for reference in [
            PageRef::Id("missing".into()),
            PageRef::Path("Missing.md".into()),
            PageRef::Path("../escape.md".into()),
        ] {
            assert!(
                matches!(vault.read_page(&reference), Err(VaultError::NotFound(_))),
                "{reference:?}"
            );
        }
    }

    #[test]
    fn a_page_deleted_after_open_is_not_found_on_read() {
        let fixture = Fixture::new();
        let vault = fixture.open();
        fs::remove_file(fixture.root().join("Beta.md")).unwrap();
        assert!(matches!(
            vault.read_page(&PageRef::Path("Beta.md".into())),
            Err(VaultError::NotFound(_))
        ));
    }

    #[test]
    fn open_refuses_a_file_and_a_missing_folder() {
        let fixture = Fixture::new();
        for path in [fixture.root().join("Alpha.md"), fixture.root().join("nope")] {
            assert!(matches!(
                Vault::open(&path, fixture.options()),
                Err(VaultError::NotADirectory(_))
            ));
        }
    }

    #[test]
    fn open_refuses_a_state_directory_inside_the_vault() {
        let fixture = Fixture::new();
        let before = snapshot(&fixture.root());
        let options = OpenOptions {
            state_root: Some(fixture.root().join(".state")),
        };
        assert!(matches!(
            Vault::open(&fixture.root(), options),
            Err(VaultError::StateInsideVault(_))
        ));
        assert_eq!(snapshot(&fixture.root()), before);
    }

    #[test]
    fn a_second_open_keeps_the_ids_of_pages_that_store_none() {
        let fixture = Fixture::new();
        let ids = |vault: &Vault| -> BTreeMap<String, String> {
            vault
                .index()
                .state
                .pages
                .values()
                .map(|p| (p.path.clone(), p.id.clone()))
                .collect()
        };
        let first = ids(&fixture.open());
        assert_eq!(ids(&fixture.open()), first);
        // deleting the path index loses ids that no file holds (ST-3) but never changes the vault
        let state = fixture.open().state_dir().to_path_buf();
        fs::remove_file(state.join("index.json")).unwrap();
        let rebuilt = ids(&fixture.open());
        assert_eq!(rebuilt["Alpha.md"], first["Alpha.md"]);
        assert_ne!(rebuilt["Beta.md"], first["Beta.md"]);
    }

    #[test]
    fn an_unreadable_path_index_is_reported_and_rebuilt() {
        let fixture = Fixture::new();
        let state = fixture.open().state_dir().to_path_buf();
        fs::write(state.join("index.json"), b"{ not json").unwrap();
        let vault = fixture.open();
        assert!(
            vault
                .reports()
                .iter()
                .any(|r| matches!(r, Report::Other { code, .. } if code == "index_unreadable"))
        );
        let rebuilt: PathIndex =
            serde_json::from_slice(&fs::read(state.join("index.json")).unwrap()).unwrap();
        assert_eq!(rebuilt, vault.index().path_index);
    }

    #[test]
    fn refresh_picks_up_a_new_file_a_change_and_a_removal() {
        let fixture = Fixture::new();
        let mut vault = fixture.open();
        assert_eq!(
            vault.refresh(&[], &[]),
            (vec![], vec![]),
            "nothing happened"
        );

        fs::write(
            fixture.root().join("New.md"),
            b"---\nid: \"new-id\"\n---\nnew\n",
        )
        .unwrap();
        let (changed, removed) = vault.refresh(&["New.md".into()], &[]);
        assert_eq!((changed, removed), (vec!["new-id".to_owned()], vec![]));
        assert_eq!(
            vault.resolve(&PageRef::Path("New.md".into())).as_deref(),
            Some("new-id")
        );
        let read = vault.read_page(&PageRef::Id("new-id".into())).unwrap();
        // no journal record explains the file: this process saw it arrive as a direct write
        assert_eq!(
            vault.class_of("New.md", &read.revision),
            Some(WriterClass::Direct)
        );
        assert_eq!(vault.class_of("New.md", &"0".repeat(64)), None);

        fs::write(
            fixture.root().join("Alpha.md"),
            b"---\nid: \"alpha-id\"\n---\nchanged\n",
        )
        .unwrap();
        let (changed, removed) = vault.refresh(&["Alpha.md".into()], &[]);
        assert_eq!((changed, removed), (vec!["alpha-id".to_owned()], vec![]));

        fs::remove_file(fixture.root().join("New.md")).unwrap();
        let (changed, removed) = vault.refresh(&[], &["New.md".into()]);
        assert_eq!((changed, removed), (vec![], vec!["new-id".to_owned()]));
        assert_eq!(vault.resolve(&PageRef::Id("new-id".into())), None);
    }

    #[test]
    fn refresh_saves_ids_it_assigned_and_does_not_mark_a_committed_write_direct() {
        use crate::journal::{Change, Kind};
        use crate::lock::LockGuard;
        let fixture = Fixture::new();
        let mut vault = fixture.open();
        let bytes = b"written by the core\n";
        fs::write(fixture.root().join("Core.md"), bytes).unwrap();
        let revision = revision_of(bytes);
        let guard = LockGuard::acquire(vault.root()).unwrap();
        vault
            .journal
            .commit(
                &guard,
                &Change {
                    path: "Core.md".into(),
                    old: None,
                    new: Some(revision.clone()),
                    kind: Kind::Created,
                    writer: "tester".into(),
                    op: None,
                },
            )
            .unwrap();
        drop(guard);
        let (changed, _) = vault.refresh(&["Core.md".into()], &[]);
        assert_eq!(changed.len(), 1);
        assert_eq!(
            vault.class_of("Core.md", &revision),
            Some(WriterClass::Coordinated)
        );
        let saved: PathIndex =
            serde_json::from_slice(&fs::read(vault.state_dir().join("index.json")).unwrap())
                .unwrap();
        assert_eq!(saved, vault.index().path_index);
        assert!(saved.ids.contains_key("Core.md"));
    }

    #[test]
    fn a_conflict_copy_is_listed_by_its_page_and_readable_by_path() {
        let fixture = Fixture::new();
        let copy = "Alpha (conflict cli 2026-11-12 093015).md";
        let other = "Beta (conflict cli 2026-11-12 093015).md";
        fixture
            .outer
            .write(&format!("vault/{copy}"), b"incoming alpha\n");
        fixture
            .outer
            .write(&format!("vault/{other}"), b"incoming beta\n");
        let vault = fixture.open();
        assert!(
            vault
                .index()
                .state
                .pages
                .values()
                .all(|p| !p.path.contains("(conflict"))
        );
        let page = vault.read_page(&PageRef::Path("Alpha.md".into())).unwrap();
        assert_eq!(page.conflict_copies, [copy]);
        let read = vault.read_page(&PageRef::Path(copy.into())).unwrap();
        assert_eq!(read.id, "alpha-id");
        assert_eq!(read.path, copy);
        assert_eq!(read.bytes, b"incoming alpha\n");
        assert_eq!(read.revision, revision_of(b"incoming alpha\n"));
        assert!(read.conflict_copies.is_empty());
        assert_eq!(
            vault.read_revision(&read.revision),
            Some(read.bytes.clone())
        );
        assert_eq!(vault.resolve(&PageRef::Path(copy.into())), None);
    }
}
