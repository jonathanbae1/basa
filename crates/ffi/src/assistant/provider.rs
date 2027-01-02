//! One question to the chosen model, and the check behind the settings screen.
//!
//! A server is reached over HTTP from here on every platform, never through a proxy or a redirect to somewhere the
//! person did not type. Plain HTTP is for a model on this computer or the local network, and never carries a key.

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
use std::borrow::Cow;
use std::net::IpAddr;
use std::time::Duration;

use basa_vault::assistant::{Config, Provider};
use serde_json::{Map, Value};
use ureq::http::Uri;

use super::{
    AssistantCheckDetail, FfiAssistantCheck, FfiAssistantCheckState as State, FfiAssistantError,
};

mod http;
mod preview;
mod wire;

#[cfg(test)]
mod stream_tests;

pub(super) use preview::{protocol_text, strict_object};

/// A local model on a slow machine can take minutes to answer.
pub(super) const ANSWER_LIMIT: Duration = Duration::from_mins(10);
const CHECK_LIMIT: Duration = Duration::from_secs(20);
/// The tool whose arguments are a native route's answer, shown as they arrive.
const FINISH_TOOL: &str = "finish_turn";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    System,
    Person,
    Assistant,
}

#[derive(Clone)]
pub(super) struct Message {
    pub role: Role,
    pub text: String,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Message {
        Message {
            role,
            text: text.into(),
        }
    }
}

/// A tool a model with native calls is offered.
#[derive(Clone)]
pub(super) struct ToolSpec {
    pub name: String,
    pub description: String,
    /// The JSON schema of its argument object.
    pub schema: Value,
}

#[derive(Clone)]
pub(super) struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Map<String, Value>,
}

/// The calls of one native reply, with what the provider wants sent back along with their results.
#[derive(Clone)]
pub(super) struct Batch {
    pub calls: Vec<ToolCall>,
    text: String,
    /// The content of Claude's reply, whose thoughts have to come back unchanged.
    blocks: Vec<Value>,
}

impl Batch {
    /// What sending these calls back takes, their results aside.
    pub fn bytes(&self) -> usize {
        /// The wrapping of a call and of its result.
        const WRAPPING: usize = 128;
        let wrapping = self.calls.len() * WRAPPING;
        if !self.blocks.is_empty() {
            // Claude's own content holds the calls, and comes back whole
            return wrapping
                + self
                    .blocks
                    .iter()
                    .map(|block| block.to_string().len())
                    .sum::<usize>();
        }
        wrapping
            + self.text.len()
            + self
                .calls
                .iter()
                .map(|call| {
                    let arguments = serde_json::to_string(&call.arguments);
                    2 * call.id.len() + call.name.len() + arguments.map_or(0, |text| text.len())
                })
                .sum::<usize>()
    }
}

/// What this turn added after the conversation.
#[derive(Clone)]
pub(super) enum Step {
    Message(Message),
    /// A batch of calls and, in the same order, the result of each.
    Tools {
        batch: Batch,
        results: Vec<String>,
    },
}

pub(super) struct Ask<'a> {
    pub messages: &'a [Message],
    pub steps: &'a [Step],
    /// Empty unless the model has native calls; its reply is then a text frame.
    pub tools: &'a [ToolSpec],
}

pub(super) enum Output {
    /// The text of the reply. Empty for native calls that cannot be run as they came.
    Frame(String),
    /// Calls of offered tools, each with one argument object and an id of its own.
    Calls(Batch),
}

pub(super) enum Preview<'a> {
    /// More of the answer's text.
    Delta(&'a str),
    /// What was shown of this reply does not count.
    Reset,
    /// The tokens the provider says one reply took; not given when it does not say.
    Usage { input: u64, output: u64 },
}

/// Where the answer is shown while it arrives.
pub(super) struct Live<'a> {
    /// Given the fields that came before an answer's `"text"`; true lets the text show as it arrives.
    pub admit: &'a dyn Fn(&Map<String, Value>) -> bool,
    pub emit: &'a dyn Fn(Preview<'_>),
}

/// Why there is no answer. `Failed` says which state the settings screen shows for it.
pub(super) enum Failure {
    Cancelled,
    NotSetUp(String),
    /// Upkeep was switched off for a page that would have been sent.
    SwitchedOff,
    Failed(State, String),
}

