//! What the in-app assistant keeps for a vault, and the only way its work reaches a page.
//!
//! Everything here lives in the local state directory, under `assistant/`: which model the person chose
//! (`config.json`, never a key), where upkeep is on (`upkeep.json`), and one file per edit (`edits/<id>.json`). An edit
//! holds the whole page text before and after it, so it can be reviewed and undone after the journal and the base store
//! have dropped those revisions, and a proposal survives a restart.
//!
//! An edit is saved as a proposal first and applied from there. A crash between the two leaves a proposal to look at,
//! never a change nobody can find. Applying is an ordinary coordinated write built on the text the model read: edits
//! made elsewhere on the page since are merged, and an overlap changes nothing. Accepting and undoing are transactions
//! (`actions`): the record says so before anything changes, and an interrupted one is judged from what is on disk.

mod actions;
pub mod conversation;
mod fields;
pub mod memory;
mod task_actions;
mod trash_actions;
mod tree_actions;

pub use trash_actions::{TrashFile, TrashManifest, TrashTargets};

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use basa_core::commands::{self, Command, PageFiles, Planned};
use basa_core::envelope;
use basa_core::frontmatter::split_frontmatter_bytes;
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::IndexResolver;
use basa_core::merge::{self, MergeResult};
use basa_core::model::{PageId, PageKind, PageMeta};
use basa_core::ops::{
    Change, OnConflict, Outcome, RejectCode, Revision, Snapshot, WriteOutcome, WriteRequest,
    revision_of,
};
use basa_core::tree;
use basa_core::vault_paths;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

use crate::journal::unix_ms;
use crate::session::{PageRef, Vault, VaultError};
use crate::versions::APP_WRITER;
use crate::{ops, os_random};

/// The writer of the assistant's own writes, so that they show in the Inbox.
pub const ASSISTANT_WRITER: &str = "basa-agent";

const FOLDER: &str = "assistant";
const CONFIG: &str = "assistant/config.json";
const UPKEEP: &str = "assistant/upkeep.json";
const EDITS: &str = "assistant/edits";
/// An undone edit, which has nothing left to undo, is kept this long.
const KEEP_UNDONE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// The layout of the edit record; older files read with the newer fields empty.
const RECORD_VERSION: u8 = 2;
/// How many declined suggestions per page are remembered, so that upkeep does not repeat them.
const KEEP_DECLINED: usize = 10;

#[derive(Debug)]
pub enum AssistantError {
    /// No edit has this id.
    EditNotFound(String),
    /// The page moved on in a way the edit does not fit; nothing was written.
    Stale(String),
    /// The edit cannot be made at all; nothing was written.
    Refused(String),
    Vault(VaultError),
}

impl From<VaultError> for AssistantError {
    fn from(error: VaultError) -> Self {
        AssistantError::Vault(error)
    }
}

impl std::fmt::Display for AssistantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AssistantError::EditNotFound(id) => write!(f, "There is no edit {id}."),
            AssistantError::Stale(message) | AssistantError::Refused(message) => {
                f.write_str(message)
            }
            AssistantError::Vault(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for AssistantError {}

type Result<T, E = AssistantError> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    OpenAiCompatible,
    Codex,
    ClaudeCode,
    Omp,
    Pi,
    CustomAcp,
    CustomCli,
}

/// A program the person entered. Its arguments are separate and never go through a shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomProgram {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
}

/// The model the person chose. A key is never part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub provider: Provider,
    pub base_url: String,
    pub model: String,
    /// For `CustomAcp` and `CustomCli`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CustomProgram>,
    /// The program is used only while Orca offers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_orca: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Asked for in a conversation: saved first, reviewed afterwards.
    Conversation,
    /// Found by upkeep: saved only when the person accepts it.
    Upkeep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditState {
    Proposed,
    /// Accepting started and is not known to have finished.
    Applying,
    Applied,
    /// Undoing started and is not known to have finished.
    Undoing,
    Undone,
}

/// Where a new page goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Top,
    Under(PageId),
    /// Under the top-level page with this title, which is made with the new page when the vault has none.
    Section(String),
}

/// Non-text actions are always proposals. Their inverse uses the same guarded operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Rename {
        from: String,
        to: String,
        parent: Option<PageId>,
        path: String,
        applied_path: Option<String>,
    },
    Move {
        from: Option<PageId>,
        to: Option<PageId>,
        path: String,
        applied_path: Option<String>,
    },
    Properties {
        schema: Option<Revision>,
    },
    PersonalTask,
    /// The page and everything under it go to the Trash.
    Trash {
        manifest: TrashManifest,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    #[serde(default)]
    pub version: u8,
    pub id: String,
    /// The edited page, or the id a page that does not exist yet will get.
    pub page_id: PageId,
    pub title: String,
    pub summary: String,
    pub model: String,
    pub origin: Origin,
    pub state: EditState,
    pub t_ms: u64,
    pub seen: bool,
    /// The edit makes a new page there.
    pub creates: Option<Place>,
    #[serde(default)]
    pub action: Option<Action>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Parent path shown when the proposal was made, not a path supplied by a model.
    #[serde(default)]
    pub destination: Option<String>,
    /// The page's whole text before the edit; empty for a new page.
    pub before: String,
    /// The page's whole text after it. For a new page that is not made yet, its body.
    pub after: String,
    pub old_revision: Option<Revision>,
    pub new_revision: Option<Revision>,
    /// The logical turn the edit came from.
    #[serde(default)]
    pub turn: Option<String>,
    /// Why an interrupted action needs the person.
    #[serde(default)]
    pub attention: Option<String>,
    /// Hidden from the Inbox's list; the record and its undo stay.
    #[serde(default)]
    pub cleared: bool,
    /// When the state last changed, 0 in older records.
    #[serde(default)]
    pub updated_ms: u64,
}

