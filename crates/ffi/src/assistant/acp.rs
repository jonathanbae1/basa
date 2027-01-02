//! A program that speaks the Agent Client Protocol, version 1: JSON-RPC, one message per line, over its standard input
//! and output.
//!
//! Each question is a session of its own that ends with the program. Basa offers it no files, terminals or MCP servers
//! and turns down every permission it asks for. See <https://agentclientprotocol.com/protocol/v1/overview>.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::Child;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::program::{ANSWER_LIMIT, CHECK_LIMIT, Collected, OUTPUT_LIMIT, Program, collect, kill};
use super::provider::Failure;

const VERSION: u64 = 1;
/// How long a stopped agent gets to end its request to the model, and a finished one to end itself.
const END_LIMIT: Duration = Duration::from_millis(500);
const AUTH_REQUIRED: i64 = -32000;

/// The models the agent offers, as `session/new` lists them.
pub(super) fn models(
    program: &Program,
    args: &[OsString],
    folder: &Path,
) -> Result<Vec<String>, Failure> {
    let agent = Agent::open(program, args, folder, &|| false)?;
    Ok(agent.model.map_or_else(Vec::new, |model| model.offered))
}

/// The agent's answer to `prompt`. `heard` gets each piece of the answer as it arrives, until `stop` says so.
pub(super) fn complete(
    program: &Program,
    args: &[OsString],
    folder: &Path,
    model: &str,
    prompt: &str,
    heard: &mut dyn FnMut(&str),
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let mut agent = Agent::open(program, args, folder, stop)?;
    if !model.is_empty() {
        agent.choose(model, stop)?;
    }
    agent.ask(prompt, heard, stop)
}

/// The session's setting for the model. An agent can name one as current that it has not selected, as omp does, so a
/// chosen model is always set.
struct Choice {
    id: Value,
    current: String,
    offered: Vec<String>,
}

fn choice(options: &Value) -> Option<Choice> {
    let options = options.as_array()?;
    let model = options
        .iter()
        .find(|option| option["category"] == "model")
        .or_else(|| options.iter().find(|option| option["id"] == "model"))?;
    let values = |list: &Value| -> Vec<String> {
        let list = list.as_array().into_iter().flatten();
        list.filter_map(|option| option["value"].as_str().map(str::to_owned))
            .collect()
    };
    // a flat list, or one in groups
    let mut offered = values(&model["options"]);
    for group in model["options"].as_array()? {
        offered.extend(values(&group["options"]));
    }
    Some(Choice {
        id: model["id"].clone(),
        current: model["currentValue"].as_str()?.to_owned(),
        offered,
    })
}

struct Agent<'a> {
    program: &'a Program,
    running: Running,
    lines: mpsc::Receiver<Vec<u8>>,
    err: mpsc::Receiver<Collected>,
    next_id: u64,
    session: Value,
    model: Option<Choice>,
    /// What the agent has said in answer to the prompt.
    text: String,
    cancelled: bool,
}

/// The program, ended when this is dropped.
struct Running {
    child: Child,
    /// Writes to the program from a thread of its own, as both sides can be waiting for the other to read.
    input: Option<mpsc::Sender<String>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // the end of its input tells an agent to end
        self.input = None;
        let start = Instant::now();
        while start.elapsed() < END_LIMIT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        kill(&mut self.child);
    }
}

