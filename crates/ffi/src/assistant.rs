//! The in-app assistant: questions, the edits that come out of them, and upkeep.
//!
//! Every call that asks a model blocks until it has answered, so the shells make it off their main thread; the vault is
//! locked only for the reads and writes around it, never across a request. Only a person opting into immediate
//! text edits can skip review. Upkeep and requests originating on a page always leave proposals. What is
//! stored, and how an edit reaches a page, is in `basa_vault::assistant`.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod acp;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod orca;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod program;
mod protocol;
mod provider;
mod talk;
mod tools;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use basa_core::diff;
use basa_core::model::PageId;
use basa_core::vault_paths::is_in_trash;
use basa_vault::assistant::{
    Action, AssistantError, Config, CustomProgram, Edit, EditState, Origin, Provider, Scope,
    Source, Turn,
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
Do not restyle, shorten, translate or add knowledge. The person reviews each suggestion and dislikes being bothered, so most pages need none: answer {"reply": "", "edits": []} then. Never repeat a suggestion listed in "declined"."#;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAssistantRole {
    Person,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantTurn {
    pub role: FfiAssistantRole,
    pub text: String,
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
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAssistantRequest {
    /// Names the request for `assistant_progress` and `assistant_cancel`.
    pub request_id: String,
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
    /// The whole conversation before `prompt`.
    pub history: Vec<FfiAssistantTurn>,
    pub allow_edits: bool,
    /// True for review and mandatory for any thread containing a page-authored request.
    pub propose_only: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiAssistantReply {
    pub text: String,
    /// The pages the model was given, the open one first.
    pub pages_read: Vec<FfiPageRef>,
    pub edits: Vec<FfiAssistantEdit>,
    /// What the person should know about edits that were left out or not saved.
    pub notices: Vec<String>,
    /// Unstructured prose, not an edit receipt.
    pub plain_text: bool,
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

fn edit_out(vault: &Vault, edit: Edit) -> Result<FfiAssistantEdit> {
    let review = vault.review_edit(&edit)?;
    let creates_page = edit.creates.is_some();
    let operation = match &edit.action {
        Some(Action::PersonalTask) => FfiAssistantOperation::PersonalTask,
        Some(Action::Properties { .. }) => FfiAssistantOperation::Properties,
        Some(Action::Rename { .. }) => FfiAssistantOperation::Rename,
        Some(Action::Move { .. }) => FfiAssistantOperation::Move,
        None if creates_page => FfiAssistantOperation::Create,
        None => FfiAssistantOperation::Text,
    };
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
        state: match edit.state {
            EditState::Proposed => FfiAssistantEditState::Proposed,
            EditState::Applied => FfiAssistantEditState::Applied,
            EditState::Undone => FfiAssistantEditState::Undone,
        },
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

fn turns(history: &[FfiAssistantTurn]) -> Vec<Turn> {
    history
        .iter()
        .map(|turn| Turn {
            by_person: turn.role == FfiAssistantRole::Person,
            text: turn.text.clone(),
        })
        .collect()
}

// ---------------------------------------------------------------- running requests

#[derive(Default)]
struct Run {
    line: String,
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
    early: Mutex<HashSet<String>>,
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
                lock(&self.early).insert(id.to_owned());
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
        if lock(&self.early).remove(id) {
            return Err(FfiAssistantError::Cancelled);
        }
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

    fn progress(&self, line: String) {
        if let Some(run) = self.runs.all().get_mut(&self.id) {
            run.line = line;
        }
    }

    /// From here on a cancel comes too late and says so; `Cancelled` when one came before.
    fn save(&self) -> Result<()> {
        match self.runs.all().get_mut(&self.id) {
            Some(run) if !run.cancelled => {
                run.saving = true;
                "Saving".clone_into(&mut run.line);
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

    fn tell(&self, vault: &MutexGuard<'_, Vault>, changed: Vec<PageId>) {
        if !changed.is_empty() {
            self.publish(
                vault,
                changed,
                Vec::new(),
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
        let history: Vec<Message> = request
            .history
            .iter()
            // A resumed conversation can contain a native tool transcript from an
            // older client. Don't teach the model to repeat it on the next turn.
            .filter(|turn| {
                turn.role == FfiAssistantRole::Person || !protocol::protocol_text(&turn.text)
            })
            .map(|turn| Message {
                role: match turn.role {
                    FfiAssistantRole::Person => Role::Person,
                    FfiAssistantRole::Assistant => Role::Assistant,
                },
                text: turn.text.clone(),
            })
            .collect();
        let edits = match (request.allow_edits, request.propose_only) {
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
        messages.extend_from_slice(talk::recent(&history));
        let stop = || running.cancelled();
        let progress = |line| running.progress(line);
        let mut talk = Talk {
            shared: self,
            config,
            key,
            stop: &stop,
            progress: &progress,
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
                    question["open_page"] = talk.shown(&vault, page, usize::MAX);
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
        self.finish(config, request, answer, &talk.order, talk.access, notices)
    }

    /// Saves what the answer asks for and describes it.
    fn finish(
        &self,
        config: &Config,
        request: &FfiAssistantRequest,
        answer: Answer,
        read: &[PageId],
        access: Access<'_>,
        mut notices: Vec<String>,
    ) -> Result<FfiAssistantReply> {
        let mut vault = self.settled()?;
        let mut changed = Vec::new();
        let text = if answer.reply.is_empty() && !answer.edits.is_empty() {
            "Review the change details.".to_owned()
        } else {
            answer.reply
        };
        notices.extend(answer.notices);
        let mut edits = Vec::new();
        for planned in answer.edits {
            if !access.can_propose(&vault, &planned) {
                notices
                    .push("An edit was left out because its target is no longer in scope.".into());
                continue;
            }
            let edit = match propose(&mut vault, config, Origin::Conversation, planned) {
                Ok(edit) => edit,
                Err(error) => {
                    notices.push(format!("An edit was left out: {error}"));
                    continue;
                }
            };
            if request.propose_only
                || !access.scope.direct(&edit.page_id)
                || edit.action.is_some()
                || edit.creates.is_some()
            {
                edits.push(edit);
                continue;
            }
            match vault.apply_edit(&edit.id, false) {
                Ok((edit, wrote)) => {
                    changed.extend(wrote);
                    edits.push(edit);
                }
                // The person changed the same text meanwhile: theirs stays, and the edit waits for them.
                Err(AssistantError::Stale(problem)) => {
                    notices.push(format!("{} was not changed: {problem}", edit.title));
                    edits.push(edit);
                }
                Err(error) => {
                    notices.push(format!("{} was not changed: {error}", edit.title));
                    edits.push(edit);
                }
            }
        }
        self.tell(&vault, changed);
        let edits = edits_out(&vault, edits, &mut notices);
        let state = &vault.index().state;
        Ok(FfiAssistantReply {
            text,
            pages_read: read
                .iter()
                .filter_map(|id| state.pages.get(id))
                .map(|page| lists::page_ref(state, page))
                .collect(),
            edits,
            notices,
            plain_text: answer.plain_text,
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
        let progress = |_| {};
        let mut talk = Talk {
            shared: self,
            config,
            key,
            stop: &stop,
            progress: &progress,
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
            let question = json!({
                "request": "Look after this page.",
                "page": talk.pages[page].shown(page, usize::MAX),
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
            match propose(&mut vault, config, Origin::Upkeep, planned) {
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

fn propose(
    vault: &mut Vault,
    config: &Config,
    origin: Origin,
    planned: Planned,
) -> std::result::Result<Edit, AssistantError> {
    let source = |summary| Source {
        origin,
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

    /// One line about what a running request is doing; `None` when it is not running.
    pub fn assistant_progress(&self, request_id: String) -> Option<String> {
        let runs = self.shared.assistant.all();
        runs.get(&request_id).map(|run| run.line.clone())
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

    /// Turns a proposal down, or removes the record of a finished edit. The page stays as it is.
    pub fn assistant_dismiss(&self, edit_id: String) -> Result<()> {
        Ok(lock(&self.shared.vault).dismiss_edit(&edit_id)?)
    }

    /// The person has looked at these edits on the page or in the chat.
    pub fn assistant_mark_seen(&self, edit_ids: Vec<String>) -> Result<()> {
        Ok(lock(&self.shared.vault).mark_edits_seen(&edit_ids)?)
    }

    /// Saves a conversation word for word in a page under Sources and returns the page. A repeat only adds the turns
    /// that are not saved yet.
    pub fn assistant_save_conversation(
        &self,
        conversation_id: String,
        local_date: String,
        model: String,
        turns: Vec<FfiAssistantTurn>,
    ) -> Result<String> {
        convert::validate_local_date(&local_date).map_err(|error| FfiAssistantError::Vault {
            message: error.to_string(),
        })?;
        let mut vault = self.shared.settled()?;
        let (page, wrote) =
            vault.save_conversation(&conversation_id, &local_date, &model, &self::turns(&turns))?;
        self.shared.tell(&vault, wrote);
        Ok(page)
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
