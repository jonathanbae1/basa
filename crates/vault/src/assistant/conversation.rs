//! Conversations and unsent drafts, kept in the local state folder: outside the pages, never synced, readable by this
//! account alone. What may be sent to a model again is decided by the caller from the `Reach` of each exchange; this
//! file only stores it.
//!
//! `assistant/conversations/<id>.json` holds one conversation, `assistant/drafts/<id>.json` one unsent draft and
//! `assistant/history.json` what was forgotten or already imported, so that an old copy cannot bring it back.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use basa_core::model::PageId;
use basa_core::ops::Revision;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::journal::unix_ms;
use crate::ops::{read_private, write_private};
use crate::session::Vault;

const CONVERSATIONS: &str = "assistant/conversations";
const DRAFTS: &str = "assistant/drafts";
const HISTORY: &str = "assistant/history.json";
/// Where the desktop app kept its conversations before. Read once, never written.
const LEGACY: &str = "conversations";
const VERSION: u32 = 1;

/// Older finished conversations beyond this many are dropped.
pub const KEPT_CONVERSATIONS: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    pub version: u32,
    pub id: String,
    pub updated_ms: u64,
    /// The label of the model that was asked last.
    pub model: String,
    /// Once a page wrote a request here, every edit in this conversation waits for review.
    pub page_authored: bool,
    /// The question still waiting for an answer, if any.
    pub goal: Option<Goal>,
    pub filed: Option<Filed>,
    /// The newest draft generation that was sent; saving that one or an older one again is ignored.
    pub sent_draft: u64,
    /// Oldest first.
    pub exchanges: Vec<Exchange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub request_id: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filed {
    pub page_id: PageId,
    /// Questions and answers already on that page.
    pub turns: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExchangeState {
    /// Sent and not yet answered: running, or the app stopped meanwhile.
    #[default]
    Pending,
    Answered,
    /// Cancelled or failed before anything was saved.
    Failed,
}

/// What the person granted for one request. Stored to judge later replay, never to grant anything again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grant {
    pub workspace: bool,
    pub open: Option<PageId>,
    pub connected: Vec<PageId>,
    /// A digest of each calendar event the person included.
    pub events: BTreeSet<String>,
    /// The person let earlier chats be used.
    pub earlier: bool,
}

/// Everything a turn was built from, its own grant and every earlier turn and fact it took along. Replaying it needs
/// all of it granted again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reach {
    pub workspace: bool,
    /// Calendar events that must each still be included.
    pub events: BTreeSet<String>,
    /// Something of another conversation went into it.
    pub earlier: bool,
    /// Pages that must each be readable.
    pub pages: BTreeSet<PageId>,
    /// Connected roots whose subtrees were readable.
    pub roots: BTreeSet<PageId>,
    /// The revision each page had when it was read.
    pub revisions: BTreeMap<PageId, Revision>,
}

impl Reach {
    /// What `grant` itself supplies. Being allowed to use earlier chats is not having used one.
    pub fn of(grant: &Grant) -> Self {
        Reach {
            workspace: grant.workspace,
            events: grant.events.clone(),
            earlier: false,
            pages: grant.open.iter().cloned().collect(),
            roots: grant.connected.iter().cloned().collect(),
            revisions: BTreeMap::new(),
        }
    }