impl From<Failure> for FfiAssistantError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Cancelled | Failure::SwitchedOff => FfiAssistantError::Cancelled,
            Failure::NotSetUp(message) => FfiAssistantError::NotSetUp { message },
            Failure::Failed(_, message) => FfiAssistantError::Provider { message },
        }
    }
}

/// Fails when the program was chosen through Orca and Orca does not offer it now.
pub(super) fn admit(config: &Config, stop: &dyn Fn() -> bool) -> Result<(), Failure> {
    if !config.via_orca {
        return Ok(());
    }
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    return super::orca::admit(config, stop);
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = stop;
        Err(not_on_this_device())
    }
}

/// The model's answer to `messages` as text, without tools. `stop` is asked several times a second.
pub(super) fn complete(
    config: &Config,
    key: Option<&str>,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let plain = Ask {
        messages,
        steps: &[],
        tools: &[],
    };
    match ask(config, key, &plain, None, stop)? {
        Output::Frame(text) if !text.trim().is_empty() => Ok(text),
        _ => Err(wire::rejected("The model gave no answer.")),
    }
}

/// Whether the model takes tools and returns calls of them. Only for providers known to; an address or a list of
/// models proves nothing.
pub(super) fn native(config: &Config) -> bool {
    if config.provider != Provider::OpenAiCompatible {
        return false;
    }
    let model = config.model.trim();
    let Ok(uri) = config.base_url.trim().parse::<Uri>() else {
        return false;
    };
    uri.scheme_str() == Some("https")
        && match uri.host().map(str::to_ascii_lowercase).as_deref() {
            Some("api.anthropic.com") => model.starts_with("claude-"),
            Some("api.openai.com") => {
                ["gpt-4", "gpt-5", "o3", "o4"]
                    .iter()
                    .any(|family| model.starts_with(family))
                    && !["audio", "realtime", "search", "instruct"]
                        .iter()
                        .any(|other| model.contains(other))
            }
            _ => false,
        }
}

/// A local Ollama model advertises capabilities individually. Ask the selected loopback
/// installation about that exact model before choosing the turn's grammar. No prompt,
/// credentials or page data go to discovery, and custom endpoints are never probed.
pub(super) fn profile(
    config: &Config,
    key: Option<&str>,
    stop: &dyn Fn() -> bool,
) -> Result<(bool, Option<usize>), Failure> {
    if native(config) {
        return Ok((true, None));
    }
    let base = config.base_url.trim().trim_end_matches('/');
    if config.provider != Provider::OpenAiCompatible
        || key.is_some_and(|s| !s.trim().is_empty())
        || !matches!(
            base,
            "http://localhost:11434/v1" | "http://127.0.0.1:11434/v1" | "http://[::1]:11434/v1"
        )
    {
        return Ok((false, None));
    }
    let server = Server::new(base.trim_end_matches("/v1"), None)?;
    let model = config.model.trim();
    if !server.model_tools(model, stop)? {
        return Ok((false, None));
    }
    Ok((true, Some(server.running_window(model, stop)?)))
}

/// The model's next reply in a turn. The reply's answer text is shown through `live` while it arrives, where the
/// transport can separate it. Nothing is shown after `stop` says so.
pub(super) fn ask(
    config: &Config,
    key: Option<&str>,
    ask: &Ask<'_>,
    live: Option<&Live<'_>>,
    stop: &dyn Fn() -> bool,
) -> Result<Output, Failure> {
    let mut shown = preview::Shown::new(live);
    let reply = match config.provider {
        Provider::OpenAiCompatible => {
            let server = Server::new(&config.base_url, key)?;
            let model = config.model.trim();
            if model.is_empty() {
                return Err(Failure::NotSetUp("Choose a model first.".to_owned()));
            }
            server.turn(model, ask, &mut shown, stop)
        }
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        _ => super::program::complete(config, &flat(ask), &mut |piece| shown.push(piece), stop)
            .map(Output::Frame),
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        _ => Err(not_on_this_device()),
    };
    match &reply {
        Ok(Output::Frame(text)) if !text.is_empty() => {}
        Ok(Output::Calls(_)) => {}
        // the person stopped it: no more events
        Err(Failure::Cancelled) => {}
        _ => shown.reset(),
    }
    reply
}

