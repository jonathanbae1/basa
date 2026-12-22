//! Orca as the place agents are chosen from.
//!
//! Orca runs agents in its own app, with their tools and in the person's projects, so Basa never asks it to. It only asks
//! a running Orca which agents it offers and which models they have. Of the answer it uses the ids it knows itself and
//! names of models; the agent is then found and started by Basa, without tools, like one chosen directly. See
//! <https://orca.dev/docs/cli/reference>.

use std::path::Path;
use std::time::Duration;

use basa_vault::assistant::Config;
use serde_json::Value;

use super::program::{CHECK_LIMIT, Program, answering, args, known, scratch};
use super::provider::{Failure, clip};
use super::{FfiAssistantCheckState as State, FfiAssistantError, FfiAssistantHostCheck};

/// Orca may have to ask the agent for its models first.
const MODELS_LIMIT: Duration = Duration::from_mins(1);

/// The result of one of Orca's commands.
fn call(
    orca: &Program,
    folder: &Path,
    command: &[&str],
    limit: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<Value, Failure> {
    let done = orca.run(&args(command), folder, String::new(), limit, stop)?;
    let Ok(mut reply) = serde_json::from_str::<Value>(done.out.trim()) else {
        let said = if done.err.trim().is_empty() {
            &done.out
        } else {
            &done.err
        };
        return Err(orca.refused(said));
    };
    if reply["ok"] == true {
        return Ok(reply["result"].take());
    }
    let error = &reply["error"];
    if error["code"] == "runtime_unavailable" {
        return Err(not_running());
    }
    let said = error["message"].as_str().unwrap_or("no reason given");
    Err(orca.failed(&format!("reported a problem: {}", clip(said))))
}

fn not_running() -> Failure {
    Failure::Failed(
        State::Unreachable,
        "Orca is not running. Open it and try again.".to_owned(),
    )
}

/// The ids of the agents Orca has and the person has not turned off there.
fn offered(orca: &Program, folder: &Path, stop: &dyn Fn() -> bool) -> Result<Vec<String>, Failure> {
    let status = call(orca, folder, &["status", "--json"], CHECK_LIMIT, stop)?;
    if status["runtime"]["reachable"] != true {
        return Err(not_running());
    }
    let command = ["agent", "installed", "--json"];
    let installed = call(orca, folder, &command, CHECK_LIMIT, stop)?;
    let agents = installed["agents"]
        .as_array()
        .ok_or_else(|| orca.failed("gave no list of agents. Update Orca."))?;
    Ok(agents
        .iter()
        .filter_map(|agent| agent["id"].as_str().map(str::to_owned))
        .collect())
}

pub(super) fn check() -> FfiAssistantHostCheck {
    let ids = Program::orca().and_then(|orca| offered(&orca, scratch()?.path(), &|| false));
    match ids {
        Ok(ids) => {
            let agents = answering(|command| ids.iter().any(|id| id == command));
            FfiAssistantHostCheck {
                state: State::Ready,
                message: if agents.is_empty() {
                    "Orca is running, but offers no agent Basa can use: Codex, Claude Code, omp or pi."
                } else {
                    "Orca is running."
                }
                .to_owned(),
                agents,
            }
        }
        Err(failure) => {
            let state = match &failure {
                Failure::Failed(state, _) => *state,
                _ => State::Rejected,
            };
            FfiAssistantHostCheck {
                state,
                message: FfiAssistantError::from(failure).to_string(),
                agents: Vec::new(),
            }
        }
    }
}

/// Fails unless Orca runs and offers the chosen agent.
pub(super) fn admit(config: &Config, stop: &dyn Fn() -> bool) -> Result<(), Failure> {
    offers(&Program::orca()?, scratch()?.path(), config, stop)
}

fn offers(
    orca: &Program,
    folder: &Path,
    config: &Config,
    stop: &dyn Fn() -> bool,
) -> Result<(), Failure> {
    let agent = known(config.provider)
        .ok_or_else(|| Failure::NotSetUp("Choose one of Orca's agents first.".to_owned()))?;
    let ids = offered(orca, folder, stop)?;
    if ids.iter().any(|id| id == agent.command) {
        Ok(())
    } else {
        Err(orca.failed(&format!(
            "does not offer {}. It is missing or turned off there.",
            agent.label
        )))
    }
}

/// The models Orca lists for the chosen agent. Orca may start the agent to learn them, but asks it nothing.
pub(super) fn models(config: &Config) -> Result<Vec<String>, Failure> {
    let agent = known(config.provider)
        .ok_or_else(|| Failure::NotSetUp("Choose one of Orca's agents first.".to_owned()))?;
    let command = ["agent", "models", "--agent", agent.command, "--json"];
    let listed = call(
        &Program::orca()?,
        scratch()?.path(),
        &command,
        MODELS_LIMIT,
        &|| false,
    )?;
    Ok(names(&listed))
}

/// A name goes to the agent as an argument, so one that reads as a switch is left out.
fn names(listed: &Value) -> Vec<String> {
    let models = listed["models"].as_array().into_iter().flatten();
    models
        .filter_map(|model| model["id"].as_str())
        .filter(|id| {
            !id.is_empty()
                && !id.starts_with('-')
                && !id.contains(|c: char| c.is_whitespace() || c.is_control())
        })
        .map(str::to_owned)
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::program::tests::program;
    use super::*;
    use basa_vault::assistant::Provider;
    use serde_json::json;

    fn config(provider: Provider) -> Config {
        Config {
            provider,
            base_url: String::new(),
            model: String::new(),
            command: None,
            via_orca: true,
        }
    }

    #[test]
    fn an_agent_is_used_only_while_orca_runs_and_offers_it() {
        let dir = tempfile::tempdir().unwrap();
        let orca = |reachable: bool| {
            program(
                dir.path(),
                &format!(
                    r#"case "$*" in
"status --json") echo '{{"ok":true,"result":{{"runtime":{{"reachable":{reachable}}}}}}}';;
"agent installed --json") echo '{{"ok":true,"result":{{"agents":[{{"id":"grok"}},{{"id":"codex"}}]}}}}';;
*) exit 9;;
esac"#
                ),
            )
        };
        let state =
            |orca: &Program, provider| match offers(orca, dir.path(), &config(provider), &|| false)
            {
                Err(Failure::Failed(state, _)) => Some(state),
                _ => None,
            };
        let running = orca(true);
        assert_eq!(state(&running, Provider::Codex), None);
        assert_eq!(state(&running, Provider::ClaudeCode), Some(State::Rejected));
        let closed = orca(false);
        assert_eq!(state(&closed, Provider::Codex), Some(State::Unreachable));
    }

    #[test]
    fn a_model_that_reads_as_a_switch_is_left_out() {
        let listed = json!({"models": [{"id": "gpt-5"}, {"id": "--full-auto"}, {"id": "a b"}]});
        assert_eq!(names(&listed), ["gpt-5"]);
    }
}
