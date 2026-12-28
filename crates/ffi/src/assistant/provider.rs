//! One question to the chosen model, and the check behind the settings screen.
//!
//! A server is reached over HTTP from here on every platform, never through a proxy or a redirect to somewhere the
//! person did not type. Plain HTTP is for a model on this computer or the local network, and never carries a key.

use std::net::IpAddr;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use basa_vault::assistant::{Config, Provider};
use serde_json::{Value, json};
use ureq::http::Uri;

use super::{
    AssistantCheckDetail, FfiAssistantCheck, FfiAssistantCheckState as State, FfiAssistantError,
};

/// A local model on a slow machine can take minutes to answer.
const ANSWER_LIMIT: Duration = Duration::from_mins(10);
const CHECK_LIMIT: Duration = Duration::from_secs(20);
/// The longest answer asked of Claude's API, which wants a number.
const ANSWER_TOKENS: u32 = 8192;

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

/// The model's answer to `messages`. `stop` is asked several times a second.
pub(super) fn complete(
    config: &Config,
    key: Option<&str>,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    match config.provider {
        Provider::OpenAiCompatible => {
            let server = Server::new(&config.base_url, key)?;
            if config.model.trim().is_empty() {
                return Err(Failure::NotSetUp("Choose a model first.".to_owned()));
            }
            server.complete(config.model.trim(), messages, stop)
        }
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        _ => super::program::complete(config, messages, stop),
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        _ => {
            let _ = messages;
            Err(not_on_this_device())
        }
    }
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

/// Runs `job` on its own thread and waits for it, or for `stop`. A stopped job ends by its own time limit; its result
/// goes nowhere.
fn interruptible<T: Send + 'static>(
    stop: &dyn Fn() -> bool,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(job());
    });
    loop {
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return Ok(result),
            Err(RecvTimeoutError::Timeout) if stop() => return Err(Failure::Cancelled),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::Failed(
                    State::Unreachable,
                    "The request to the model ended unexpectedly.".to_owned(),
                ));
            }
        }
    }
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

    /// Sends one request and returns the reply's JSON.
    fn call(
        &self,
        route: &str,
        body: Option<&Value>,
        limit: Duration,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let mut settings = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(limit));
        if self.plain {
            settings = settings.proxy(None);
        }
        let agent: ureq::Agent = settings.build().into();
        let url = format!("{}{route}", self.base);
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
        let body = body.map(Value::to_string);
        let sent = interruptible(stop, move || {
            let reply = if let Some(body) = body {
                let mut request = agent.post(&url);
                for (name, value) in headers {
                    request = request.header(name, value);
                }
                request.send(body.as_bytes())
            } else {
                let mut request = agent.get(&url);
                for (name, value) in headers {
                    request = request.header(name, value);
                }
                request.call()
            }?;
            let status = reply.status().as_u16();
            Ok::<_, ureq::Error>((status, reply.into_body().read_to_string()?))
        })?;
        let (status, text) = sent.map_err(|error| {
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
        })?;
        let reply = serde_json::from_str::<Value>(&text);
        if (200..300).contains(&status) {
            return reply.map_err(|_| {
                Failure::Failed(
                    State::Rejected,
                    "The server's reply is not one a model gives. Check the address; it usually ends in /v1."
                        .to_owned(),
                )
            });
        }
        let detail = reply
            .ok()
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
            _ => format!("The server answered with error {status}.{detail}"),
        };
        Err(Failure::Failed(State::Rejected, message))
    }

    fn models(&self) -> Result<Vec<String>, Failure> {
        // Claude's API lists 20 models unless asked for more
        let route = if self.claude {
            "/models?limit=1000"
        } else {
            "/models"
        };
        let reply = self.call(route, None, CHECK_LIMIT, &|| false)?;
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

    fn complete(
        &self,
        model: &str,
        messages: &[Message],
        stop: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        let turn = |message: &Message| {
            json!({
                "role": match message.role {
                    Role::System => "system",
                    Role::Person => "user",
                    Role::Assistant => "assistant",
                },
                "content": message.text,
            })
        };
        let (answer, cut) = if self.claude {
            let system: Vec<&str> = messages
                .iter()
                .filter(|message| message.role == Role::System)
                .map(|message| message.text.as_str())
                .collect();
            let turns: Vec<Value> = messages
                .iter()
                .filter(|message| message.role != Role::System)
                .map(turn)
                .collect();
            let body = json!({"model": model, "max_tokens": ANSWER_TOKENS, "system": system.join("\n\n"),
                "messages": turns});
            let reply = self.call("/messages", Some(&body), ANSWER_LIMIT, stop)?;
            let text: String = reply["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|block| block["text"].as_str())
                .collect();
            (text, reply["stop_reason"] == "max_tokens")
        } else {
            let turns: Vec<Value> = messages.iter().map(turn).collect();
            let body = json!({"model": model, "stream": false, "messages": turns});
            let reply = self.call("/chat/completions", Some(&body), ANSWER_LIMIT, stop)?;
            let choice = &reply["choices"][0];
            (
                choice["message"]["content"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                choice["finish_reason"] == "length",
            )
        };
        if cut {
            return Err(Failure::Failed(
                State::Rejected,
                "The answer was cut off because it was too long. Ask for less at once.".to_owned(),
            ));
        }
        if answer.trim().is_empty() {
            return Err(Failure::Failed(
                State::Rejected,
                "The model gave no answer.".to_owned(),
            ));
        }
        Ok(answer)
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