    /// Adds what `other` needs. A page keeps the revision recorded first.
    pub fn absorb(&mut self, other: &Reach) {
        self.workspace |= other.workspace;
        self.events.extend(other.events.iter().cloned());
        self.earlier |= other.earlier;
        self.pages.extend(other.pages.iter().cloned());
        self.roots.extend(other.roots.iter().cloned());
        for (page, revision) in &other.revisions {
            self.revisions
                .entry(page.clone())
                .or_insert_with(|| revision.clone());
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Exchange {
    pub request_id: String,
    pub reply_to: Option<String>,
    pub asked_ms: u64,
    pub prompt: String,
    /// The earlier question this turn carried on with, as the person wrote it.
    pub resumed: Option<String>,
    /// A digest of what the request asked for and granted, for telling a repeat from a reused id.
    pub fingerprint: String,
    pub state: ExchangeState,
    /// A digest of the model, account and endpoint; turns never move to another one.
    pub provider: String,
    pub model: String,
    pub local_date: String,
    pub grant: Grant,
    pub selection: Option<String>,
    pub reach: Reach,
    /// What was granted when the question this turn answers was first asked. Carrying it on needs that again.
    pub asked: Reach,
    /// Kept for the person to read; never sent to a model again.
    pub shown_only: bool,
    /// Earlier turns this one took along, as (conversation, request).
    pub used: BTreeSet<(String, String)>,
    /// Saved facts this one took along.
    pub facts: BTreeSet<String>,
    pub answer: Option<Answer>,
}

/// A reply as it was shown, sanitized: no protocol frames or reasoning.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub text: String,
    pub outcome: String,
    pub pages: Vec<PageSnapshot>,
    pub citations: Vec<PageSnapshot>,
    pub edits: Vec<String>,
    pub notices: Vec<String>,
    pub lookups: Vec<String>,
    pub drafts: Vec<CalendarDraft>,
    #[serde(deserialize_with = "readable_steps")]
    pub steps: Vec<Step>,
}

/// The activity is for show: a step that cannot be read is left out instead of hiding the conversation.
fn readable_steps<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Step>, D::Error> {
    Ok(match serde_json::Value::deserialize(input)? {
        serde_json::Value::Array(steps) => steps
            .into_iter()
            .filter_map(|step| serde_json::from_value(step).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// A page as it was called when it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSnapshot {
    pub id: PageId,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarDraft {
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub seq: u64,
    pub kind: String,
    pub text: String,
}

/// Text typed and not sent. Attachments are references only: sending them needs the person again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub conversation_id: String,
    pub generation: u64,
    pub text: String,
    pub selection_start: u32,
    pub selection_end: u32,
    pub reply_to: Option<String>,
    pub open: Option<PageId>,
    pub connected: Vec<PageId>,
    pub page_authored: bool,
    pub updated_ms: u64,
    /// The model it was written for.
    pub provider: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct History {
    forgotten: BTreeSet<String>,
    imported: BTreeSet<String>,
}

/// One history the desktop app kept, as it wrote it.
#[derive(Deserialize)]
struct LegacyTalk {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    at: u64,
    #[serde(default)]
    propose_only: bool,
    #[serde(default)]
    saved: Option<(usize, String)>,
    #[serde(default)]
    turns: Vec<LegacyTurn>,
}

#[derive(Deserialize)]
struct LegacyTurn {
    person: bool,
    #[serde(default)]
    asked_at: Option<u64>,
    text: String,
    #[serde(default)]
    edits: Vec<String>,
    #[serde(default)]
    pages: Vec<(PageId, String)>,
    #[serde(default)]
    notices: Vec<String>,
    #[serde(default)]
    lookups: Vec<String>,
    #[serde(default)]
    drafts: Vec<CalendarDraft>,
    #[serde(default)]
    sent: LegacySent,
    #[serde(default)]
    failed: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LegacySent {
    page: Option<PageId>,
    quote: Option<(PageId, String)>,
    added: Vec<(PageId, String)>,
    connections: Vec<(PageId, String)>,
    workspace: Option<bool>,
}

/// Whether `id` can name a conversation: it becomes a file name.
pub fn valid_conversation_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn invalid_id() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid conversation id")
}

impl Vault {
    fn record_path(&self, folder: &str, id: &str) -> io::Result<PathBuf> {
        if !valid_conversation_id(id) {
            return Err(invalid_id());
        }
        Ok(self.state_dir().join(folder).join(format!("{id}.json")))
    }

    fn load_record<T: DeserializeOwned>(&self, folder: &str, id: &str) -> io::Result<Option<T>> {
        match read_private(&self.record_path(folder, id)?) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Every record of `folder`, and what is wrong with the ones that cannot be read. Those are left alone.
    fn load_records<T: DeserializeOwned>(
        &self,
        folder: &str,
        id_of: impl Fn(&T) -> &str,
    ) -> io::Result<(Vec<T>, Vec<String>)> {
        let entries = match fs::read_dir(self.state_dir().join(folder)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(error) => return Err(error),
        };
        let (mut records, mut problems) = (Vec::new(), Vec::new());
        for entry in entries {
            let path = entry?.path();
            let Some(name) = path
                .file_name()
                .and_then(|name| name.to_str()?.strip_suffix(".json"))
            else {
                continue;
            };
            let read = read_private(&path)
                .and_then(|bytes| serde_json::from_slice::<T>(&bytes).map_err(io::Error::from));
            match read {
                Ok(record) if id_of(&record) == name => records.push(record),
                Ok(_) => problems.push(format!("{name}: the record names another conversation")),
                Err(error) => problems.push(format!("{name}: {error}")),
            }
        }
        Ok((records, problems))
    }

    fn store_record<T: Serialize>(&self, folder: &str, id: &str, value: &T) -> io::Result<()> {
        write_private(&self.record_path(folder, id)?, &serde_json::to_vec(value)?)
    }

    fn remove_record(&self, folder: &str, id: &str) -> io::Result<()> {
        match fs::remove_file(self.record_path(folder, id)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn history_marks(&self) -> io::Result<History> {
        match read_private(&self.state_dir().join(HISTORY)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(History::default()),
            Err(error) => Err(error),
        }
    }

    fn store_history_marks(&self, marks: &History) -> io::Result<()> {
        write_private(&self.state_dir().join(HISTORY), &serde_json::to_vec(marks)?)
    }

    pub fn assistant_conversation(&self, id: &str) -> io::Result<Option<Conversation>> {
        self.load_record(CONVERSATIONS, id)
    }

    /// Newest first, with what is wrong with records that cannot be read.
    pub fn assistant_conversations(&self) -> io::Result<(Vec<Conversation>, Vec<String>)> {
        let (mut all, problems) =
            self.load_records(CONVERSATIONS, |record: &Conversation| record.id.as_str())?;
        all.sort_by(|a, b| (b.updated_ms, &b.id).cmp(&(a.updated_ms, &a.id)));
        Ok((all, problems))
    }

    /// False when the conversation was forgotten meanwhile: nothing is written then.
    pub fn save_assistant_conversation(&self, conversation: &Conversation) -> io::Result<bool> {
        if self.history_marks()?.forgotten.contains(&conversation.id) {
            return Ok(false);
        }
        let mut stored = conversation.clone();
        stored.version = VERSION;
        self.store_record(CONVERSATIONS, &conversation.id, &stored)?;
        Ok(true)
    }

    /// Takes a conversation recorded elsewhere. False when it is here already, or was forgotten or imported before.
    pub fn import_assistant_conversation(&self, conversation: &Conversation) -> io::Result<bool> {
        let mut marks = self.history_marks()?;
        let id = &conversation.id;
        if marks.forgotten.contains(id)
            || marks.imported.contains(id)
            || self.record_path(CONVERSATIONS, id)?.exists()
        {
            return Ok(false);
        }
        self.save_assistant_conversation(conversation)?;
        // Marked only once the record reads back, so a failed import is tried again.
        self.assistant_conversation(id)?;
        marks.imported.insert(id.clone());
        self.store_history_marks(&marks)?;
        Ok(true)
    }

    /// Imports the desktop app's old histories once each, without changing them. `unsafe_text` tells replies that
    /// must not be shown. Returns what could not be read.
    pub fn import_legacy_conversations(
        &self,
        unsafe_text: &dyn Fn(&str) -> bool,
    ) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(self.state_dir().join(LEGACY)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let marks = self.history_marks()?;
        let mut problems = Vec::new();
        for entry in entries {
            let path = entry?.path();
            let Some(name) = path
                .file_name()
                .and_then(|name| name.to_str()?.strip_suffix(".json"))
            else {
                continue;
            };
            if marks.forgotten.contains(name) || marks.imported.contains(name) {
                continue;
            }
            let read = read_private(&path).and_then(|bytes| {
                serde_json::from_slice::<LegacyTalk>(&bytes).map_err(io::Error::from)
            });
            match read {
                Ok(talk) if talk.id == name && valid_conversation_id(name) => {
                    self.import_assistant_conversation(&legacy(talk, unsafe_text))?;
                }
                Ok(_) => problems.push(format!("Old conversation {name}: unusable name")),
                Err(error) => problems.push(format!("Old conversation {name}: {error}")),
            }
        }
        Ok(problems)
    }

    /// Drops an old conversation that nothing still needs. A forgotten one is never restored; this one is not either,
    /// as its import stays marked.
    pub fn drop_assistant_conversation(&self, id: &str) -> io::Result<()> {
        self.remove_record(CONVERSATIONS, id)
    }

    /// Removes a conversation, its draft and its old copy for good.
    pub fn forget_assistant_conversation(&self, id: &str) -> io::Result<()> {
        let mut marks = self.history_marks()?;
        if !valid_conversation_id(id) {
            return Err(invalid_id());
        }
        marks.forgotten.insert(id.to_owned());
        // The mark first: an interrupted removal cannot bring it back.
        self.store_history_marks(&marks)?;
        self.remove_record(CONVERSATIONS, id)?;
        self.remove_record(DRAFTS, id)?;
        self.remove_record(LEGACY, id)
    }

    pub fn assistant_draft(&self, id: &str) -> io::Result<Option<Draft>> {
        self.load_record(DRAFTS, id)
    }

    pub fn assistant_drafts(&self) -> io::Result<(Vec<Draft>, Vec<String>)> {
        let (mut all, problems) =
            self.load_records(DRAFTS, |draft: &Draft| draft.conversation_id.as_str())?;
        all.sort_by_key(|draft| std::cmp::Reverse(draft.updated_ms));
        Ok((all, problems))
    }

    /// Stores `draft` unless a newer one is there, or it or a newer one was sent. An empty one removes what is stored.
    pub fn save_assistant_draft(&self, mut draft: Draft) -> io::Result<bool> {
        let id = draft.conversation_id.clone();
        if self.history_marks()?.forgotten.contains(&id) {
            return Ok(false);
        }
        let sent = self
            .assistant_conversation(&id)?
            .map_or(0, |conversation| conversation.sent_draft);
        let stored = self.assistant_draft(&id)?;
        if (sent > 0 && draft.generation <= sent)
            || stored.is_some_and(|stored| stored.generation > draft.generation)
        {
            return Ok(false);
        }
        if draft.text.is_empty() && draft.connected.is_empty() && draft.reply_to.is_none() {
            self.remove_record(DRAFTS, &id)?;
        } else {
            draft.updated_ms = unix_ms();
            self.store_record(DRAFTS, &id, &draft)?;
        }
        Ok(true)
    }

    /// Removes the draft if it is exactly `generation`; a later one stays.
    pub fn take_assistant_draft(&self, id: &str, generation: u64) -> io::Result<()> {
        if self
            .assistant_draft(id)?
            .is_some_and(|draft| draft.generation == generation)
        {
            self.remove_record(DRAFTS, id)?;
        }
        Ok(())
    }
}

/// An old history as a conversation that can be read, filed and continued, and never sent again: what its turns were
/// built from was not recorded.
fn legacy(talk: LegacyTalk, unsafe_text: &dyn Fn(&str) -> bool) -> Conversation {
    let shown = |text: String| {
        if unsafe_text(&text) {
            "(This reply could not be shown.)".to_owned()
        } else {
            text
        }
    };
    let mut exchanges: Vec<Exchange> = Vec::new();
    for (at, turn) in talk.turns.into_iter().enumerate() {
        if turn.person {
            let sent = turn.sent;
            let grant = Grant {
                workspace: sent.workspace.unwrap_or(false),
                open: sent.page,
                // Old page-only attachments are never promoted to subtree grants.
                connected: sent.connections.into_iter().map(|(id, _)| id).collect(),
                ..Grant::default()
            };
            let mut reach = Reach::of(&grant);
            reach.pages.extend(sent.added.into_iter().map(|(id, _)| id));
            exchanges.push(Exchange {
                request_id: format!("legacy-{at}"),
                asked_ms: turn.asked_at.unwrap_or(talk.at),
                prompt: turn.text,
                state: ExchangeState::Failed,
                model: talk.name.clone(),
                grant,
                selection: sent.quote.map(|(_, text)| text),
                reach,
                shown_only: true,
                ..Exchange::default()
            });
            continue;
        }
        if exchanges.is_empty() {
            exchanges.push(Exchange {
                request_id: format!("legacy-{at}"),
                asked_ms: talk.at,
                model: talk.name.clone(),
                shown_only: true,
                ..Exchange::default()
            });
        }
        let exchange = exchanges.last_mut().expect("pushed above");
        if turn.failed {
            continue;
        }
        exchange
            .reach
            .pages
            .extend(turn.pages.iter().map(|(id, _)| id.clone()));
        let pages: Vec<_> = turn
            .pages
            .into_iter()
            .map(|(id, title)| PageSnapshot { id, title })
            .collect();
        let text = shown(turn.text);
        if let Some(answer) = &mut exchange.answer {
            answer.text.push_str("\n\n");
            answer.text.push_str(&text);
            answer.pages.extend(pages);
            answer.edits.extend(turn.edits);
            answer.notices.extend(turn.notices);
        } else {
            exchange.state = ExchangeState::Answered;
            exchange.answer = Some(Answer {
                text,
                outcome: "answered".to_owned(),
                pages,
                citations: Vec::new(),
                edits: turn.edits,
                notices: turn.notices,
                lookups: turn.lookups,
                drafts: turn.drafts,
                steps: Vec::new(),
            });
        }
    }
    Conversation {
        version: VERSION,
        id: talk.id,
        updated_ms: talk.at,
        model: talk.name,
        page_authored: talk.propose_only,
        goal: None,
        filed: talk.saved.map(|(turns, page_id)| Filed { page_id, turns }),
        sent_draft: 0,
        exchanges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::OpenOptions;

    fn open(root: &tempfile::TempDir) -> Vault {
        std::fs::create_dir_all(root.path().join("vault")).unwrap();
        Vault::open(
            &root.path().join("vault"),
            OpenOptions {
                state_root: Some(root.path().join("state")),
            },
        )
        .unwrap()
    }

    fn draft(generation: u64, text: &str) -> Draft {
        Draft {
            conversation_id: "c1".into(),
            generation,
            text: text.into(),
            ..Draft::default()
        }
    }

    #[test]
    fn a_later_draft_with_the_same_words_survives_sending_the_earlier_one() {
        let root = tempfile::tempdir().unwrap();
        let vault = open(&root);
        assert!(
            vault
                .save_assistant_draft(draft(1, "또 해 줘\nso?"))
                .unwrap()
        );
        assert!(
            vault
                .save_assistant_draft(draft(2, "또 해 줘\nso?"))
                .unwrap()
        );
        vault.take_assistant_draft("c1", 1).unwrap();
        assert_eq!(vault.assistant_draft("c1").unwrap().unwrap().generation, 2);
        // A save that arrives late never replaces newer text.
        assert!(!vault.save_assistant_draft(draft(1, "old")).unwrap());
        drop(vault);
        let vault = open(&root);
        assert_eq!(
            vault.assistant_draft("c1").unwrap().unwrap().text,
            "또 해 줘\nso?"
        );
        vault
            .save_assistant_conversation(&Conversation {
                id: "c1".into(),
                sent_draft: 2,
                ..Conversation::default()
            })
            .unwrap();
        vault.take_assistant_draft("c1", 2).unwrap();
        assert!(!vault.save_assistant_draft(draft(2, "late")).unwrap());
        assert!(vault.assistant_draft("c1").unwrap().is_none());
    }

    #[test]
    fn old_histories_are_imported_once_for_reading_and_forgetting_is_final() {
        let root = tempfile::tempdir().unwrap();
        let vault = open(&root);
        let legacy = vault.state_dir().join(LEGACY);
        fs::create_dir_all(&legacy).unwrap();
        fs::write(
            legacy.join("old.json"),
            r#"{"id":"old","who":"w","name":"Codex","at":7,"propose_only":true,"saved":[2,"filed"],"turns":[
                {"person":true,"text":"q","edits":[],"pages":[],"notices":[],
                 "sent":{"page":"p","quote":null,"added":[["a","A"]],"workspace":false,"calendar":false},"failed":false},
                {"person":false,"text":"<raw>","edits":["e1"],"pages":[["p","P"]],"notices":[],
                 "sent":{"page":null,"quote":null},"failed":false}]}"#,
        )
        .unwrap();
        fs::write(legacy.join("broken.json"), "{").unwrap();
        let problems = vault
            .import_legacy_conversations(&|text| text.contains('<'))
            .unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        let talk = vault.assistant_conversation("old").unwrap().unwrap();
        let exchange = &talk.exchanges[0];
        assert!(talk.page_authored && exchange.shown_only);
        assert_eq!(exchange.grant.connected, Vec::<String>::new());
        assert!(exchange.reach.pages.contains("a"));
        let answer = exchange.answer.as_ref().unwrap();
        assert_eq!(answer.text, "(This reply could not be shown.)");
        assert_eq!(answer.edits, ["e1"]);
        assert_eq!(
            talk.filed,
            Some(Filed {
                page_id: "filed".into(),
                turns: 2
            })
        );
        vault.forget_assistant_conversation("old").unwrap();
        // A backup restoring the old file does not bring it back.
        fs::write(legacy.join("old.json"), r#"{"id":"old","turns":[]}"#).unwrap();
        vault.import_legacy_conversations(&|_| false).unwrap();
        assert!(vault.assistant_conversation("old").unwrap().is_none());
        assert!(!vault.save_assistant_conversation(&talk).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn records_are_private_and_links_are_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let vault = open(&root);
        let conversation = Conversation {
            id: "c1".into(),
            ..Conversation::default()
        };
        vault.save_assistant_conversation(&conversation).unwrap();
        let folder = vault.state_dir().join(CONVERSATIONS);
        let file = folder.join("c1.json");
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&file)), (0o700, 0o600));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        vault.assistant_conversation("c1").unwrap();
        assert_eq!(mode(&file), 0o600);

        let outside = root.path().join("outside");
        fs::write(&outside, "kept").unwrap();
        fs::remove_file(&file).unwrap();
        symlink(&outside, &file).unwrap();
        assert!(vault.save_assistant_conversation(&conversation).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "kept");
    }
}
