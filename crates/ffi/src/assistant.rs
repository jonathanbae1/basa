//! The in-app assistant: questions, the edits that come out of them, and upkeep.
//!
//! Every call that asks a model blocks until it has answered, so the shells make it off their main thread; the vault is
//! locked only for the reads and writes around it, never across a request. Only a person opting into immediate
//! text edits can skip review. Upkeep and requests originating on a page always leave proposals. What is
//! stored, and how an edit reaches a page, is in `basa_vault::assistant`.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod acp;
mod context;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod orca;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod program;
mod protocol;
mod provider;
mod records;
mod registry;
mod talk;
mod tools;
mod turn;

pub use context::*;
pub use turn::{AssistantTurnEvent, AssistantTurnEventKind, FfiAssistantOutcome};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use basa_core::diff;
use basa_core::model::PageId;
use basa_core::vault_paths::is_in_trash;
use basa_vault::assistant::{
    AssistantError, Config, CustomProgram, Edit, EditState, Origin, Provider, Scope, Source,
};
use basa_vault::session::Vault;
use serde_json::json;

use crate::{
    FfiChangeOrigin, FfiPageDiff, FfiPageRef, Shared, VaultHandle, convert, lists, lock, versions,
};
use provider::{Failure, Message, Role};
use talk::{Answer, Edits, PAGE_LIMIT, Planned, Talk};
use tools::Access;

/// How many pages one upkeep run asks about.
const UPKEEP_PAGES: usize = 10;
const UPKEEP_RELATED: usize = 4;
const UPKEEP_PAGE_LIMIT: usize = 8_000;

const UPKEEP_RULES: &str = r#"Nobody is in this conversation: you are looking after the notes on your own. "page" is the page to look at and "related" are other pages for comparison. Suggest edits to "page" only, and only for one of these:
- text that says the same thing twice on the page
- text that a related page already holds in full: replace it with a link to that page
- a statement that a related page contradicts: append a callout "> [!warning]" that names both pages and quotes both statements
- a broken list, table or heading, or a clear typing error
Do not restyle, shorten, translate or add knowledge. The person reviews each suggestion and dislikes being bothered, so most pages need none: answer with empty text then. Never repeat a suggestion listed in "declined"."#;

// ---------------------------------------------------------------- records

#[derive(Debug, uniffi::Error)]
pub enum FfiAssistantError {
    /// The model, its address or its key is missing or not usable as entered.
    NotSetUp {
        message: String,
    },
    /// `assistant_cancel` ended the request; nothing was written.
    Cancelled,
    /// The model could not be reached or gave no usable answer.
    Provider {
        message: String,
    },
    EditNotFound {
        edit_id: String,
    },
    /// The page changed in the same place. Nothing was written and the edit is as it was.
    Stale {
        message: String,
    },
    /// The vault refused or failed.
    Vault {
        message: String,
    },
}

impl std::fmt::Display for FfiAssistantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FfiAssistantError::Cancelled => f.write_str("Stopped."),
            FfiAssistantError::EditNotFound { edit_id } => write!(f, "There is no edit {edit_id}."),
            FfiAssistantError::NotSetUp { message }
            | FfiAssistantError::Provider { message }
            | FfiAssistantError::Stale { message }
            | FfiAssistantError::Vault { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for FfiAssistantError {}

impl From<AssistantError> for FfiAssistantError {
    fn from(error: AssistantError) -> Self {
        match error {
            AssistantError::EditNotFound(edit_id) => FfiAssistantError::EditNotFound { edit_id },
            AssistantError::Stale(message) => FfiAssistantError::Stale { message },
            AssistantError::Refused(message) => FfiAssistantError::Vault { message },
            AssistantError::Vault(error) => FfiAssistantError::Vault {
                message: error.to_string(),
            },
        }
    }
}

type Result<T, E = FfiAssistantError> = std::result::Result<T, E>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantProvider {
    /// A server with the `OpenAI` chat API: a local model, or a hosted one with a key. The address of Claude's API is
    /// recognised and spoken to in its own way.
    OpenAiCompatible,
    /// The Codex program on this computer.
    Codex,
    /// The Claude Code program on this computer.
    ClaudeCode,
    /// The omp program on this computer.
    Omp,
    /// The pi program on this computer.
    Pi,
    /// A program of the person's choice that speaks the Agent Client Protocol on its standard input and output.
    CustomAcp,
    /// A program of the person's choice that reads the prompt from standard input and writes its answer to standard
    /// output.
    CustomCli,
}

/// The program behind `CustomAcp` or `CustomCli`. It is started directly, never through a shell.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantCommand {
    /// What to call it; empty for the program's file name.
    pub name: String,
    /// The full path, or a bare name to look for in the usual install folders.
    pub program: String,
    /// One argument each. For `CustomCli`, `{model}` in an argument stands for the chosen model.
    pub args: Vec<String>,
}

/// Which model answers. The key is not part of it: the shell keeps it and passes it with each call.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantConfig {
    pub provider: FfiAssistantProvider,
    /// For `OpenAiCompatible`, the address with its version part, such as `http://localhost:11434/v1`.
    pub base_url: String,
    /// Empty for a program's own default.
    pub model: String,
    /// For `CustomAcp` and `CustomCli` only.
    #[uniffi(default = None)]
    pub command: Option<FfiAssistantCommand>,
    /// The program was chosen from the ones Orca offers. It is then used only while Orca runs and still offers it.
    #[uniffi(default = false)]
    pub via_orca: bool,
}

/// A known agent program, and whether it is on this computer.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantAgent {
    pub name: String,
    /// What to choose in `FfiAssistantConfig`; `None` for Orca, which offers other agents: `assistant_orca_agents`.
    pub provider: Option<FfiAssistantProvider>,
    /// Where the program is; `None` when it was not found.
    pub path: Option<String>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantCheckState {
    Ready,
    NotInstalled,
    NotSignedIn,
    Unreachable,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantCheck {
    pub state: FfiAssistantCheckState,
    pub message: String,
    /// The models the server or the program offers; empty when it does not say.
    pub models: Vec<String>,
}

/// Whether Orca can be reached, and which of its agents Basa can use.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantHostCheck {
    /// `Unreachable` while Orca is not running.
    pub state: FfiAssistantCheckState,
    pub message: String,
    /// Those Basa knows how to run without tools. One without a `path` is offered by Orca but was not found here.
    pub agents: Vec<FfiAssistantAgent>,
}