impl<'a> Agent<'a> {
    /// Starts the program and a session in it.
    fn open(
        program: &'a Program,
        args: &[OsString],
        folder: &Path,
        stop: &dyn Fn() -> bool,
    ) -> Result<Agent<'a>, Failure> {
        let mut child = program.start(args, folder)?;
        let (input, to_write) = mpsc::channel::<String>();
        if let Some(mut stdin) = child.stdin.take() {
            std::thread::spawn(move || {
                // a program that stopped reading is judged by the end of its output
                while let Ok(line) = to_write.recv() {
                    if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                        return;
                    }
                }
            });
        }
        let (send, lines) = mpsc::sync_channel(64);
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let mut line = Vec::new();
                    // a longer line comes in pieces, which are not messages
                    let read = stdout
                        .by_ref()
                        .take(OUTPUT_LIMIT as u64)
                        .read_until(b'\n', &mut line);
                    if !matches!(read, Ok(1..)) || send.send(line).is_err() {
                        return;
                    }
                }
            });
        }
        let err = collect(child.stderr.take());
        let mut agent = Agent {
            program,
            running: Running {
                child,
                input: Some(input),
            },
            lines,
            err,
            next_id: 0,
            session: Value::Null,
            model: None,
            text: String::new(),
            cancelled: false,
        };
        let until = Instant::now() + CHECK_LIMIT;
        let hello = json!({
            "protocolVersion": VERSION,
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
            },
            "clientInfo": {"name": "basa", "title": "Basa", "version": env!("CARGO_PKG_VERSION")},
        });
        let hello = agent.call("initialize", &hello, until, stop)?;
        if hello["protocolVersion"] != VERSION {
            return Err(program.failed(&format!(
                "does not speak version {VERSION} of the Agent Client Protocol."
            )));
        }
        let session = json!({"cwd": folder, "mcpServers": []});
        let mut session = agent.call("session/new", &session, until, stop)?;
        agent.session = session["sessionId"].take();
        if !agent.session.is_string() {
            return Err(program.failed("did not start a session."));
        }
        agent.model = choice(&session["configOptions"]);
        Ok(agent)
    }

    fn choose(&mut self, model: &str, stop: &dyn Fn() -> bool) -> Result<(), Failure> {
        let Some(choice) = &self.model else {
            return Err(self
                .program
                .failed("offers no choice of models. Leave the model empty."));
        };
        if !choice.offered.iter().any(|name| name == model) {
            return Err(self.program.failed(&format!("has no model named {model}.")));
        }
        let set = json!({"sessionId": self.session, "configId": choice.id, "value": model});
        let until = Instant::now() + CHECK_LIMIT;
        let reply = self.call("session/set_config_option", &set, until, stop)?;
        self.model = self::choice(&reply["configOptions"]);
        if self.model.as_ref().is_some_and(|now| now.current == model) {
            Ok(())
        } else {
            Err(self
                .program
                .failed(&format!("did not switch to the model {model}.")))
        }
    }

    fn ask(
        &mut self,
        prompt: &str,
        heard: &mut dyn FnMut(&str),
        stop: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        let prompt =
            json!({"sessionId": self.session, "prompt": [{"type": "text", "text": prompt}]});
        let id = self.send("session/prompt", &prompt);
        let done = self.wait(id, Instant::now() + ANSWER_LIMIT, heard, stop);
        if matches!(done, Err(Failure::Cancelled)) {
            self.cancelled = true;
            self.write(&json!({"jsonrpc": "2.0", "method": "session/cancel",
                "params": {"sessionId": self.session}}));
            // what still comes is not heard
            let _ = self.wait(id, Instant::now() + END_LIMIT, &mut |_| {}, &|| false);
            // Having been told, it is ended with everything it started, and no reader is left on its output.
            kill(&mut self.running.child);
        }
        let problem = match done?["stopReason"].as_str() {
            Some("end_turn") => return Ok(std::mem::take(&mut self.text)),
            Some("max_tokens") => "ran out of room before its answer was complete.",
            Some("max_turn_requests") => "used up its requests before it answered.",
            Some("refusal") => "refused to answer.",
            Some("cancelled") => "stopped before it answered.",
            _ => "ended without saying why.",
        };
        Err(self.program.failed(problem))
    }

    fn write(&self, message: &Value) {
        if let Some(input) = &self.running.input {
            // fails only when the program is gone, which the end of its output tells
            let _ = input.send(format!("{message}\n"));
        }
    }

    /// Sends a request and returns its number.
    fn send(&mut self, method: &str, params: &Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    /// A request outside the prompt, whose answer says nothing to the person.
    fn call(
        &mut self,
        method: &str,
        params: &Value,
        until: Instant,
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        let id = self.send(method, params);
        self.wait(id, until, &mut |_| {}, stop)
    }

    /// The result of request `id`. Handles what the agent sends before it.
    fn wait(
        &mut self,
        id: u64,
        until: Instant,
        heard: &mut dyn FnMut(&str),
        stop: &dyn Fn() -> bool,
    ) -> Result<Value, Failure> {
        loop {
            if stop() {
                return Err(Failure::Cancelled);
            }
            if Instant::now() > until {
                return Err(self.program.failed("took too long to answer."));
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    let said = self.err.recv_timeout(END_LIMIT);
                    return Err(self
                        .program
                        .refused(&said.map_or_else(|_| String::new(), |said| said.text)));
                }
            };
            // a line that came with the stop is not heard
            if stop() {
                return Err(Failure::Cancelled);
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            let Ok(mut message) = serde_json::from_slice::<Value>(&line) else {
                return Err(self.program.unreadable(&line));
            };
            if message["method"].is_string() {
                self.incoming(&message, heard);
                if self.text.len() > OUTPUT_LIMIT {
                    return Err(self.program.failed("answered with too much text."));
                }
            } else if message["id"] == id {
                return match message.get("error") {
                    Some(error) => Err(self.error(error)),
                    None => Ok(message["result"].take()),
                };
            }
        }
    }

    fn error(&self, error: &Value) -> Failure {
        let data = &error["data"];
        let detail = data["details"].as_str().or(data.as_str());
        let message = error["message"].as_str().unwrap_or("");
        let said = detail.unwrap_or(message);
        if error["code"] == AUTH_REQUIRED {
            self.program.signed_out(said)
        } else {
            self.program.refused(said)
        }
    }

    /// A request or a notification from the agent.
    fn incoming(&mut self, message: &Value, heard: &mut dyn FnMut(&str)) {
        let params = &message["params"];
        if let Some(id) = message.get("id") {
            let reply = if message["method"] == "session/request_permission" {
                let no = params["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|option| option["kind"] == "reject_once")
                    .filter(|_| !self.cancelled);
                let outcome = match no {
                    Some(no) => json!({"outcome": "selected", "optionId": no["optionId"]}),
                    None => json!({"outcome": "cancelled"}),
                };
                json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}})
            } else {
                json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": "Method not found"}})
            };
            self.write(&reply);
        } else if message["method"] == "session/update" && params["sessionId"] == self.session {
            let update = &params["update"];
            if update["sessionUpdate"] == "agent_message_chunk" {
                let text = update["content"]["text"].as_str().unwrap_or("");
                self.text.push_str(text);
                heard(text);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::FfiAssistantCheckState as State;
    use super::super::program::tests::program;
    use super::*;
    use std::fs;

    /// The start of an agent that keeps what it is sent in `seen`.
    fn agent(folder: &Path, then: &str) -> Program {
        program(
            folder,
            &format!(
                r#"next() {{ read -r line; echo "$line" >> '{}'; }}
say() {{ echo "{{\"jsonrpc\":\"2.0\",$1}}"; }}
model() {{ echo "\"configOptions\":[{{\"id\":\"m\",\"category\":\"model\",\"type\":\"select\",\"currentValue\":\"$1\",\"options\":[{{\"group\":\"g\",\"name\":\"G\",\"options\":[{{\"value\":\"a\"}},{{\"value\":\"b\"}}]}}]}}]"; }}
chunk() {{ say "\"method\":\"session/update\",\"params\":{{\"sessionId\":\"s\",\"update\":{{\"sessionUpdate\":\"$1\",\"content\":{{\"type\":\"text\",\"text\":\"$2\"}}}}}}"; }}
next; say '"id":0,"result":{{"protocolVersion":1}}'
{then}"#,
                folder.join("seen").display()
            ),
        )
    }

    #[test]
    fn an_agent_answers_with_the_chosen_model_and_is_refused_its_tools() {
        let dir = tempfile::tempdir().unwrap();
        let program = agent(
            dir.path(),
            r#"next; say "\"id\":1,\"result\":{\"sessionId\":\"s\",$(model a)}"
next; say "\"id\":2,\"result\":{$(model b)}"
next; chunk agent_thought_chunk hmm; chunk agent_message_chunk hel
say '"id":"p","method":"session/request_permission","params":{"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}'
next; say '"id":"f","method":"fs/read_text_file","params":{"path":"/etc/hosts"}'
next; chunk agent_message_chunk lo
say '"id":3,"result":{"stopReason":"end_turn"}'"#,
        );
        let mut heard = Vec::new();
        let answer = complete(
            &program,
            &[],
            dir.path(),
            "b",
            "question",
            &mut |piece| heard.push(piece.to_owned()),
            &|| false,
        );
        assert_eq!(answer.ok().unwrap(), "hello");
        // the answer arrives in pieces, without the thought
        assert_eq!(heard, ["hel", "lo"]);
        let seen = fs::read_to_string(dir.path().join("seen")).unwrap();
        let seen: Vec<Value> = seen
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(seen[2]["params"]["value"], "b");
        assert_eq!(seen[3]["params"]["prompt"][0]["text"], "question");
        assert_eq!(seen[4]["result"]["outcome"]["optionId"], "n");
        assert_eq!(seen[5]["error"]["code"], -32601);
    }

    #[test]
    fn a_missing_sign_in_is_told_apart_from_an_error() {
        for (code, expected) in [(-32000, State::NotSignedIn), (-32603, State::Rejected)] {
            let dir = tempfile::tempdir().unwrap();
            let reply = format!(r#"next; say '"id":1,"error":{{"code":{code},"message":"no"}}'"#);
            let program = agent(dir.path(), &reply);
            let Err(Failure::Failed(state, _)) = models(&program, &[], dir.path()) else {
                panic!("{code}");
            };
            assert_eq!(state, expected);
        }
    }

    #[test]
    fn stopping_cancels_the_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let program = agent(
            dir.path(),
            r#"next; say '"id":1,"result":{"sessionId":"s"}'
next; next; chunk agent_message_chunk late; say '"id":2,"result":{"stopReason":"cancelled"}'"#,
        );
        let seen = dir.path().join("seen");
        let asked = || fs::read_to_string(&seen).is_ok_and(|seen| seen.contains("session/prompt"));
        let mut heard = 0;
        let stopped = complete(
            &program,
            &[],
            dir.path(),
            "",
            "question",
            &mut |_| heard += 1,
            &asked,
        );
        assert!(matches!(stopped, Err(Failure::Cancelled)));
        assert_eq!(heard, 0);
        let seen = fs::read_to_string(&seen).unwrap();
        assert!(
            seen.ends_with("\"method\":\"session/cancel\",\"params\":{\"sessionId\":\"s\"}}\n")
        );
    }

    #[test]
    fn a_stop_mid_answer_hears_no_more_and_ends_what_the_agent_started() {
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("helper");
        // it keeps a helper running, and would outlive the end of its input
        let program = agent(
            dir.path(),
            &format!(
                r#"next; say '"id":1,"result":{{"sessionId":"s"}}'
sleep 60 & echo $! > '{}'
next; chunk agent_message_chunk first
next; chunk agent_message_chunk late; say '"id":2,"result":{{"stopReason":"cancelled"}}'
wait"#,
                helper.display()
            ),
        );
        let stopped = std::cell::Cell::new(false);
        let mut heard = Vec::new();
        let answer = complete(
            &program,
            &[],
            dir.path(),
            "",
            "question",
            &mut |piece| {
                heard.push(piece.to_owned());
                stopped.set(true);
            },
            &|| stopped.get(),
        );
        assert!(matches!(answer, Err(Failure::Cancelled)));
        assert_eq!(heard, ["first"]);
        let pid: libc::pid_t = fs::read_to_string(helper).unwrap().trim().parse().unwrap();
        let start = Instant::now();
        // SAFETY: signal 0 only asks whether the process is there.
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