/// The conversation as messages only, for a program, which has no native calls.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn flat<'a>(ask: &Ask<'a>) -> Cow<'a, [Message]> {
    if ask.steps.is_empty() {
        return Cow::Borrowed(ask.messages);
    }
    let later = ask.steps.iter().map(|step| match step {
        Step::Message(message) => message.clone(),
        Step::Tools { batch, results } => {
            let results: Vec<String> = batch
                .calls
                .iter()
                .zip(results)
                .map(|(call, result)| format!("Result of {}: {result}", call.name))
                .collect();
            Message::new(Role::Person, results.join("\n"))
        }
    });
    Cow::Owned(ask.messages.iter().cloned().chain(later).collect())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn not_on_this_device() -> Failure {
    Failure::Failed(
        State::NotInstalled,
        "This assistant is a program, which only Basa on a computer can start.".to_owned(),
    )
}

const READY: &str = "Ready.";
const UNVERIFIED: &str = "Signed in. The first question shows whether this model works.";

pub(super) fn check(config: &Config, key: Option<&str>) -> AssistantCheckDetail {
    if let Err(failure) = admit(config, &|| false) {
        return AssistantCheckDetail {
            check: failed(failure),
            model_unverified: false,
            host_refused: true,
        };
    }
    let checked = match config.provider {
        Provider::OpenAiCompatible => {
            Server::new(&config.base_url, key).and_then(|server| server.models())
        }
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        _ => super::program::check(config),
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        _ => Err(not_on_this_device()),
    };
    let (check, model_unverified) = match checked {
        Ok(models) => judge(config, models),
        Err(failure) => (failed(failure), false),
    };
    AssistantCheckDetail {
        check,
        model_unverified,
        host_refused: false,
    }
}

fn failed(failure: Failure) -> FfiAssistantCheck {
    let (state, message) = match failure {
        Failure::NotSetUp(message) => (State::Rejected, message),
        Failure::Failed(state, message) => (state, message),
        Failure::Cancelled | Failure::SwitchedOff => (State::Unreachable, "Stopped.".to_owned()),
    };
    FfiAssistantCheck {
        state,
        message,
        models: Vec::new(),
    }
}

/// What the check says about a model that answers from `models`, and whether the chosen one is still unproven.
fn judge(config: &Config, models: Vec<String>) -> (FfiAssistantCheck, bool) {
    let model = config.model.trim();
    match config.provider {
        Provider::CustomCli => {
            let message = "The program is there. The first question shows whether it answers.";
            return ready(message.to_owned(), models, true);
        }
        Provider::Codex | Provider::ClaudeCode => return signed_in(model, agent_models(config)),
        _ => {}
    }
    let server = config.provider == Provider::OpenAiCompatible;
    // pi takes how long to think after the model, as in `openai/gpt-5.2:high`
    let offered = |name: &String| {
        name == model
            || config.provider == Provider::Pi
                && model
                    .strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.starts_with(':'))
    };
    // omp lists the Mac's own model without a sign-in, but answers with it only when it is chosen
    let signed_out = config.provider == Provider::Omp
        && model.is_empty()
        && models.iter().all(|name| name.starts_with("apple/"));
    let (state, message) = if signed_out {
        (
            State::NotSignedIn,
            "omp is not signed in. Run `omp login` in a terminal, or choose the model on this Mac."
                .to_owned(),
        )
    } else if server && models.is_empty() {
        (
            State::Rejected,
            "The server answers but has no models yet.".to_owned(),
        )
    } else if model.is_empty() || models.iter().any(offered) {
        (State::Ready, READY.to_owned())
    } else if models.is_empty() {
        (
            State::Rejected,
            "The program offers no choice of models. Leave the model empty.".to_owned(),
        )
    } else {
        let who = if server { "server" } else { "program" };
        (
            State::Rejected,
            format!("The {who} has no model named {model}."),
        )
    };
    let check = FfiAssistantCheck {
        state,
        message,
        models,
    };
    (check, false)
}

fn ready(message: String, models: Vec<String>, unverified: bool) -> (FfiAssistantCheck, bool) {
    let check = FfiAssistantCheck {
        state: State::Ready,
        message,
        models,
    };
    (check, unverified)
}