/// `FfiAssistantCheck` with what a shell in Rust also shows. Not part of the Swift surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantCheckDetail {
    pub check: FfiAssistantCheck,
    /// `Ready`, but nobody confirmed that the chosen model works; the message says so.
    pub model_unverified: bool,
    /// The failure is Orca's: it is missing, closed or does not offer the agent. The agent itself was not checked.
    pub host_refused: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantScope {
    #[default]
    Provided,
    Workspace,
}

/// A local calendar snapshot or an unsent draft, never an instruction to contact a calendar.
/// Both endpoints are local dates or both are local date-times to the minute; end is exclusive.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantEvent {
    pub title: String,
    pub start: String,
    pub end: String,
    pub calendar: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantOperation {
    Text,
    Create,
    Rename,
    Move,
    Properties,
    PersonalTask,
    Trash,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantRequest {
    /// Unique attempt ID for event delivery, cancellation and duplicate detection.
    pub request_id: String,
    pub conversation_id: String,
    pub reply_to: Option<String>,
    pub use_earlier: bool,
    pub account_generation: u64,
    pub page_authored: bool,
    pub scope: FfiAssistantScope,
    /// Explicitly included by the person. Ignored outside Workspace.
    pub events: Vec<FfiAssistantEvent>,
    /// The person's local day, `YYYY-MM-DD`.
    pub local_date: String,
    pub prompt: String,
    /// The open page.
    pub page_id: Option<String>,
    /// Explicit connections include readable subpages, even when a root is also the open page.
    #[uniffi(default = [])]
    pub added_page_ids: Vec<String>,
    /// The text selected on it.
    pub selection: Option<String>,
    pub allow_edits: bool,
    /// True for review and mandatory for any thread containing a page-authored request.
    pub propose_only: bool,
    /// Explicit omissions for this turn, including otherwise approved facts.
    #[uniffi(default = [])]
    pub excluded_fact_ids: Vec<String>,
    /// Only this generation may be consumed on success, even if a later draft has identical text.
    #[uniffi(default = None)]
    pub draft_generation: Option<u64>,
    /// Use the current page without conversation history, saved facts or other page grants.
    #[uniffi(default = false)]
    pub page_only: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiAssistantReply {
    pub text: String,
    /// The pages the model was given, the open one first.
    pub pages_read: Vec<FfiPageRef>,
    pub edits: Vec<FfiAssistantEdit>,
    /// What the person should know about edits that were left out or not saved.
    pub notices: Vec<String>,
    pub outcome: FfiAssistantOutcome,
    /// Non-text events, including the terminal event even for calls faster than a poll.
    pub steps: Vec<AssistantTurnEvent>,
    pub citations: Vec<FfiPageRef>,
    pub lookups: Vec<String>,
    pub calendar_drafts: Vec<FfiAssistantEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantOrigin {
    Conversation,
    Upkeep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantEditState {
    Proposed,
    Applied,
    Undone,
}

/// One edit of one page, proposed or made.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiAssistantEdit {
    pub id: String,
    pub operation: FfiAssistantOperation,
    pub destination: Option<String>,
    pub side_effects: Vec<String>,
    pub warnings: Vec<String>,
    /// `None` for personal tasks and proposed pages.
    pub page_id: Option<String>,
    pub title: String,
    pub summary: String,
    pub model: String,
    pub origin: FfiAssistantOrigin,
    pub state: FfiAssistantEditState,
    pub t_ms: u64,
    pub seen: bool,
    pub creates_page: bool,
    pub old_revision: Option<String>,
    pub new_revision: Option<String>,
    /// What the edit did, or what accepting it would do to the page as it is now.
    pub diff: FfiPageDiff,
    /// Why it cannot be accepted, or undone, on the page as it is now.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiUpkeepScope {
    Vault,
    /// The page and everything under it.
    Folder {
        page_id: String,
    },
    Page {
        page_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiUpkeepRule {
    pub scope: FfiUpkeepScope,
    /// The page's title; empty for the vault.
    pub title: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiUpkeepReport {
    /// How many pages the model looked at.
    pub checked: u32,
    pub proposed: Vec<FfiAssistantEdit>,
    /// How many changed pages are left for the next run.
    pub waiting: u32,
    pub notices: Vec<String>,
}

// ---------------------------------------------------------------- conversions

fn config_in(config: FfiAssistantConfig) -> Config {
    Config {
        provider: match config.provider {
            FfiAssistantProvider::OpenAiCompatible => Provider::OpenAiCompatible,
            FfiAssistantProvider::Codex => Provider::Codex,
            FfiAssistantProvider::ClaudeCode => Provider::ClaudeCode,
            FfiAssistantProvider::Omp => Provider::Omp,
            FfiAssistantProvider::Pi => Provider::Pi,
            FfiAssistantProvider::CustomAcp => Provider::CustomAcp,
            FfiAssistantProvider::CustomCli => Provider::CustomCli,
        },
        base_url: config.base_url,
        model: config.model,
        command: config.command.map(|command| CustomProgram {
            name: command.name,
            program: command.program,
            args: command.args,
        }),
        via_orca: config.via_orca,
    }
}

fn config_out(config: Config) -> FfiAssistantConfig {
    FfiAssistantConfig {
        provider: match config.provider {
            Provider::OpenAiCompatible => FfiAssistantProvider::OpenAiCompatible,
            Provider::Codex => FfiAssistantProvider::Codex,
            Provider::ClaudeCode => FfiAssistantProvider::ClaudeCode,
            Provider::Omp => FfiAssistantProvider::Omp,
            Provider::Pi => FfiAssistantProvider::Pi,
            Provider::CustomAcp => FfiAssistantProvider::CustomAcp,
            Provider::CustomCli => FfiAssistantProvider::CustomCli,
        },
        base_url: config.base_url,
        model: config.model,
        command: config.command.map(|command| FfiAssistantCommand {
            name: command.name,
            program: command.program,
            args: command.args,
        }),
        via_orca: config.via_orca,
    }
}

/// What a custom program is called: the name the person gave it, or its file name.
fn command_name(command: &CustomProgram) -> &str {
    let (name, program) = (command.name.trim(), command.program.trim());
    if name.is_empty() {
        std::path::Path::new(program)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(program)
    } else {
        name
    }
}

/// The model as the edit's record names it.
fn model_name(config: &Config) -> String {
    let model = config.model.trim();
    let program = match config.provider {
        Provider::OpenAiCompatible => return model.to_owned(),
        Provider::Codex => "Codex",
        Provider::ClaudeCode => "Claude Code",
        Provider::Omp => "omp",
        Provider::Pi => "pi",
        Provider::CustomAcp | Provider::CustomCli => {
            config.command.as_ref().map_or("", command_name)
        }
    };
    if model.is_empty() {
        program.to_owned()
    } else {
        format!("{program} ({model})")
    }
}

pub(super) fn edit_out(vault: &Vault, edit: Edit) -> Result<FfiAssistantEdit> {
    let review = vault.review_edit(&edit)?;
    let creates_page = edit.creates.is_some();
    let operation = crate::inbox::operation_of(&edit);
    let side_effects = tools::effects(vault, &edit);
    let has_page = operation != FfiAssistantOperation::PersonalTask
        && (!creates_page || edit.state != EditState::Proposed);
    let title = if has_page {
        vault
            .index()
            .state
            .pages
            .get(&edit.page_id)
            .map_or(edit.title, |page| page.display_title().to_owned())
    } else {
        edit.title
    };
    Ok(FfiAssistantEdit {
        id: edit.id,
        operation,
        side_effects,
        destination: edit.destination,
        warnings: edit.warnings,
        page_id: has_page.then_some(edit.page_id),
        title,
        summary: edit.summary,
        model: edit.model,
        origin: match edit.origin {
            Origin::Conversation => FfiAssistantOrigin::Conversation,
            Origin::Upkeep => FfiAssistantOrigin::Upkeep,
        },
        state: crate::inbox::edit_state_of(edit.state),
        t_ms: edit.t_ms,
        seen: edit.seen,
        creates_page,
        old_revision: edit.old_revision,
        new_revision: edit.new_revision,
        diff: versions::page_diff_record(diff::diff_pages(
            review.before.as_bytes(),
            review.after.as_bytes(),
        )),
        problem: review.problem,
    })
}

/// A reply's edits. Some may already be on their pages, so one that cannot be read back is left out with a notice
/// instead of failing the reply, which would offer to ask again and make the change twice. Its stored record stays.
fn edits_out(vault: &Vault, edits: Vec<Edit>, notices: &mut Vec<String>) -> Vec<FfiAssistantEdit> {
    let mut out = Vec::with_capacity(edits.len());
    for edit in edits {
        let (title, applied) = (edit.title.clone(), edit.state == EditState::Applied);
        match edit_out(vault, edit) {
            Ok(edit) => out.push(edit),
            Err(error) => notices.push(if applied {
                format!("{title} was changed, but the change cannot be shown: {error}")
            } else {
                format!("The suggestion for {title} cannot be shown: {error}")
            }),
        }
    }
    out
}

// ---------------------------------------------------------------- running requests

#[derive(Default)]
struct Run {
    events: turn::Events,
    cancelled: bool,
    /// The answer is being saved: too late to cancel.
    saving: bool,
    upkeep: bool,
}

/// The requests that are waiting for a model, by the id the shell gave them.
#[derive(Default)]
pub(crate) struct Runs {
    live: Mutex<HashMap<String, Run>>,
    /// Requests cancelled before they started, which end as they start. Taken only while `live` is held.
    early: Mutex<VecDeque<String>>,
}

impl Runs {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Run>> {
        lock(&self.live)
    }

    /// Whether the request will stop. An upkeep run also stops while it saves a page: before the next one.
    fn cancel(&self, id: &str) -> bool {
        let mut runs = self.all();
        match runs.get_mut(id) {
            Some(run) if run.upkeep || !run.saving => {
                run.cancelled = true;
                true
            }
            Some(_) => false,
            None => {
                let mut early = lock(&self.early);
                if !early.iter().any(|old| old == id) {
                    if early.len() >= 256 {
                        early.pop_front();
                    }
                    early.push_back(id.to_owned());
                }
                false
            }
        }
    }

    fn cancel_all(&self) {
        for run in self.all().values_mut() {
            run.cancelled |= run.upkeep || !run.saving;
        }
    }

    /// `None` for an upkeep run while another one is going.
    fn start(&self, id: &str, upkeep: bool) -> Result<Option<Running<'_>>> {
        let mut runs = self.all();
        let mut early = lock(&self.early);
        if let Some(index) = early.iter().position(|old| old == id) {
            early.remove(index);
            return Err(FfiAssistantError::Cancelled);
        }
        drop(early);
        if upkeep && runs.values().any(|run| run.upkeep) {
            return Ok(None);
        }
        if runs.contains_key(id) {
            return Err(FfiAssistantError::NotSetUp {
                message: "This request is already running.".to_owned(),
            });
        }
        runs.insert(
            id.to_owned(),
            Run {
                upkeep,
                ..Run::default()
            },
        );
        Ok(Some(Running {
            runs: self,
            id: id.to_owned(),
        }))
    }
}

/// One request; it is over when this is dropped.
struct Running<'a> {
    runs: &'a Runs,
    id: String,
}

impl Running<'_> {
    fn cancelled(&self) -> bool {
        self.runs
            .all()
            .get(&self.id)
            .is_some_and(|run| run.cancelled)
    }

    fn emit(&self, kind: AssistantTurnEventKind, text: String) {
        if let Some(run) = self.runs.all().get_mut(&self.id)
            && !run.cancelled
        {
            run.events.emit(kind, text);
        }
    }

    fn progress(&self, line: String) {
        self.emit(AssistantTurnEventKind::Phase, line);
    }

    fn finish(&self, outcome: FfiAssistantOutcome) -> Vec<AssistantTurnEvent> {
        self.runs
            .all()
            .get_mut(&self.id)
            .expect("live until drop")
            .events
            .finish(outcome)
    }

    /// From here on a cancel comes too late and says so; `Cancelled` when one came before.
    fn save(&self) -> Result<()> {
        match self.runs.all().get_mut(&self.id) {
            Some(run) if !run.cancelled => {
                run.saving = true;
                run.events
                    .emit(AssistantTurnEventKind::Phase, "Saving".into());
                Ok(())
            }
            _ => Err(FfiAssistantError::Cancelled),
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.runs.all().remove(&self.id);
    }
}

// ---------------------------------------------------------------- the calls

impl Shared {
    /// The vault, with what a killed process left half done finished first.
    fn settled(&self) -> Result<MutexGuard<'_, Vault>> {
        let mut vault = lock(&self.vault);
        self.settle_batches(&mut vault)
            .map_err(|error| FfiAssistantError::Vault {
                message: error.to_string(),
            })?;
        Ok(vault)
    }

    pub(super) fn recover_assistant_actions(&self) -> Result<()> {
        let mut vault = self.settled()?;
        match vault.reconcile_actions() {
            Ok(changed) => self.tell(&vault, changed),
            // A broken local receipt is a review error, not a reason to lock a person
            // out of their Markdown. The review feed still returns the underlying error.
            Err(error) => vault.report_assistant_recovery(&error),
        }
        Ok(())
    }

    fn tell(&self, vault: &MutexGuard<'_, Vault>, mut changed: Vec<PageId>) {
        if !changed.is_empty() {
            let mut removed = Vec::new();
            changed.retain(|id| {
                if vault.index().state.pages.contains_key(id) {
                    true
                } else {
                    removed.push(id.clone());
                    false
                }
            });
            self.publish(
                vault,
                changed,
                removed,
                Vec::new(),
                FfiChangeOrigin::Coordinated,
            );
        }
    }

    fn ask(
        &self,
        config: &Config,
        request: &FfiAssistantRequest,
        key: Option<&str>,
        running: &Running,
    ) -> Result<FfiAssistantReply> {
        if request.prompt.trim().is_empty() {
            return Err(FfiAssistantError::NotSetUp {
                message: "Enter a question first.".to_owned(),
            });
        }
        running.progress("Preparing".into());
        let mut session = context::begin(self, config, request)?;
        if let Some(reply) = session.duplicate.take() {
            return Ok(*reply);
        }
        let result = self.run_turn(config, request, key, running, &mut session);
        match result {
            Ok(mut reply) => {
                reply.steps = running.finish(reply.outcome);
                if let Err(error) = session.finish(self, request, &reply) {
                    // The edit may already be committed. Never invite a second send to fix history.
                    reply
                        .notices
                        .push(format!("The conversation could not be saved: {error}"));
                }
                Ok(reply)
            }
            Err(error) => {
                session.abort(self, request)?;
                Err(error)
            }
        }
    }

    fn run_turn(
        &self,
        config: &Config,
        request: &FfiAssistantRequest,
        key: Option<&str>,
        running: &Running,
        session: &mut context::Session,
    ) -> Result<FfiAssistantReply> {
        if !request.page_authored
            && matches!(
                request
                    .prompt
                    .trim()
                    .trim_end_matches(['.', '?', '!'])
                    .to_lowercase()
                    .as_str(),
                "undo"
                    | "undo that"
                    | "undo it"
                    | "restore it"
                    | "되돌려"
                    | "되돌려줘"
                    | "실행 취소"
                    | "복원해줘"
            )
        {
            return self.review_undo(request, running);
        }
        let review = session.propose_only;
        let edits = match (request.allow_edits, review) {
            (false, _) => Edits::None,
            (true, true) => Edits::Proposed,
            (true, false) => Edits::Saved,
        };
        let mut messages = vec![talk::system(
            edits,
            true,
            provider::local_model(config),
            request.scope,
            "",
        )];
        messages.append(&mut session.history);
        let stop = || running.cancelled();
        let mut talk = Talk {
            shared: self,
            config,
            key,
            stop: &stop,
            request: Some(request),
            emit: &|kind, text| running.emit(kind, text),
            resumed: session.goal.as_deref(),
            allow_edits: request.allow_edits,
            allow_lookups: true,
            access: Access::new(request),
            messages,
            pages: BTreeMap::new(),
            order: Vec::new(),
            upkeep_pages: Vec::new(),
        };
        let mut question = json!({"today": request.local_date, "request": request.prompt});
        let mut notices = Vec::new();
        if let Some(page) = &request.page_id {
            let vault = self.settled()?;
            match talk.give(&vault, page) {
                Ok(()) => {
                    talk.access.include(page);
                    question["open_page"] = talk.shown(&vault, page, PAGE_LIMIT);
                }
                Err(problem) => notices.push(format!("The open page was not read: {problem}")),
            }
        }
        if !request.added_page_ids.is_empty() {
            let vault = self.settled()?;
            let mut added = Vec::new();
            for (at, id) in request.added_page_ids.iter().enumerate() {
                if request.page_id.as_ref() == Some(id) || request.added_page_ids[..at].contains(id)
                {
                    continue;
                }
                match talk.give(&vault, id) {
                    Ok(()) => {
                        talk.access.include(id);
                        added.push(talk.shown(&vault, id, PAGE_LIMIT));
                    }
                    Err(problem) => {
                        notices.push(format!("An added page was not read: {problem}"));
                    }
                }
            }
            question["added_pages"] = added.into();
        }
        if let Some(selection) = &request.selection {
            question["selected_text"] = json!(selection);
        }
        talk.messages.push(Message {
            role: Role::Person,
            text: question.to_string(),
        });
        let answer = talk.run()?;
        running.save()?;
        if talk.access.rows_limited && answer.reply != tools::ROW_SCOPE {
            notices.push(tools::ROW_SCOPE.into());
        }
        self.finish(
            config,
            review || answer.review,
            answer,
            &talk.order,
            talk.access,
            notices,
        )
    }

    /// A follow-up can bring the original controls back into view, never
    /// authorize a model to reverse a write or silently pick an older action.
    fn review_undo(
        &self,
        request: &FfiAssistantRequest,
        running: &Running,
    ) -> Result<FfiAssistantReply> {
        let vault = self.settled()?;
        let conversation = vault
            .assistant_conversation(&request.conversation_id)
            .map_err(|error| FfiAssistantError::Vault {
                message: error.to_string(),
            })?;
        let target = conversation.as_ref().and_then(|conversation| {
            conversation
                .exchanges
                .iter()
                .rev()
                .find(|turn| {
                    turn.request_id != request.request_id
                        && request
                            .reply_to
                            .as_ref()
                            .is_none_or(|id| *id == turn.request_id)
                })
                .filter(|turn| !turn.shown_only)
                .and_then(|turn| turn.answer.as_ref())
        });
        let mut edits = Vec::new();
        for id in target.into_iter().flat_map(|answer| &answer.edits) {
            match vault.assistant_edit(id) {
                Ok(edit) if edit.state == EditState::Applied => edits.push(edit_out(&vault, edit)?),
                Ok(_) | Err(AssistantError::EditNotFound(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        running.save()?;
        let (outcome, text) = if edits.is_empty() {
            (
                FfiAssistantOutcome::NeedsClarification,
                "Which change do you mean? Reply to the change or open Inbox to review it.",
            )
        } else {
            (FfiAssistantOutcome::Review, "")
        };
        Ok(FfiAssistantReply {
            text: text.into(),
            outcome,
            edits,
            notices: Vec::new(),
            pages_read: Vec::new(),
            citations: Vec::new(),
            steps: Vec::new(),
            lookups: Vec::new(),
            calendar_drafts: Vec::new(),
        })
    }

    /// Saves what the answer asks for and describes it.
    fn finish(
        &self,
        config: &Config,
        review: bool,
        answer: Answer,
        read: &[PageId],
        access: Access<'_>,
        mut notices: Vec<String>,
    ) -> Result<FfiAssistantReply> {
        let mut vault = self.settled()?;
        let mut changed = Vec::new();
        let mut text = answer.reply;
        notices.extend(answer.notices);
        let mut edits = Vec::new();
        let planned = disjoint_roots(&vault, answer.edits);
        let requested = planned.len();
        let request = access.request.expect("a conversation always has a request");
        // Validate the entire batch before applying any text. A missing destination or
        // a disconnected root in the last action must not commit the first action.
        for planned in planned {
            if !access.can_propose(&vault, &planned) {
                notices
                    .push("An edit was left out because its target is no longer in scope.".into());
                continue;
            }
            match propose(
                &mut vault,
                config,
                Some((&request.request_id, &access)),
                planned,
            ) {
                Ok(edit) => edits.push(edit),
                Err(error) => notices.push(format!("An edit was left out: {error}")),
            }
        }
        if !review && edits.len() == requested {
            for edit in &mut edits {
                if !access.scope.direct(&edit.page_id)
                    || edit.action.is_some()
                    || edit.creates.is_some()
                {
                    continue;
                }
                match vault.apply_edit(&edit.id, false) {
                    Ok((saved, wrote)) => {
                        changed.extend(wrote);
                        *edit = saved;
                    }
                    Err(error) => {
                        notices.push(format!(
                            "Check the change to {} before continuing: {error}",
                            edit.title
                        ));
                        break;
                    }
                }
            }
        }
        self.tell(&vault, changed);
        let outcome = if requested == 0 {
            answer.outcome
        } else if edits.is_empty() {
            FfiAssistantOutcome::Failed
        } else if answer.outcome == FfiAssistantOutcome::Partial
            || edits.len() < requested
            || edits.iter().any(|e| e.state != edits[0].state)
        {
            FfiAssistantOutcome::Partial
        } else if edits[0].state == EditState::Applied {
            FfiAssistantOutcome::Applied
        } else {
            FfiAssistantOutcome::Review
        };
        let edits = edits_out(&vault, edits, &mut notices);
        // If no card could be made, keep the actual reason in the conversation.
        if edits.is_empty() && text.is_empty() && !notices.is_empty() {
            text = notices.remove(0);
        }
        let state = &vault.index().state;
        let view = access.scope.view(&vault);
        let reference = |id: &PageId| {
            let page = state.pages.get(id)?;
            if !view.permits(id) {
                return None;
            }
            let mut reference = lists::page_ref(state, page);
            // An open child is not a grant to the names of all its ancestors.
            if !access.workspace() {
                reference.path.clear();
            }
            Some(reference)
        };
        Ok(FfiAssistantReply {
            text,
            pages_read: read.iter().filter_map(reference).collect(),
            edits,
            notices,
            outcome,
            steps: Vec::new(),
            citations: answer.citations.iter().filter_map(reference).collect(),
            lookups: access.lookups,
            calendar_drafts: answer.calendar_drafts,
        })
    }

    /// Asks about one page and saves its suggestions. `None` when a switch was turned off before the page, or one it is
    /// compared with, was sent or its suggestions were saved.
    fn upkeep_page(
        &self,
        config: &Config,
        key: Option<&str>,
        running: &Running,
        page: &PageId,
    ) -> Result<Option<(Vec<Edit>, Vec<String>)>> {
        let stop = || running.cancelled();
        let mut talk = Talk {
            shared: self,
            config,
            key,
            stop: &stop,
            request: None,
            emit: &|kind, text| running.emit(kind, text),
            resumed: None,
            allow_edits: true,
            allow_lookups: false,
            access: Access::default(),
            messages: vec![talk::system(
                Edits::Proposed,
                false,
                provider::local_model(config),
                FfiAssistantScope::Provided,
                UPKEEP_RULES,
            )],
            pages: BTreeMap::new(),
            order: Vec::new(),
            upkeep_pages: vec![page.clone()],
        };
        {
            let vault = self.settled()?;
            if !vault.upkeep_on(page)? {
                return Ok(None);
            }
            if let Err(problem) = talk.give(&vault, page) {
                // Not something upkeep can read; it is asked about again once it changes.
                let revision = vault
                    .index()
                    .state
                    .pages
                    .get(page)
                    .and_then(|meta| vault.scanned_revision(&meta.path))
                    .cloned();
                drop(vault);
                if let Some(revision) = revision {
                    lock(&self.vault).mark_reviewed(page, revision)?;
                }
                return Ok(Some((Vec::new(), vec![problem])));
            }
            let title = talk.pages[page].title.clone();
            running.progress(format!("Checking {title}"));
            let related: Vec<_> = related(&vault, page, &title)?
                .into_iter()
                .filter_map(|id| {
                    let (text, _) = vault.assistant_read(&id).ok()?;
                    let title = vault.index().state.pages[&id].display_title().to_owned();
                    let shown = talk::Page { title, text }.shown(&id, UPKEEP_PAGE_LIMIT);
                    talk.upkeep_pages.push(id);
                    Some(shown)
                })
                .collect();
            let target = talk.pages[page].shown(page, PAGE_LIMIT);
            if target["cut"] == true {
                talk.access.seen.excerpted.insert(page.clone());
            }
            let question = json!({
                "request": "Look after this page.",
                "page": target,
                "related": related,
                "declined": vault.upkeep_declined(page)?,
            });
            talk.messages.push(Message {
                role: Role::Person,
                text: question.to_string(),
            });
        }
        let answer = match talk.run() {
            Err(Failure::SwitchedOff) => return Ok(None),
            answer => answer?,
        };
        running.save()?;
        let mut vault = self.settled()?;
        if !vault.upkeep_on(page)? {
            return Ok(None);
        }
        let mut proposed = Vec::new();
        let mut notices = answer.notices;
        let read = talk.pages.remove(page).map(|page| page.text);
        for planned in answer.edits {
            // only the page it was asked about
            let Planned::Change { page: target, .. } = &planned else {
                continue;
            };
            if target != page {
                continue;
            }
            match propose(&mut vault, config, None, planned) {
                Ok(edit) => proposed.push(edit),
                Err(error) => notices.push(format!("A suggestion was left out: {error}")),
            }
        }
        if let Some(text) = read {
            let revision = basa_core::ops::revision_of(text.as_bytes());
            // the suggestions are saved, so this does not hide them
            if let Err(error) = vault.mark_reviewed(page, revision) {
                notices.push(error.to_string());
            }
        }
        Ok(Some((proposed, notices)))
    }
}

/// Pages upkeep compares `page` with: those that link to it, then those that mention its title. Only pages whose own
/// switch is on are sent to the model.
fn related(vault: &Vault, page: &PageId, title: &str) -> Result<Vec<PageId>> {
    let state = &vault.index().state;
    let linking = convert::backlinks(state, page)
        .unwrap_or_default()
        .into_iter()
        .map(|link| link.source_id);
    let similar = convert::search(state, title, 10, convert::now_ms())
        .into_iter()
        .map(|hit| hit.page_id);
    let mut found: Vec<PageId> = Vec::new();
    for id in linking.chain(similar) {
        if found.len() == UPKEEP_RELATED {
            break;
        }
        if id != *page
            && !found.contains(&id)
            && !is_in_trash(&state.pages[&id].path)
            && vault.upkeep_on(&id)?
        {
            found.push(id);
        }
    }
    Ok(found)
}

/// A reviewed ancestor accounts for every descendant, regardless of the order
/// in which the model listed them. If the ancestor fails review, none of its
/// children may be offered as a smaller, unintended deletion.
fn disjoint_roots(vault: &Vault, mut edits: Vec<Planned>) -> Vec<Planned> {
    if edits.len() < 2 {
        return edits;
    }
    let roots: Vec<_> = edits
        .iter()
        .filter_map(|plan| match plan {
            Planned::Trash { page, .. } => Some(page.clone()),
            _ => None,
        })
        .collect();
    if roots.len() > 1 {
        let pages = &vault.index().state.pages;
        edits.retain(|plan| match plan {
            Planned::Trash { page, .. } => !roots.iter().any(|ancestor| {
                page != ancestor && basa_core::tree::is_descendant_of(pages, page, ancestor)
            }),
            _ => true,
        });
    }
    edits
}

fn propose(
    vault: &mut Vault,
    config: &Config,
    conversation: Option<(&str, &Access<'_>)>,
    planned: Planned,
) -> std::result::Result<Edit, AssistantError> {
    let source = |summary| Source {
        origin: if conversation.is_some() {
            Origin::Conversation
        } else {
            Origin::Upkeep
        },
        turn: conversation.map(|(id, _)| id.to_owned()),
        model: model_name(config),
        summary,
    };
    match planned {
        Planned::Change {
            page,
            before,
            after,
            summary,
        } => vault.propose_change(&page, before, after, source(summary)),
        Planned::Create {
            title,
            place,
            text,
            summary,
        } => vault.propose_page(&title, place, &text, source(summary)),
        Planned::Tree {
            page,
            before,
            place,
            rename,
            summary,
        } => vault.propose_tree(&page, &before, place, rename, source(summary)),
        Planned::Fields {
            page,
            before,
            schema,
            values,
            summary,
        } => {
            if vault.assistant_schema_revision(&page)? != schema {
                return Err(AssistantError::Stale("The database schema changed.".into()));
            }
            vault.propose_fields(&page, &before, &values, source(summary))
        }
        Planned::Task {
            before,
            fields,
            summary,
        } => vault.propose_task(before.as_deref(), &fields, source(summary)),
        Planned::Trash {
            page,
            before,
            summary,
        } => {
            let Some((_, access)) = conversation else {
                return Err(AssistantError::Refused(
                    "Upkeep cannot move pages to Trash.".into(),
                ));
            };
            let view = access.scope.view(vault);
            vault.propose_trash(
                &page,
                &before,
                &|targets| {
                    (!targets.subtree || view.subtree(&targets.root))
                        && targets.pages.iter().all(|id| view.permits_indexed(id))
                },
                source(summary),
            )
        }
    }
}

/// The agent programs Basa knows, and where they are on this computer. Only looks at files: nothing is started, so
/// whether one is signed in is for `assistant_check` to say. Empty where Basa cannot start a program.
#[uniffi::export]
pub fn assistant_agents() -> Vec<FfiAssistantAgent> {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    return program::agents();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    Vec::new()
}

/// Asks a running Orca which agents it offers. Blocks until Orca has answered. It neither opens Orca nor starts an
/// agent, and sends nothing of the person's.
#[uniffi::export]
pub fn assistant_orca_agents() -> FfiAssistantHostCheck {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    return orca::check();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    FfiAssistantHostCheck {
        state: FfiAssistantCheckState::NotInstalled,
        message: "Orca's agents can only be used in Basa on a computer.".to_owned(),
        agents: Vec::new(),
    }
}

#[uniffi::export]
impl VaultHandle {
    /// The model the person chose for this vault on this device, or `None` while the assistant is off. Storage only:
    /// `assistant_ask` and `assistant_upkeep_run` use the one they are given.
    pub fn assistant_config(&self) -> Result<Option<FfiAssistantConfig>> {
        Ok(lock(&self.shared.vault).assistant_config()?.map(config_out))
    }

    /// Stores the choice, or turns the assistant off with `None`. The key is never stored here. A change stops every
    /// running request, which was started with the model before it.
    pub fn assistant_set_config(&self, config: Option<FfiAssistantConfig>) -> Result<()> {
        let config = config.map(config_in);
        let mut vault = lock(&self.shared.vault);
        // a stored choice that cannot be read is replaced like any other
        let same = matches!(vault.assistant_config(), Ok(old) if old == config);
        vault.set_assistant_config(config.as_ref())?;
        if !same {
            self.shared.assistant.cancel_all();
        }
        Ok(())
    }

    /// Whether the model can be used: the program is installed and signed in, or the server answers and takes the key.
    /// Starts the program but asks it nothing. A `CustomCli` program is only looked for, as starting it is asking it.
    pub fn assistant_check(
        &self,
        config: FfiAssistantConfig,
        api_key: Option<String>,
    ) -> FfiAssistantCheck {
        self.assistant_check_detail(config, api_key).check
    }

    /// Asks the model and saves the edits it makes. The shell saves the open editor first, so that the model reads
    /// what the person sees; typing meanwhile is fine, since an edit is merged with it. An edit of text that changed
    /// meanwhile is not saved and comes back as a proposal.
    pub fn assistant_ask(
        &self,
        config: FfiAssistantConfig,
        request: FfiAssistantRequest,
        api_key: Option<String>,
    ) -> Result<FfiAssistantReply> {
        convert::validate_local_date(&request.local_date).map_err(|error| {
            FfiAssistantError::Vault {
                message: error.to_string(),
            }
        })?;
        let Some(running) = self.shared.assistant.start(&request.request_id, false)? else {
            return Err(FfiAssistantError::Cancelled);
        };
        self.shared
            .ask(&config_in(config), &request, api_key.as_deref(), &running)
    }

    /// Has the model write from `text` alone, after `rules`: it is told nothing about the vault or a conversation, and
    /// nothing is saved. `config` is what the person agreed to: once another one is stored for this vault, nothing more
    /// is sent and this ends as `Cancelled`, as it does when `assistant_cancel` stops it.
    pub fn assistant_write_text(
        &self,
        config: FfiAssistantConfig,
        api_key: Option<String>,
        request_id: String,
        rules: String,
        text: String,
    ) -> Result<String, FfiAssistantError> {
        self.assistant_write(
            config,
            api_key.as_deref(),
            &request_id,
            &rules,
            &text,
            &|| false,
        )
    }

    /// Resolve a live page for navigation, independently of sidebar expansion or focus.
    /// This does not attach it to any conversation or authorize a model to read it.
    pub fn assistant_page_ref(&self, page_id: String) -> Option<FfiPageRef> {
        let vault = lock(&self.shared.vault);
        let page = vault.index().state.pages.get(&page_id)?;
        basa_vault::retrieval::access::Scope::workspace()
            .view(&vault)
            .permits_indexed(&page_id)
            .then(|| lists::page_ref(&vault.index().state, page))
    }

    /// Ordered updates since the caller's last watermark. The final reply is authoritative.
    pub fn assistant_events(&self, request_id: String, after_seq: u64) -> Vec<AssistantTurnEvent> {
        self.shared
            .assistant
            .all()
            .get(&request_id)
            .filter(|run| !run.cancelled)
            .map_or_else(Vec::new, |run| run.events.after(after_seq))
    }

    /// Stops a request. False when a question is already saving its answer, or nothing with this id is running; a request
    /// that has not started yet then ends as `Cancelled` when it does, so every request needs an id of its own. An
    /// upkeep run keeps the suggestions of the pages it finished.
    pub fn assistant_cancel(&self, request_id: String) -> bool {
        self.shared.assistant.cancel(&request_id)
    }

    /// The edits of `page_id`, or of the whole vault, newest first.
    pub fn assistant_edits(&self, page_id: Option<String>) -> Result<Vec<FfiAssistantEdit>> {
        let vault = lock(&self.shared.vault);
        vault
            .assistant_edits(page_id.as_deref())?
            .into_iter()
            .map(|edit| edit_out(&vault, edit))
            .collect()
    }

    /// Saves a proposed edit. `Stale` when the page changed in the same place.
    pub fn assistant_accept(&self, edit_id: String) -> Result<FfiAssistantEdit> {
        let mut vault = self.shared.settled()?;
        let (edit, wrote) = vault.apply_edit(&edit_id, true)?;
        self.shared.tell(&vault, wrote);
        edit_out(&vault, edit)
    }

    /// Saves a proposed edit only if its reviewed diff is still exactly what the person saw.
    pub fn assistant_accept_reviewed(
        &self,
        edit_id: String,
        reviewed: FfiPageDiff,
    ) -> Result<FfiAssistantEdit> {
        let mut vault = self.shared.settled()?;
        let edit = vault.assistant_edit(&edit_id)?;
        if edit.state == EditState::Proposed {
            let review = vault.review_edit(&edit)?;
            let current = versions::page_diff_record(diff::diff_pages(
                review.before.as_bytes(),
                review.after.as_bytes(),
            ));
            if current != reviewed {
                return Err(FfiAssistantError::Stale {
                    message: "The suggestion changed since you reviewed it.".to_owned(),
                });
            }
        }
        let (edit, wrote) = vault.apply_edit(&edit_id, true)?;
        self.shared.tell(&vault, wrote);
        edit_out(&vault, edit)
    }

    /// Takes one saved edit back and keeps what was written after it. A page the edit made goes to the trash, unless
    /// it changed since.
    pub fn assistant_undo(&self, edit_id: String) -> Result<FfiAssistantEdit> {
        let mut vault = self.shared.settled()?;
        let (edit, wrote) = vault.undo_edit(&edit_id)?;
        self.shared.tell(&vault, wrote);
        edit_out(&vault, edit)
    }

    /// Declines a proposal or clears a completed action without erasing its inverse.
    pub fn assistant_dismiss(&self, edit_id: String) -> Result<()> {
        Ok(crate::inbox::dismiss(&self.shared, &edit_id)?)
    }

    /// The person has looked at these edits on the page or in the chat.
    pub fn assistant_mark_seen(&self, edit_ids: Vec<String>) -> Result<()> {
        Ok(lock(&self.shared.vault).mark_edits_seen(&edit_ids)?)
    }

    /// The upkeep switches the person has set. Without any, upkeep is off everywhere.
    pub fn assistant_upkeep_rules(&self) -> Result<Vec<FfiUpkeepRule>> {
        let vault = lock(&self.shared.vault);
        let pages = &vault.index().state.pages;
        let title = |id: &str| {
            pages
                .get(id)
                .map_or_else(String::new, |page| page.display_title().to_owned())
        };
        Ok(vault
            .upkeep_rules()?
            .into_iter()
            .map(|(scope, on)| match scope {
                Scope::Vault => FfiUpkeepRule {
                    scope: FfiUpkeepScope::Vault,
                    title: String::new(),
                    on,
                },
                Scope::Folder(page_id) => FfiUpkeepRule {
                    title: title(&page_id),
                    scope: FfiUpkeepScope::Folder { page_id },
                    on,
                },
                Scope::Page(page_id) => FfiUpkeepRule {
                    title: title(&page_id),
                    scope: FfiUpkeepScope::Page { page_id },
                    on,
                },
            })
            .collect())
    }

    /// Turns upkeep on or off for `scope`; `None` removes the switch, so that the nearest one above decides.
    pub fn assistant_set_upkeep(&self, scope: FfiUpkeepScope, on: Option<bool>) -> Result<()> {
        let scope = match scope {
            FfiUpkeepScope::Vault => Scope::Vault,
            FfiUpkeepScope::Folder { page_id } => Scope::Folder(page_id),
            FfiUpkeepScope::Page { page_id } => Scope::Page(page_id),
        };
        Ok(lock(&self.shared.vault).set_upkeep(scope, on)?)
    }

    /// Whether upkeep may look at `page_id`.
    pub fn assistant_upkeep_on(&self, page_id: String) -> Result<bool> {
        Ok(lock(&self.shared.vault).upkeep_on(&page_id)?)
    }

    /// Looks at the pages that changed since the last run, where upkeep is on, and leaves proposals; it never writes to
    /// a page. Asks no model when there is nothing to look at. A run that is stopped or fails after its first page
    /// returns what it has, with the reason in `notices`; only one with nothing to show throws.
    pub fn assistant_upkeep_run(
        &self,
        config: FfiAssistantConfig,
        request_id: String,
        api_key: Option<String>,
    ) -> Result<FfiUpkeepReport> {
        let shared = &self.shared;
        let mut report = FfiUpkeepReport {
            checked: 0,
            proposed: Vec::new(),
            waiting: 0,
            notices: Vec::new(),
        };
        let Some(running) = shared.assistant.start(&request_id, true)? else {
            report.notices.push("Upkeep is already running.".to_owned());
            return Ok(report);
        };
        let config = config_in(config);
        let due = shared.settled()?.upkeep_due()?;
        let mut left = due.len();
        for page in due.iter().take(UPKEEP_PAGES) {
            let looked = if running.cancelled() {
                Err(FfiAssistantError::Cancelled)
            } else {
                shared.upkeep_page(&config, api_key.as_deref(), &running, page)
            };
            match looked {
                Ok(Some((edits, notices))) => {
                    let vault = lock(&shared.vault);
                    for edit in edits {
                        match edit_out(&vault, edit) {
                            Ok(edit) => report.proposed.push(edit),
                            Err(error) => report.notices.push(error.to_string()),
                        }
                    }
                    report.notices.extend(notices);
                    report.checked += 1;
                    left -= 1;
                }
                Ok(None) => left -= 1,
                // What earlier pages gave is saved and worth showing.
                Err(error) if report.checked > 0 => {
                    report.notices.push(error.to_string());
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        report.waiting = left as u32;
        Ok(report)
    }
}

/// For a shell in Rust only.
impl VaultHandle {
    /// `assistant_check`, with whose failure it is and whether the model is proven.
    pub fn assistant_check_detail(
        &self,
        config: FfiAssistantConfig,
        api_key: Option<String>,
    ) -> AssistantCheckDetail {
        provider::check(&config_in(config), api_key.as_deref())
    }

    /// Has the model write from `text` alone, after `rules`: it is told nothing about the vault or a conversation, and
    /// nothing is saved. `config` is what the person agreed to: once another one is stored for this vault, nothing more
    /// is sent and this ends as `Cancelled`, as it does when `stop` says so.
    pub fn assistant_write(
        &self,
        config: FfiAssistantConfig,
        api_key: Option<&str>,
        request_id: &str,
        rules: &str,
        text: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<String> {
        let Some(running) = self.shared.assistant.start(request_id, false)? else {
            return Err(FfiAssistantError::Cancelled);
        };
        let config = config_in(config);
        // The request is registered first: a choice stored after this look cancels it.
        if lock(&self.shared.vault).assistant_config()?.as_ref() != Some(&config) {
            return Err(FfiAssistantError::Cancelled);
        }
        let stop = || stop() || running.cancelled();
        provider::admit(&config, &stop)?;
        let messages = [(Role::System, rules), (Role::Person, text)].map(|(role, text)| Message {
            role,
            text: text.to_owned(),
        });
        let answer = provider::complete(&config, api_key, &messages, &stop)?;
        if stop() {
            return Err(FfiAssistantError::Cancelled);
        }
        Ok(answer)
    }

    /// How many changed pages `assistant_upkeep_run` has to look at, for a shell that has to load a model first. It
    /// asks no model and writes nothing.
    pub fn assistant_upkeep_due(&self) -> Result<u32> {
        Ok(lock(&self.shared.vault).upkeep_due()?.len() as u32)
    }
}

#[cfg(test)]
mod tests;