/// A record that is damaged or was written by something else. It is reported and left in place until the person
/// clears it, which renames it aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableEdit {
    pub id: String,
    pub reason: String,
    /// When the file was last written.
    pub t_ms: u64,
}

/// What an edit does to the page as it is now, for the person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub before: String,
    pub after: String,
    /// Why the edit cannot be accepted, or undone, on the page as it is now.
    pub problem: Option<String>,
}

/// One change to a page's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextChange {
    /// Replaces `find`, which must be in the body exactly once.
    Replace {
        find: String,
        replace: String,
    },
    Append {
        text: String,
    },
}

/// Where a change came from, for the edit's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub origin: Origin,
    pub model: String,
    pub summary: String,
    /// The request the change came from. A repeated proposal within it reuses the pending one.
    pub turn: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Vault,
    /// A page and everything under it.
    Folder(PageId),
    /// One page alone.
    Page(PageId),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Upkeep {
    vault: bool,
    folders: BTreeMap<PageId, bool>,
    pages: BTreeMap<PageId, bool>,
    /// The revision of each page upkeep last looked at.
    reviewed: BTreeMap<PageId, Revision>,
    /// Summaries of the suggestions the person turned down.
    declined: BTreeMap<PageId, Vec<String>>,
}

/// One turn of a conversation, to be saved word for word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub by_person: bool,
    pub text: String,
}

/// `before` with `changes` made to its body, in order. The frontmatter is out of reach: text the changes look for is
/// searched for in the body only, and a result that would alter the frontmatter is refused.
pub fn change_text(before: &str, changes: &[TextChange]) -> Result<String, String> {
    let front = split_frontmatter_bytes(before.as_bytes());
    let start = front.as_ref().map_or(0, |range| range.end);
    let mut body = before[start..].to_owned();
    let crlf = body.contains("\r\n");
    let line_ends = |text: &str| {
        let text = text.replace("\r\n", "\n");
        if crlf {
            text.replace('\n', "\r\n")
        } else {
            text
        }
    };
    for change in changes {
        match change {
            TextChange::Replace { find, replace } => {
                let find = line_ends(find);
                if find.trim().is_empty() {
                    return Err("the text to replace is empty".to_owned());
                }
                let mut places = body.match_indices(&find).map(|(at, _)| at);
                let Some(at) = places.next() else {
                    return Err(format!("the page does not contain {:?}", excerpt(&find)));
                };
                if places.next().is_some() {
                    return Err(format!(
                        "the page contains {:?} more than once",
                        excerpt(&find)
                    ));
                }
                body.replace_range(at..at + find.len(), &line_ends(replace));
            }
            TextChange::Append { text } => {
                let text = line_ends(text);
                let text = text.trim_matches(['\r', '\n']);
                if text.trim().is_empty() {
                    return Err("the text to add is empty".to_owned());
                }
                let end = if crlf { "\r\n" } else { "\n" };
                body.truncate(body.trim_end().len());
                if !body.is_empty() {
                    body.push_str(end);
                    body.push_str(end);
                }
                body.push_str(text);
                body.push_str(end);
            }
        }
    }
    let after = format!("{}{body}", &before[..start]);
    if split_frontmatter_bytes(after.as_bytes()) != front {
        return Err("the change would alter the page's properties".to_owned());
    }
    Ok(after)
}

fn excerpt(text: &str) -> String {
    let mut out: String = text.chars().take(80).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

fn text_of(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes)
        .map_err(|_| AssistantError::Refused("This page is not UTF-8 text.".to_owned()))
}

/// The error of a coordinated write that did not land.
fn refused(outcome: &WriteOutcome) -> AssistantError {
    let message = outcome.message.clone();
    if outcome.outcome == Outcome::Conflict || outcome.code == Some(RejectCode::Conflict) {
        AssistantError::Stale(
            "This part of the page has changed since. Nothing was overwritten.".to_owned(),
        )
    } else {
        AssistantError::Refused(message.unwrap_or_else(|| "The change was refused.".to_owned()))
    }
}

impl Vault {
    fn assistant_io(&self, rel: &str, source: io::Error) -> AssistantError {
        AssistantError::Vault(VaultError::Io {
            path: self.state_dir().join(rel),
            source,
        })
    }

    fn assistant_load<T: DeserializeOwned>(&self, rel: &str) -> Result<Option<T>> {
        match fs::read(self.state_dir().join(rel)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| self.assistant_io(rel, io::Error::other(e))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(self.assistant_io(rel, e)),
        }
    }

    fn assistant_store<T: Serialize>(&self, rel: &str, value: &T) -> Result<()> {
        let state = self.state_dir();
        let folder = Path::new(rel).parent().unwrap_or(Path::new(FOLDER));
        serde_json::to_vec(value)
            .map_err(io::Error::other)
            .and_then(|bytes| {
                fs::create_dir_all(state.join(folder))?;
                ops::write_atomic(state, rel, &bytes)
            })
            .map_err(|e| self.assistant_io(rel, e))
    }

    fn assistant_remove(&self, rel: &str) -> Result<()> {
        match fs::remove_file(self.state_dir().join(rel)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(self.assistant_io(rel, e)),
        }
    }

    /// The chosen model, or `None` while the assistant is off.
    pub fn assistant_config(&self) -> Result<Option<Config>> {
        self.assistant_load(CONFIG)
    }

    pub fn set_assistant_config(&mut self, config: Option<&Config>) -> Result<()> {
        match config {
            Some(config) => self.assistant_store(CONFIG, config),
            None => self.assistant_remove(CONFIG),
        }
    }

    // ----- edits -----

    fn edit_file(id: &str) -> Result<String> {
        // the id becomes a file name
        if basa_core::page_file::is_valid_id(id) {
            Ok(format!("{EDITS}/{id}.json"))
        } else {
            Err(AssistantError::EditNotFound(id.to_owned()))
        }
    }