/// The models of Codex or Claude Code, from Orca when the agent is chosen there. The error is why there is no list.
fn agent_models(config: &Config) -> Result<Vec<String>, String> {
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    let listed = if config.via_orca {
        super::orca::models(config)
    } else {
        super::program::models(config)
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    let listed = {
        let _ = config;
        Err(not_on_this_device())
    };
    listed.map_err(|problem| FfiAssistantError::from(problem).to_string())
}

/// The verdict on a signed-in program, which works without a list of its models too. Without a name it uses its own
/// default.
fn signed_in(model: &str, listed: Result<Vec<String>, String>) -> (FfiAssistantCheck, bool) {
    let (models, problem) = match listed {
        Ok(models) => (models, None),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    let unverified = !model.is_empty() && !models.iter().any(|name| name == model);
    let message = match (unverified, problem) {
        (false, None) => READY.to_owned(),
        (false, Some(problem)) => format!("Ready, but without a list of models. {problem}"),
        (true, None) => UNVERIFIED.to_owned(),
        (true, Some(problem)) => format!("{UNVERIFIED} {problem}"),
    };
    ready(message, models, unverified)
}

struct Server {
    base: String,
    key: Option<String>,
    /// Claude's own API: other routes and headers than the OpenAI-compatible ones.
    claude: bool,
    plain: bool,
    /// The address without its path, for messages: a server on this computer can keep a secret in the path.
    origin: String,
}

impl Server {
    fn new(base_url: &str, key: Option<&str>) -> Result<Server, Failure> {
        let not_set_up = |message: &str| Failure::NotSetUp(message.to_owned());
        let base = base_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(not_set_up("Enter the address of the model's server."));
        }
        let invalid = || {
            not_set_up("The server address is not valid. It looks like http://localhost:11434/v1.")
        };
        let uri: Uri = base.parse().map_err(|_| invalid())?;
        let host = uri.host().ok_or_else(invalid)?.to_ascii_lowercase();
        let authority = uri.authority().ok_or_else(invalid)?;
        if authority.as_str().contains('@') || base.contains(['?', '#']) {
            return Err(invalid());
        }
        let key = key.map(str::trim).filter(|key| !key.is_empty());
        if key.is_some_and(|key| !key.chars().all(|c| c.is_ascii_graphic())) {
            return Err(not_set_up("The key has characters a key cannot have."));
        }
        let plain = match uri.scheme_str() {
            Some("https") => false,
            Some("http") if !is_local(&host) => {
                return Err(not_set_up(
                    "Use https for a server outside this computer and your local network.",
                ));
            }
            Some("http") if key.is_some() => {
                return Err(not_set_up(
                    "A key is only sent over https. Remove the key or use an https address.",
                ));
            }
            Some("http") => true,
            _ => return Err(invalid()),
        };
        let origin = format!(
            "{}://{}",
            uri.scheme_str().unwrap_or_default(),
            uri.authority().map_or("", |authority| authority.as_str())
        );
        Ok(Server {
            base: base.to_owned(),
            key: key.map(str::to_owned),
            claude: host == "api.anthropic.com",
            plain,
            origin,
        })
    }

    /// Sends one request and gives each piece of a successful reply to `read`.
    fn call(
        &self,
        route: &str,
        body: Option<String>,
        limit: Duration,
        stop: &dyn Fn() -> bool,
        read: &mut dyn FnMut(&[u8]) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let mut settings = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(limit));
        if self.plain {
            settings = settings.proxy(None);
        }
        let agent: ureq::Agent = settings.build().into();
        let mut headers = vec![("content-type", "application/json".to_owned())];
        if self.claude {
            headers.push(("anthropic-version", "2023-06-01".to_owned()));
        }
        if let Some(key) = &self.key {
            headers.push(if self.claude {
                ("x-api-key", key.clone())
            } else {
                ("authorization", format!("Bearer {key}"))
            });
        }
        // only the settings check, which sends no body, quotes the server; a question's errors never do
        let quote = body.is_none();
        let request = http::Request {
            url: format!("{}{route}", self.base),
            headers,
            body,
        };
        // what an error reply says
        let mut refusal = Vec::new();
        let status = http::exchange(agent, request, stop, |status, bytes| {
            if (200..300).contains(&status) {
                return read(bytes);
            }
            if refusal.len() < 64 << 10 {
                refusal.extend_from_slice(bytes);
            }
            Ok(())
        })
        .map_err(|broken| match broken {
            http::Broken::Stopped => Failure::Cancelled,
            http::Broken::Refused(failure) => failure,
            http::Broken::TooLong => wire::rejected("The model answered with too much text."),
            http::Broken::Cut => Failure::Failed(
                State::Unreachable,
                "The connection to the model ended before its answer was complete.".to_owned(),
            ),
            http::Broken::Late => Failure::Failed(
                State::Unreachable,
                "The model took too long to answer.".to_owned(),
            ),
            http::Broken::Unreached(error) => self.unreached(error),
        })?;
        if (200..300).contains(&status) {
            return Ok(());
        }
        let detail = serde_json::from_slice::<Value>(&refusal)
            .ok()
            .filter(|_| quote)
            .and_then(|reply| {
                let error = &reply["error"];
                error["message"]
                    .as_str()
                    .or_else(|| error.as_str())
                    .map(|text| format!(" It says: {}", clip(text)))
            })
            .unwrap_or_default();
        let message = match status {
            401 | 403 => "The server refused the key. Check it in the assistant's settings.".into(),
            404 => format!("The server does not know this address or model.{detail}"),
            300..=399 => {
                "The address leads to another one. Enter the final address itself.".to_owned()
            }
            429 => format!("The provider's limit is reached. Try again later.{detail}"),
            _ if quote => format!("The server answered with error {status}.{detail}"),
            _ => format!(
                "The server answered with error {status}. Check the model's name and limits, or try again later."
            ),
        };
        Err(Failure::Failed(State::Rejected, message))
    }

    fn unreached(&self, error: ureq::Error) -> Failure {
        let message = match error {
            ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve)
            | ureq::Error::Io(_)
            | ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed => format!(
                "Nothing answers at {}. Check the address and that the model is running.",
                self.origin
            ),
            ureq::Error::Timeout(_) => "The model took too long to answer.".to_owned(),
            error => format!("The model's server could not be reached: {error}"),
        };
        Failure::Failed(State::Unreachable, message)
    }

    fn model_tools(&self, model: &str, stop: &dyn Fn() -> bool) -> Result<bool, Failure> {
        let mut body = Vec::new();
        let request = serde_json::json!({"model":model}).to_string();
        let result = self.call(
            "/api/show",
            Some(request),
            CHECK_LIMIT,
            stop,
            &mut |bytes| {
                body.extend_from_slice(bytes);
                Ok(())
            },
        );
        match result {
            Ok(()) => {
                let info: Value = serde_json::from_slice(&body).map_err(|_| {
                    wire::rejected("Could not read the local model's capabilities.")
                })?;
                Ok(info["capabilities"]
                    .as_array()
                    .is_some_and(|capabilities| capabilities.iter().any(|c| c == "tools")))
            }
            // A compatible server need not implement the Ollama metadata endpoint.
            Err(Failure::Failed(State::Rejected, _)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The checkpoint's theoretical maximum is often much larger than the
    /// context actually allocated by the local server. A cold model isn't in ps.
    fn running_window(&self, model: &str, stop: &dyn Fn() -> bool) -> Result<usize, Failure> {
        let mut body = Vec::new();
        self.call("/api/ps", None, CHECK_LIMIT, stop, &mut |bytes| {
            body.extend_from_slice(bytes);
            Ok(())
        })?;
        let reply: Value = serde_json::from_slice(&body)
            .map_err(|_| wire::rejected("Could not read the active model's context size."))?;
        Ok(reply["models"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["name"] == model || entry["model"] == model)
            .and_then(|entry| entry["context_length"].as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0)
            .unwrap_or(4096))
    }

    fn models(&self) -> Result<Vec<String>, Failure> {
        // Claude's API lists 20 models unless asked for more
        let route = if self.claude {
            "/models?limit=1000"
        } else {
            "/models"
        };
        let mut body = Vec::new();
        self.call(route, None, CHECK_LIMIT, &|| false, &mut |bytes| {
            body.extend_from_slice(bytes);
            Ok(())
        })?;
        let reply: Value = serde_json::from_slice(&body).map_err(|_| {
            wire::rejected(
                "The server's reply is not one a model gives. Check the address; it usually ends in /v1.",
            )
        })?;
        let mut models: Vec<String> = reply["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| model["id"].as_str())
            .filter(|id| {
                // models that do not answer in text
                let id = id.to_ascii_lowercase();
                ![
                    "embed",
                    "whisper",
                    "tts",
                    "dall-e",
                    "moderation",
                    "transcribe",
                ]
                .iter()
                .any(|other| id.contains(other))
            })
            .map(str::to_owned)
            .collect();
        models.sort();
        Ok(models)
    }

    /// One request for the model's next reply. A framed reply is its text; a native one its `finish_turn` arguments.
    fn turn(
        &self,
        model: &str,
        ask: &Ask<'_>,
        shown: &mut preview::Shown<'_>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Output, Failure> {
        let framed = ask.tools.is_empty();
        let mut body = wire::request(self.claude, model, ask);
        if self.plain && !framed {
            // Local tools use the same validated terminal call, without a forced choice.
            body.as_object_mut()
                .expect("chat request")
                .remove("tool_choice");
            body["max_completion_tokens"] = Value::from(1024);
        }
        // counted only when asked for; other servers may refuse the parameter
        if self.origin.eq_ignore_ascii_case("https://api.openai.com") {
            body["stream_options"] = serde_json::json!({"include_usage": true});
        }
        let body = body.to_string();
        let route = if self.claude {
            "/messages"
        } else {
            "/chat/completions"
        };
        let mut reading = wire::Reading::new(self.claude);
        self.call(route, Some(body), ANSWER_LIMIT, stop, &mut |bytes| {
            reading.push(bytes, &mut |heard| match heard {
                wire::Heard::Text(text) if framed => shown.push(text),
                wire::Heard::Call {
                    index: 0,
                    name: FINISH_TOOL,
                    arguments,
                } if !framed => shown.push(arguments),
                // other calls beside the answer: it does not count
                wire::Heard::Call { .. } if !framed => shown.reset(),
                _ => {}
            })
        })?;
        reading.finish(ask, &mut |input, output| shown.usage(input, output))
    }
}

pub(super) fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 300 {
        return text;
    }
    text.chars().take(300).chain(['…']).collect()
}

/// A server on this computer or the local network: usually a small model with a short context.
pub(super) fn local_model(config: &Config) -> bool {
    config.provider == Provider::OpenAiCompatible
        && config.base_url.trim().parse::<Uri>().is_ok_and(|uri| {
            uri.host()
                .is_some_and(|h| is_local(&h.to_ascii_lowercase()))
        })
}

/// This computer or the local network: the only places plain HTTP may go.
fn is_local(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(url: &str, key: Option<&str>) -> bool {
        matches!(Server::new(url, key), Err(Failure::NotSetUp(_)))
    }

    #[test]
    fn only_a_model_somebody_listed_is_called_ready() {
        let listed = || Ok(vec!["known".to_owned()]);
        let verdict = |model, listed| {
            let (check, unverified) = signed_in(model, listed);
            assert_eq!(check.state, State::Ready);
            (check.message, unverified)
        };
        assert_eq!(verdict("known", listed()), (READY.to_owned(), false));
        assert_eq!(verdict("typed", listed()), (UNVERIFIED.to_owned(), true));
        assert_eq!(verdict("", listed()), (READY.to_owned(), false));
        let (message, unverified) = verdict("typed", Err("Why.".to_owned()));
        assert!(message.ends_with("Why.") && unverified);
        let (message, unverified) = verdict("", Err("Why.".to_owned()));
        assert!(message.ends_with("Why.") && !unverified);
    }

    #[test]
    fn an_unreachable_server_is_named_without_its_path() {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = gone.local_addr().unwrap();
        drop(gone);
        let server = Server::new(&format!("http://{address}/hidden/v1"), None);
        let Err(Failure::Failed(State::Unreachable, message)) =
            server.and_then(|server| server.models())
        else {
            panic!("answered");
        };
        assert!(
            message.contains(&address.to_string()) && !message.contains("hidden"),
            "{message}"
        );
    }

    #[test]
    fn plain_http_stays_local_and_never_carries_a_key() {
        for local in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1/",
            "http://192.168.0.4:1234/v1",
            "http://studio.local:1234/v1",
            "http://[::1]:1234/v1",
        ] {
            assert!(!refused(local, None), "{local}");
            assert!(refused(local, Some("k")), "{local}");
        }
        for other in [
            "http://example.com/v1",
            "http://8.8.8.8/v1",
            "http://localhost.example.com/v1",
            "http://localhost@example.com/v1",
            "https://user:pass@example.com/v1",
            "https://example.com/v1?x=1",
            "ftp://localhost/v1",
            "",
        ] {
            assert!(refused(other, None), "{other}");
        }
        assert!(!refused("https://example.com/v1", Some("k")));
        assert!(refused("https://example.com/v1", Some("k\r\nx: y")));
    }
}