    pub fn assistant_edit(&self, id: &str) -> Result<Edit> {
        self.assistant_load(&Self::edit_file(id)?)?
            .ok_or_else(|| AssistantError::EditNotFound(id.to_owned()))
    }

    fn save_edit(&self, edit: &Edit) -> Result<()> {
        self.assistant_store(&Self::edit_file(&edit.id)?, edit)
    }

    /// The edits of `page`, or all of them, newest first.
    pub fn assistant_edits(&self, page: Option<&str>) -> Result<Vec<Edit>> {
        let mut edits = self.assistant_records()?.0;
        if let Some(page) = page {
            edits.retain(|edit| edit.page_id == page);
        }
        Ok(edits)
    }

    /// Every edit, newest first, and the records that cannot be read. One damaged file hides only itself.
    pub fn assistant_records(&self) -> Result<(Vec<Edit>, Vec<UnreadableEdit>)> {
        let (mut edits, mut unreadable) = (Vec::new(), Vec::new());
        let entries = match fs::read_dir(self.state_dir().join(EDITS)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((edits, unreadable)),
            Err(e) => return Err(self.assistant_io(EDITS, e)),
        };
        for entry in entries {
            let name = entry.map_err(|e| self.assistant_io(EDITS, e))?.file_name();
            // anything else is the temporary file of a write in progress
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            let Ok(file) = Self::edit_file(id) else {
                continue;
            };
            match self.assistant_load::<Edit>(&file) {
                Ok(Some(edit)) => edits.push(edit),
                Ok(None) => {}
                Err(error) => unreadable.push(UnreadableEdit {
                    id: id.to_owned(),
                    reason: error.to_string(),
                    t_ms: fs::metadata(self.state_dir().join(&file))
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_millis() as u64),
                }),
            }
        }
        edits.sort_by(|a, b| b.t_ms.cmp(&a.t_ms).then_with(|| a.id.cmp(&b.id)));
        unreadable.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((edits, unreadable))
    }

    /// The page an edit may touch: live, with a file.
    fn editable(&self, id: &str) -> Result<&PageMeta> {
        let index = self.index();
        let page = index
            .state
            .pages
            .get(id)
            .ok_or_else(|| AssistantError::Stale("This page no longer exists.".to_owned()))?;
        if page.trashed_at.is_some() || vault_paths::is_in_trash(&page.path) {
            return Err(AssistantError::Stale(
                "This page is in the trash.".to_owned(),
            ));
        }
        if index.folder_only.contains(id) {
            return Err(AssistantError::Refused(
                "This folder has no page to edit.".to_owned(),
            ));
        }
        Ok(page)
    }

    /// The page's text and revision, for the model to read. A page that opens read-only is refused, and so is a file
    /// that another page has taken since the index was built: the access that was given is for `id`.
    pub fn assistant_read(&self, id: &str) -> Result<(String, Revision)> {
        let page = self.editable(id)?;
        let (stored, scanned) = (page.id_stored, self.scanned_revision(&page.path));
        let read = self.read_page(&PageRef::Id(id.to_owned()))?;
        let same = if stored {
            let front = read.page.frontmatter.as_ref();
            front
                .and_then(|front| front.get("id")?.as_str())
                .map(str::trim)
                == Some(id)
        } else {
            scanned == Some(&read.revision)
        };
        if !same {
            return Err(AssistantError::Stale(
                "This page's file changed. Try again.".to_owned(),
            ));
        }
        if read.read_only.is_some() {
            return Err(AssistantError::Refused(
                "This page is read-only.".to_owned(),
            ));
        }
        Ok((text_of(read.bytes)?, read.revision))
    }

    fn new_edit(&self, page_id: PageId, title: String, source: Source) -> Result<Edit> {
        let now = unix_ms();
        for old in self.assistant_edits(None)? {
            if old.state == EditState::Undone
                && old.updated_ms.max(old.t_ms).saturating_add(KEEP_UNDONE_MS) < now
            {
                self.assistant_remove(&Self::edit_file(&old.id)?)?;
            }
        }
        Ok(Edit {
            version: RECORD_VERSION,
            id: os_random::id(16).map_err(|e| self.assistant_io(EDITS, e))?,
            page_id,
            title,
            summary: source.summary,
            model: source.model,
            origin: source.origin,
            state: EditState::Proposed,
            t_ms: now,
            seen: false,
            creates: None,
            action: None,
            warnings: Vec::new(),
            destination: None,
            before: String::new(),
            after: String::new(),
            old_revision: None,
            new_revision: None,
            turn: source.turn,
            attention: None,
            cleared: false,
            updated_ms: now,
        })
    }

    /// Records a change from `before`, the text the model read, to `after`. Nothing in the vault changes.
    pub fn propose_change(
        &mut self,
        page: &PageId,
        before: String,
        after: String,
        source: Source,
    ) -> Result<Edit> {
        let meta = self.editable(page)?;
        if before == after {
            return Err(AssistantError::Refused(
                "The change leaves the page as it is.".to_owned(),
            ));
        }
        let parsed = envelope::parse_page(
            after.as_bytes(),
            &IndexResolver::new(self.index(), vault_paths::dirname(&meta.path)),
            envelope::LIMITS,
        );
        if parsed.read_only.is_some() {
            return Err(AssistantError::Refused(
                "The changed page could no longer be edited.".to_owned(),
            ));
        }
        let title = meta.display_title().to_owned();
        let mut edit = self.new_edit(page.clone(), title, source)?;
        edit.old_revision = Some(revision_of(before.as_bytes()));
        edit.before = before;
        edit.after = after;
        self.save_proposal(edit)
    }

    /// Records a new page with `body`. Nothing in the vault changes.
    pub fn propose_page(
        &mut self,
        title: &str,
        place: Place,
        body: &str,
        source: Source,
    ) -> Result<Edit> {
        let title = commands::normalize_title(title);
        if title.is_empty() {
            return Err(AssistantError::Refused(
                "The new page has no title.".to_owned(),
            ));
        }
        let body = change_text(
            "",
            &[TextChange::Append {
                text: body.to_owned(),
            }],
        )
        .map_err(AssistantError::Refused)?;
        let id = os_random::id(16).map_err(|e| self.assistant_io(EDITS, e))?;
        let mut edit = self.new_edit(id, title, source)?;
        edit.destination = Some(self.destination(&place)?);
        edit.creates = Some(place);
        edit.after = body;
        self.save_proposal(edit)
    }

    fn destination(&self, place: &Place) -> Result<String> {
        match place {
            Place::Top => Ok("Workspace root".into()),
            Place::Section(name) => Ok(name.clone()),
            Place::Under(id) => self
                .index()
                .state
                .pages
                .get(id)
                .filter(|page| !vault_paths::is_in_trash(&page.path))
                .map(|page| page.path.clone())
                .ok_or_else(|| AssistantError::Stale("The destination no longer exists.".into())),
        }
    }

    fn action_problem(&self, edit: &Edit) -> Result<Option<String>> {
        match edit.state {
            EditState::Undone => return Ok(None),
            EditState::Applying | EditState::Undoing => return Ok(edit.attention.clone()),
            EditState::Proposed | EditState::Applied => {}
        }
        match &edit.action {
            Some(Action::PersonalTask) => self.task_problem(edit),
            Some(Action::Properties { .. }) => self.fields_problem(edit),
            Some(Action::Move { .. } | Action::Rename { .. }) => self.tree_problem(edit),
            Some(Action::Trash { .. }) => self.trash_problem(edit),
            None => {
                if edit.state == EditState::Proposed
                    && let (Some(place), Some(path)) = (&edit.creates, &edit.destination)
                {
                    match self.destination(place) {
                        Ok(current) if current != *path => {
                            return Ok(Some("The destination has moved.".into()));
                        }
                        Err(AssistantError::Stale(problem)) => return Ok(Some(problem)),
                        Err(error) => return Err(error),
                        _ => {}
                    }
                }
                Ok(None)
            }
        }
    }

    /// Writes a new page through the ordinary creation plan, with `front` added to its frontmatter.
    fn create_with_body(
        &mut self,
        id: &PageId,
        title: &str,
        parent_id: Option<PageId>,
        front: &Map<String, serde_json::Value>,
        body: &str,
    ) -> Result<Revision> {
        if let Some(parent) = &parent_id {
            let live = self
                .index()
                .state
                .pages
                .get(parent)
                .is_some_and(|page| !vault_paths::is_in_trash(&page.path));
            if !live {
                return Err(AssistantError::Stale(
                    "The page this one belongs under no longer exists.".to_owned(),
                ));
            }
        }
        let command = Command::PageCreate {
            id: id.clone(),
            parent_id,
            now: unix_ms() as f64,
            title: Some(title.to_owned()),
            kind: None,
            database: None,
            index: None,
            properties: None,
        };
        let mut plan = commands::plan(&self.index().state, &PageFiles::default(), &command)
            .map_err(|e| AssistantError::Refused(e.message))?;
        let Some(Planned::Write(mut write)) = plan.pop() else {
            return Err(AssistantError::Refused(
                "The page cannot be made.".to_owned(),
            ));
        };
        let Change::Replace { bytes } = &mut write.change else {
            return Err(AssistantError::Refused(
                "The page cannot be made.".to_owned(),
            ));
        };
        if !front.is_empty() {
            *bytes = patch_frontmatter(&*bytes, front).bytes;
        }
        bytes.extend_from_slice(body.as_bytes());
        ASSISTANT_WRITER.clone_into(&mut write.writer);
        write.on_conflict = OnConflict::Reject;
        let outcome = self.write(write);
        match (outcome.outcome, &outcome.revision) {
            (Outcome::Applied | Outcome::Merged, Some(revision)) => Ok(revision.clone()),
            _ => Err(refused(&outcome)),
        }
    }

    /// The change of an accepted edit; returns every page it wrote.
    fn perform(&mut self, edit: &mut Edit) -> Result<Vec<PageId>> {
        let mut wrote = vec![edit.page_id.clone()];
        if edit.action == Some(Action::PersonalTask) {
            self.apply_task(edit, false)?;
            wrote.clear();
        } else if matches!(
            edit.action,
            Some(Action::Move { .. } | Action::Rename { .. })
        ) {
            wrote = self.apply_tree(edit, false)?;
        } else if matches!(edit.action, Some(Action::Trash { .. })) {
            wrote = self.apply_trash(edit)?;
        } else if let Some(place) = edit.creates.clone() {
            // Recovery settles a creation of this proposal; a page with its id here cannot be taken for one, or
            // Undo could remove what was written in it since.
            if self.index().state.pages.contains_key(&edit.page_id) {
                return Err(AssistantError::Refused(
                    "A page from this suggestion already exists. Check it instead.".to_owned(),
                ));
            }
            let parent = match place {
                Place::Top => None,
                Place::Under(id) => Some(id),
                Place::Section(title) => {
                    let (id, made) = self.top_page(&title)?;
                    if made {
                        wrote.push(id.clone());
                    }
                    Some(id)
                }
            };
            let revision = self.create_with_body(
                &edit.page_id,
                &edit.title,
                parent,
                &Map::new(),
                &edit.after,
            )?;
            // The revision the write made, not a later read: someone may have written in the page already.
            if let Some(bytes) = self.read_revision(&revision) {
                edit.after = text_of(bytes)?;
            }
            edit.new_revision = Some(revision);
        } else {
            let path = self.editable(&edit.page_id)?.path.clone();
            // the base store may have dropped the revision the model read
            let base = self
                .retain(edit.before.as_bytes())
                .map_err(|e| self.assistant_io("base", e))?;
            let outcome = self.write(WriteRequest {
                path,
                base: Some(base.clone()),
                change: Change::Replace {
                    bytes: edit.after.clone().into_bytes(),
                },
                writer: ASSISTANT_WRITER.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::Always,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            });
            let (Outcome::Applied | Outcome::Merged, Some(revision)) =
                (outcome.outcome, &outcome.revision)
            else {
                return Err(refused(&outcome));
            };
            // A merge also holds what the person wrote meanwhile: the edit is only the step from the file the write
            // found to the one it left.
            if !outcome.noop {
                let old = outcome.against.clone().unwrap_or(base);
                for (text, revision) in [(&mut edit.before, &old), (&mut edit.after, revision)] {
                    let bytes = self.read_revision(revision).ok_or_else(|| {
                        AssistantError::Vault(VaultError::NotFound(format!("revision {revision}")))
                    })?;
                    *text = text_of(bytes)?;
                }
                edit.old_revision = Some(old);
            }
            // A file that already held the change can hold more. Undo takes out this edit's step only, not all that
            // stands between the page the model read and the file.
            edit.new_revision = Some(if outcome.noop {
                self.retain(edit.after.as_bytes())
                    .map_err(|e| self.assistant_io("base", e))?
            } else {
                revision.clone()
            });
        }
        Ok(wrote)
    }

    /// Takes an applied edit out and keeps what was written after it. Undoing a new page moves it to the trash, and
    /// only while nobody has worked on it; undoing a move to the trash puts exactly that move back.
    fn revert(&mut self, edit: &mut Edit) -> Result<Vec<PageId>> {
        Ok(match edit.action {
            Some(Action::PersonalTask) => {
                self.apply_task(edit, true)?;
                Vec::new()
            }
            Some(Action::Move { .. } | Action::Rename { .. }) => self.apply_tree(edit, true)?,
            Some(Action::Trash { .. }) => self.restore_trash(edit)?,
            _ => {
                self.undo_page(edit)?;
                vec![edit.page_id.clone()]
            }
        })
    }

    fn undo_page(&mut self, edit: &Edit) -> Result<()> {
        let new = edit
            .new_revision
            .clone()
            .ok_or_else(|| AssistantError::Refused("The saved revision is missing.".into()))?;
        let outcome = if edit.creates.is_some() {
            if let Some(problem) = self.creation_problem(edit)? {
                return Err(AssistantError::Stale(problem));
            }
            let path = self.editable(&edit.page_id)?.path.clone();
            self.write(WriteRequest {
                path,
                base: Some(new),
                change: Change::Trash,
                writer: APP_WRITER.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::Always,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            })
        } else {
            self.editable(&edit.page_id)?;
            for text in [&edit.before, &edit.after] {
                self.retain(text.as_bytes())
                    .map_err(|e| self.assistant_io("base", e))?;
            }
            self.revert_change(
                &edit.page_id,
                edit.old_revision.as_deref(),
                &new,
                APP_WRITER,
            )
        };
        if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
            return Err(refused(&outcome));
        }
        Ok(())
    }

    /// Why the page an edit made cannot be taken back.
    fn creation_problem(&self, edit: &Edit) -> Result<Option<String>> {
        let (_, revision) = self.assistant_read(&edit.page_id)?;
        let pages = &self.index().state.pages;
        Ok(if Some(&revision) != edit.new_revision.as_ref() {
            Some("This page has changed since it was made. Move it to the trash yourself.".into())
        } else if !tree::children_of(pages, Some(&edit.page_id), false).is_empty() {
            Some("This page has subpages. Move it to the trash yourself.".into())
        } else {
            None
        })
    }

    /// What accepting `edit` would do to the page now; for an edit already made, what it did.
    pub fn review_edit(&self, edit: &Edit) -> Result<Review> {
        let review = |problem| Review {
            before: edit.before.clone(),
            after: edit.after.clone(),
            problem,
        };
        if edit.attention.is_some() {
            return Ok(review(edit.attention.clone()));
        }
        if edit.action.is_some()
            || matches!(
                edit.state,
                EditState::Applying | EditState::Undoing | EditState::Undone
            )
            || (edit.creates.is_some() && edit.state == EditState::Proposed)
        {
            return Ok(review(self.action_problem(edit)?));
        }
        let now = match self.assistant_read(&edit.page_id) {
            Ok((text, _)) => text,
            Err(AssistantError::Stale(problem) | AssistantError::Refused(problem)) => {
                return Ok(review(Some(problem)));
            }
            Err(error) => return Err(error),
        };
        if edit.creates.is_some() {
            return Ok(review(self.creation_problem(edit)?));
        }
        let (from, to) = match edit.state {
            EditState::Proposed => (&edit.before, &edit.after),
            _ => (&edit.after, &edit.before),
        };
        if now == *from {
            return Ok(review(None));
        }
        let path = &self.editable(&edit.page_id)?.path;
        Ok(match self.merged(path, from, &now, to) {
            Some(after) if edit.state == EditState::Proposed => Review {
                before: now,
                after,
                problem: None,
            },
            Some(_) => review(None),
            None => review(Some(
                "This part of the page has changed since. Nothing was overwritten.".to_owned(),
            )),
        })
    }

    /// `base -> theirs` on top of `ours`, or `None` where they overlap.
    fn merged(&self, path: &str, base: &str, ours: &str, theirs: &str) -> Option<String> {
        let resolver = IndexResolver::new(self.index(), vault_paths::dirname(path));
        let [base_page, our_page, their_page] = [base, ours, theirs]
            .map(|text| envelope::parse_page(text.as_bytes(), &resolver, envelope::LIMITS));
        let merged = merge::merge(
            &merge::Version {
                bytes: base.as_bytes(),
                page: &base_page,
            },
            &merge::Version {
                bytes: ours.as_bytes(),
                page: &our_page,
            },
            &merge::Version {
                bytes: theirs.as_bytes(),
                page: &their_page,
            },
        );
        match merged {
            MergeResult::Clean { bytes } => String::from_utf8(bytes).ok(),
            MergeResult::Conflict { .. } => None,
        }
    }

    // ----- upkeep -----

    fn upkeep(&self) -> Result<Upkeep> {
        Ok(self.assistant_load(UPKEEP)?.unwrap_or_default())
    }

    /// The switches the person has set, the vault's first. Those of pages that are gone are left out.
    pub fn upkeep_rules(&self) -> Result<Vec<(Scope, bool)>> {
        let upkeep = self.upkeep()?;
        let pages = &self.index().state.pages;
        let mut rules = Vec::new();
        if upkeep.vault {
            rules.push((Scope::Vault, true));
        }
        for (rules_of, scope) in [
            (upkeep.folders, Scope::Folder as fn(PageId) -> Scope),
            (upkeep.pages, Scope::Page),
        ] {
            rules.extend(
                rules_of
                    .into_iter()
                    .filter(|(id, _)| pages.contains_key(id))
                    .map(|(id, on)| (scope(id), on)),
            );
        }
        Ok(rules)
    }

    /// Turns upkeep on or off for `scope`; `None` goes back to what is above it.
    pub fn set_upkeep(&mut self, scope: Scope, on: Option<bool>) -> Result<()> {
        let mut upkeep = self.upkeep()?;
        let (rules, id) = match scope {
            Scope::Vault => {
                upkeep.vault = on == Some(true);
                return self.assistant_store(UPKEEP, &upkeep);
            }
            Scope::Folder(id) => (&mut upkeep.folders, id),
            Scope::Page(id) => (&mut upkeep.pages, id),
        };
        if !self.index().state.pages.contains_key(&id) {
            return Err(AssistantError::Vault(VaultError::NotFound(id)));
        }
        match on {
            Some(on) => rules.insert(id, on),
            None => rules.remove(&id),
        };
        self.assistant_store(UPKEEP, &upkeep)
    }

    fn upkeep_covers(&self, upkeep: &Upkeep, id: &str) -> bool {
        let pages = &self.index().state.pages;
        let Some(page) = pages.get(id) else {
            return false;
        };
        if page.trashed_at.is_some() || vault_paths::is_in_trash(&page.path) {
            return false;
        }
        // the nearest switch decides; without one, the vault's, which is off until turned on
        upkeep
            .pages
            .get(id)
            .or_else(|| upkeep.folders.get(id))
            .or_else(|| {
                tree::ancestors_of(pages, id)
                    .into_iter()
                    .find_map(|above| upkeep.folders.get(&above.id))
            })
            .copied()
            .unwrap_or(upkeep.vault)
    }

    pub fn upkeep_on(&self, id: &str) -> Result<bool> {
        Ok(self.upkeep_covers(&self.upkeep()?, id))
    }

    /// The pages upkeep has not looked at since they last changed: notes only, no templates, and no page that still has
    /// a suggestion waiting.
    pub fn upkeep_due(&self) -> Result<Vec<PageId>> {
        let upkeep = self.upkeep()?;
        if !upkeep.vault
            && !upkeep
                .folders
                .values()
                .chain(upkeep.pages.values())
                .any(|on| *on)
        {
            return Ok(Vec::new());
        }
        let waiting: Vec<PageId> = self
            .assistant_edits(None)?
            .into_iter()
            .filter(|edit| edit.origin == Origin::Upkeep && edit.state == EditState::Proposed)
            .map(|edit| edit.page_id)
            .collect();
        let index = self.index();
        let pages = &index.state.pages;
        Ok(tree::live_pages(pages)
            .into_iter()
            .filter(|page| matches!(page.kind, PageKind::Page | PageKind::Journal))
            .filter(|page| !index.folder_only.contains(&page.id))
            .filter(|page| self.upkeep_covers(&upkeep, &page.id))
            .filter(|page| {
                self.scanned_revision(&page.path)
                    .is_some_and(|now| upkeep.reviewed.get(&page.id) != Some(now))
            })
            .filter(|page| !waiting.contains(&page.id))
            .filter(|page| {
                !tree::ancestors_of(pages, &page.id)
                    .iter()
                    .any(|above| above.kind == PageKind::Templates)
            })
            .map(|page| page.id.clone())
            .collect())
    }

    /// The suggestions for `page` the person turned down.
    pub fn upkeep_declined(&self, page: &str) -> Result<Vec<String>> {
        Ok(self.upkeep()?.declined.remove(page).unwrap_or_default())
    }

    /// Upkeep has looked at `page` as it was at `revision`.
    pub fn mark_reviewed(&mut self, page: &PageId, revision: Revision) -> Result<()> {
        let mut upkeep = self.upkeep()?;
        upkeep.reviewed.insert(page.clone(), revision);
        self.assistant_store(UPKEEP, &upkeep)
    }

    /// Accepting or undoing a suggestion is not a reason to look at the page again.
    fn settle_upkeep(&mut self, edit: &Edit) -> Result<()> {
        if edit.origin != Origin::Upkeep {
            return Ok(());
        }
        let (_, revision) = self.assistant_read(&edit.page_id)?;
        self.mark_reviewed(&edit.page_id, revision)
    }

    // ----- saved conversations -----

    /// The live top-level page titled `title`, made when the vault has none, and whether it was made.
    fn top_page(&mut self, title: &str) -> Result<(PageId, bool)> {
        let found = tree::live_pages(&self.index().state.pages)
            .into_iter()
            .find(|page| page.parent_id.is_none() && page.display_title() == title)
            .map(|page| page.id.clone());
        if let Some(id) = found {
            return Ok((id, false));
        }
        let id = os_random::id(16).map_err(|e| self.assistant_io(EDITS, e))?;
        self.create_with_body(&id, title, None, &Map::new(), "")?;
        Ok((id, true))
    }

    /// The title of the page `conversation` is, or would be, saved in, for a link to it.
    pub fn conversation_title(&self, conversation: &str, date: &str, first: &str) -> String {
        let pages = &self.index().state.pages;
        if let Some(page) = pages.get(&conversation_page(conversation)) {
            return page.display_title().to_owned();
        }
        // The title is also the text of links to the page and its file name, so it holds nothing either one reads
        // as syntax.
        let question: String = first
            .chars()
            .map(|c| if "[]|#^".contains(c) { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        let title = vault_paths::safe_file_name(format!("{date} {question}").trim(), 120);
        let taken = |title: &str| {
            pages
                .values()
                .any(|page| page.display_title().eq_ignore_ascii_case(title))
        };
        if !taken(&title) {
            return title;
        }
        (2..)
            .map(|n| format!("{title} {n}"))
            .find(|title| !taken(title))
            .unwrap_or(title)
    }

    /// Saves a conversation word for word in a page under Sources, one heading with a block id per turn. Turns saved
    /// before are left alone, so a repeat only adds what is new. Returns the page and every page this wrote.
    pub fn save_conversation(
        &mut self,
        conversation: &str,
        date: &str,
        model: &str,
        turns: &[Turn],
    ) -> Result<(PageId, Vec<PageId>)> {
        let Some(first) = turns.first() else {
            return Err(AssistantError::Refused(
                "There is no conversation to save.".to_owned(),
            ));
        };
        let id = conversation_page(conversation);
        if self.index().state.pages.contains_key(&id) {
            let (before, base) = self.assistant_read(&id)?;
            let saved = before
                .lines()
                .filter_map(|line| {
                    line.strip_prefix("## ")?
                        .split_once(" ^turn-")?
                        .1
                        .parse()
                        .ok()
                })
                .max()
                .map_or(0, |last: usize| last + 1);
            if saved >= turns.len() {
                return Ok((id, Vec::new()));
            }
            let text = turns_text(turns, saved);
            let after = change_text(&before, &[TextChange::Append { text }])
                .map_err(AssistantError::Refused)?;
            let outcome = self.write(WriteRequest {
                path: self.editable(&id)?.path.clone(),
                base: Some(base),
                change: Change::Replace {
                    bytes: after.into_bytes(),
                },
                writer: ASSISTANT_WRITER.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            });
            if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
                return Err(refused(&outcome));
            }
            return Ok((id.clone(), vec![id]));
        }
        let title = self.conversation_title(conversation, date, &first.text);
        let (sources, made) = self.top_page("Sources")?;
        let front = [
            ("source_app", json!("basa")),
            ("source_model", json!(model)),
            ("captured", json!(date)),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        self.create_with_body(
            &id,
            &title,
            Some(sources.clone()),
            &front,
            &turns_text(turns, 0),
        )?;
        let mut wrote = vec![id.clone()];
        if made {
            wrote.push(sources);
        }
        Ok((id, wrote))
    }
}

/// The page id of a saved conversation: the same for the same conversation, so saving again finds the page.
fn conversation_page(conversation: &str) -> PageId {
    revision_of(format!("conversation:{conversation}").as_bytes())[..16].to_owned()
}

fn turns_text(turns: &[Turn], from: usize) -> String {
    turns
        .iter()
        .enumerate()
        .skip(from)
        .map(|(index, turn)| {
            let who = if turn.by_person { "You" } else { "Basa" };
            format!("## {who} ^turn-{index}\n\n{}\n\n", turn.text.trim())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::OpenOptions;

    fn open(files: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("vault")).unwrap();
        for (path, text) in files {
            let file = root.path().join("vault").join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let vault = reopen(&root);
        (root, vault)
    }

    fn reopen(root: &tempfile::TempDir) -> Vault {
        Vault::open(
            &root.path().join("vault"),
            OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap()
    }

    fn source(origin: Origin) -> Source {
        Source {
            turn: None,
            origin,
            model: "test".into(),
            summary: "Reword".into(),
        }
    }

    /// A proposal to replace `find` with `replace` on the page as it is now.
    fn propose(vault: &mut Vault, origin: Origin, find: &str, replace: &str) -> Edit {
        let id = "note".to_owned();
        let (before, _) = vault.assistant_read(&id).unwrap();
        let after = change_text(
            &before,
            &[TextChange::Replace {
                find: find.into(),
                replace: replace.into(),
            }],
        )
        .unwrap();
        vault
            .propose_change(&id, before, after, source(origin))
            .unwrap()
    }

    /// The person's own edit, as another program or the editor makes it.
    fn type_in(root: &tempfile::TempDir, vault: &mut Vault, find: &str, replace: &str) {
        let file = root.path().join("vault/Note.md");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(find), "{text}");
        fs::write(&file, text.replace(find, replace)).unwrap();
        vault.refresh(&["Note.md".into()], &[]);
    }

    fn text(root: &tempfile::TempDir) -> String {
        fs::read_to_string(root.path().join("vault/Note.md")).unwrap()
    }

    const NOTE: &str = "---\nid: \"note\"\n---\nfirst\n\nmiddle\n\nlast\n";

    #[test]
    fn undo_of_an_edit_the_page_already_held_keeps_what_was_typed_with_it() {
        let (root, mut vault) = open(&[("Note.md", NOTE)]);
        let edit = propose(&mut vault, Origin::Conversation, "first", "FIRST");
        type_in(&root, &mut vault, "first", "FIRST");
        type_in(&root, &mut vault, "last", "last\n\ntyped by hand");
        vault.apply_edit(&edit.id, true).unwrap();
        vault.undo_edit(&edit.id).unwrap();
        let after = text(&root);
        assert!(
            after.contains("first\n") && after.contains("typed by hand"),
            "{after}"
        );
    }

    #[test]
    fn an_edit_keeps_what_was_typed_meanwhile_and_undo_keeps_what_came_after() {
        let (root, mut vault) = open(&[("Note.md", NOTE)]);
        let edit = propose(&mut vault, Origin::Conversation, "first", "FIRST");
        type_in(&root, &mut vault, "last", "last, typed");
        let applied = vault.apply_edit(&edit.id, false).unwrap().0;
        assert!(text(&root).contains("FIRST") && text(&root).contains("last, typed"));
        // the person's words are not part of the edit
        assert!(applied.before.contains("last, typed"));

        type_in(&root, &mut vault, "middle", "middle, later");
        vault.undo_edit(&edit.id).unwrap();
        let after = text(&root);
        assert!(after.contains("first\n"), "{after}");
        assert!(after.contains("middle, later") && after.contains("last, typed"));
    }

    #[test]
    fn an_edit_of_text_that_changed_meanwhile_writes_nothing_and_stays_a_proposal() {
        let (root, mut vault) = open(&[("Note.md", NOTE)]);
        let edit = propose(&mut vault, Origin::Conversation, "first", "FIRST");
        type_in(&root, &mut vault, "first", "mine");
        let before = text(&root);
        assert!(matches!(
            vault.apply_edit(&edit.id, false),
            Err(AssistantError::Stale(_))
        ));
        assert_eq!(text(&root), before);
        let mut vault = reopen(&root);
        let kept = vault.assistant_edit(&edit.id).unwrap();
        assert_eq!(kept.state, EditState::Proposed);
        assert!(vault.review_edit(&kept).unwrap().problem.is_some());
        vault.dismiss_edit(&edit.id).unwrap();
        assert!(vault.assistant_edits(None).unwrap().is_empty());
    }

    #[test]
    fn a_new_page_is_undone_into_the_trash_only_while_nobody_worked_on_it() {
        let (root, mut vault) = open(&[("Note.md", NOTE)]);
        let make = |vault: &mut Vault, title: &str| {
            let edit = vault
                .propose_page(
                    title,
                    Place::Under("note".into()),
                    "body",
                    source(Origin::Conversation),
                )
                .unwrap();
            vault.apply_edit(&edit.id, false).unwrap().0
        };
        let one = make(&mut vault, "One");
        let two = make(&mut vault, "Two");
        fs::write(root.path().join("vault/Note/Two.md"), {
            let text = fs::read_to_string(root.path().join("vault/Note/Two.md")).unwrap();
            text + "mine\n"
        })
        .unwrap();
        vault.refresh(&[], &[]);
        vault.undo_edit(&one.id).unwrap();
        assert!(!root.path().join("vault/Note/One.md").exists());
        assert!(matches!(
            vault.undo_edit(&two.id),
            Err(AssistantError::Stale(_))
        ));
        assert!(root.path().join("vault/Note/Two.md").exists());
    }

    #[test]
    fn changes_cannot_reach_the_properties() {
        let change = |before: &str, find: &str, replace: &str| {
            change_text(
                before,
                &[TextChange::Replace {
                    find: find.into(),
                    replace: replace.into(),
                }],
            )
        };
        assert!(change(NOTE, "id: \"note\"", "id: \"other\"").is_err());
        assert!(change("body\n", "body", "---\nid: \"other\"\n---\nbody").is_err());
        assert!(change("a\n\na\n", "a", "b").is_err());
        assert_eq!(change("a\r\nb\r\n", "a\nb", "c\nd").unwrap(), "c\r\nd\r\n");
    }

    #[test]
    fn upkeep_is_off_until_turned_on_and_the_nearest_switch_decides() {
        let page = |id: &str| format!("---\nid: \"{id}\"\n---\ntext\n");
        let (_root, mut vault) = open(&[
            ("Work.md", &page("work")),
            ("Work/Plan.md", &page("plan")),
            ("Work/Plan/Draft.md", &page("draft")),
            ("Home.md", &page("home")),
        ]);
        assert!(vault.upkeep_due().unwrap().is_empty());
        let on = |vault: &Vault| {
            let mut due = vault.upkeep_due().unwrap();
            due.sort();
            due
        };
        vault
            .set_upkeep(Scope::Folder("work".into()), Some(true))
            .unwrap();
        assert_eq!(on(&vault), ["draft", "plan", "work"]);
        vault
            .set_upkeep(Scope::Page("plan".into()), Some(false))
            .unwrap();
        assert_eq!(on(&vault), ["draft", "work"]);
        vault.set_upkeep(Scope::Vault, Some(true)).unwrap();
        vault
            .set_upkeep(Scope::Folder("work".into()), Some(false))
            .unwrap();
        assert_eq!(on(&vault), ["home"]);
        let (_, revision) = vault.assistant_read("home").unwrap();
        vault.mark_reviewed(&"home".into(), revision).unwrap();
        assert!(vault.upkeep_due().unwrap().is_empty());
    }

    #[test]
    fn a_conversation_is_saved_once_and_grows_by_its_new_turns() {
        let (root, mut vault) = open(&[]);
        let turn = |by_person, text: &str| Turn {
            by_person,
            text: text.into(),
        };
        let mut turns = vec![turn(true, "What is [keto]?"), turn(false, "A diet.")];
        let (page, _) = vault
            .save_conversation("c1", "2026-01-02", "m", &turns)
            .unwrap();
        turns.push(turn(true, "And fruit?"));
        let (again, _) = vault
            .save_conversation("c1", "2026-01-03", "m", &turns)
            .unwrap();
        assert_eq!(page, again);
        let path = &vault.index().state.pages[&page].path;
        assert_eq!(path, "Sources/2026-01-02 What is keto.md");
        let saved = fs::read_to_string(root.path().join("vault").join(path)).unwrap();
        assert_eq!(saved.matches("What is [keto]?").count(), 1);
        assert!(saved.contains("## You ^turn-2\n\nAnd fruit?"), "{saved}");
        assert!(saved.contains("source_app: basa"), "{saved}");
        let resolver = IndexResolver::new(vault.index(), "");
        let title = vault.conversation_title("c1", "2026-01-03", "x");
        assert_eq!(
            basa_core::markdown::Resolver::resolve_page(&resolver, &title),
            Some(page)
        );
    }
}
