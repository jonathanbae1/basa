//! Agent programs on this computer as the model behind the assistant.
//!
//! A program is asked for text and nothing else. It starts in an empty temporary folder and is never told where the
//! vault is. The ones Basa knows run without tools and without the person's hooks, plugins and MCP servers: Claude Code
//! gets an empty tool list, Codex a read-only sandbox with its tools switched off, omp and pi their own switches for it.
//! What a program the person entered can do is up to that program; Basa only grants it nothing. Edits come back in the
//! answer and go through the same checks and the same coordinated write as any other model's.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use basa_vault::assistant::{Config, Provider};
use serde_json::Value;

use super::provider::{Failure, Message, Role, clip};
use super::{
    FfiAssistantAgent, FfiAssistantCheckState as State, FfiAssistantProvider, acp, command_name,
};

pub(super) const ANSWER_LIMIT: Duration = Duration::from_mins(10);
pub(super) const CHECK_LIMIT: Duration = Duration::from_secs(20);
/// How much of a program's output is kept. No answer comes near it.
pub(super) const OUTPUT_LIMIT: usize = 8 << 20;

/// What Codex could act with or load on its own. Only those this version knows are switched off: it refuses a name it
/// does not know.
const CODEX_FEATURES: [&str; 20] = [
    "apps",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "code_mode",
    "computer_use",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "in_app_local_automation",
    "js_repl",
    "memories",
    "multi_agent",
    "plugins",
    "remote_plugin",
    "shell_tool",
    "skill_mcp_dependency_install",
    "unified_exec",
    "view_image",
];

/// omp as a protocol server that can only talk: no tools, MCP servers, hooks, skills or project files, nothing saved.
const OMP: [&str; 11] = [
    "--mode=acp",
    "--no-tools",
    "--no-session",
    "--no-extensions",
    "--no-skills",
    "--no-rules",
    "--no-context-files",
    "--no-lsp",
    "--no-title",
    "--offline",
    "--system-prompt",
];

/// The same for pi, which answers one prompt and ends.
const PI: [&str; 9] = [
    "--no-tools",
    "--no-session",
    "--no-extensions",
    "--no-skills",
    "--no-prompt-templates",
    "--no-context-files",
    "--no-mcp",
    "--no-approve",
    "--offline",
];

/// Orca's command. GNOME's screen reader has the plain name on Linux.
const ORCA: &str = if cfg!(target_os = "linux") {
    "orca-ide"
} else {
    "orca"
};

const NO_ORCA: &str =
    "Orca's command was not found. Install Orca and register its command in Orca under Settings.";

/// A program Basa knows: its command, its name, and how to sign in. Orca calls these agents by the same commands.
pub(super) struct Known {
    pub command: &'static str,
    pub label: &'static str,
    login: &'static str,
}

pub(super) fn known(provider: Provider) -> Option<Known> {
    let (command, label, login) = match provider {
        Provider::Codex => ("codex", "Codex", "codex login"),
        Provider::ClaudeCode => ("claude", "Claude Code", "claude auth login"),
        Provider::Omp => ("omp", "omp", "omp login"),
        Provider::Pi => ("pi", "pi", "pi auth login <provider>"),
        Provider::OpenAiCompatible | Provider::CustomAcp | Provider::CustomCli => return None,
    };
    Some(Known {
        command,
        label,
        login,
    })
}

const CHOICES: [(Provider, FfiAssistantProvider); 4] = [
    (Provider::Codex, FfiAssistantProvider::Codex),
    (Provider::ClaudeCode, FfiAssistantProvider::ClaudeCode),
    (Provider::Omp, FfiAssistantProvider::Omp),
    (Provider::Pi, FfiAssistantProvider::Pi),
];

/// The agents Basa can put a question to that `wanted` takes by their command, and where they are. Starts none of them.
pub(super) fn answering(wanted: impl Fn(&str) -> bool) -> Vec<FfiAssistantAgent> {
    let folders = search_path();
    CHOICES
        .into_iter()
        .filter_map(|(provider, choice)| {
            let Known { command, label, .. } = known(provider)?;
            if !wanted(command) {
                return None;
            }
            let path = find(command, &folders);
            Some(FfiAssistantAgent {
                name: label.to_owned(),
                provider: Some(choice),
                message: if path.is_some() {
                    "Installed. Check the connection to see whether it is signed in.".to_owned()
                } else {
                    format!("The command {command} was not found on this computer.")
                },
                path: path.map(|path| path.to_string_lossy().into_owned()),
            })
        })
        .collect()
}

/// The programs Basa knows and where they are. Starts none of them.
pub(super) fn agents() -> Vec<FfiAssistantAgent> {
    let mut agents = answering(|_| true);
    let orca = Program::orca();
    agents.push(FfiAssistantAgent {
        name: "Orca".to_owned(),
        provider: None,
        message: match &orca {
            Ok(_) => "Installed. Check it to see which agents it offers.".to_owned(),
            Err(_) => NO_ORCA.to_owned(),
        },
        path: orca
            .ok()
            .map(|orca| orca.path.to_string_lossy().into_owned()),
    });
    agents
}

/// The folders programs are in. An app started from the desktop does not get the shell's `PATH`, so the usual install
/// folders are added.
fn search_path() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        for folder in [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
        ] {
            folders.push(home.join(folder));
        }
        if cfg!(target_os = "macos") {
            // where Tern keeps the omp it installs
            folders.push(home.join("Library/Application Support/Tern/omp/bin"));
        }
    }
    if cfg!(windows) {
        if let Some(data) = std::env::var_os("APPDATA") {
            folders.push(PathBuf::from(data).join("npm"));
        }
    } else {
        folders.push("/opt/homebrew/bin".into());
        folders.push("/usr/local/bin".into());
    }
    folders.retain(|folder| folder.is_absolute());
    folders
}

fn find(program: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        let extension = Path::new(program).extension();
        let whole = extension.is_some_and(|extension| {
            extension.eq_ignore_ascii_case("exe") || extension.eq_ignore_ascii_case("cmd")
        });
        let typed = whole.then(|| program.to_owned());
        typed
            .into_iter()
            .chain([format!("{program}.exe"), format!("{program}.cmd")])
            .collect()
    } else {
        vec![program.to_owned()]
    };
    folders
        .iter()
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|path| is_program(path))
}

fn is_program(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

pub(super) struct Finished {
    success: bool,
    pub out: String,
    pub err: String,
}

/// What a pipe held, up to `OUTPUT_LIMIT`.
pub(super) struct Collected {
    pub text: String,
    /// There was more.
    cut: bool,
}

/// An installed program, and the folders it finds its own helpers in.
pub(super) struct Program {
    path: PathBuf,
    folders: OsString,
    label: String,
    /// The command that signs in, for a program Basa knows.
    login: Option<&'static str>,
    /// A question is being put to it, not its settings checked: its errors then carry none of its words, which can
    /// quote what was sent.
    asking: bool,
}

impl Program {
    fn find(config: &Config) -> Result<Program, Failure> {
        let folders = search_path();
        let (path, label, login) = if let Some(known) = known(config.provider) {
            let path = find(known.command, &folders).ok_or_else(|| {
                Failure::Failed(
                    State::NotInstalled,
                    format!("{} is not installed on this computer.", known.label),
                )
            })?;
            (path, known.label.to_owned(), Some(known.login))
        } else {
            let command = config
                .command
                .as_ref()
                .filter(|command| !command.program.trim().is_empty())
                .ok_or_else(|| Failure::NotSetUp("Enter the program first.".to_owned()))?;
            let program = Path::new(command.program.trim());
            let path = if program.is_absolute() {
                Some(program.to_owned()).filter(|path| is_program(path))
            } else if program.components().count() == 1 {
                find(command.program.trim(), &folders)
            } else {
                return Err(Failure::NotSetUp(
                    "Enter the program's full path or only its name.".to_owned(),
                ));
            };
            let path = path.ok_or_else(|| {
                Failure::Failed(
                    State::NotInstalled,
                    format!("There is no program {}.", program.display()),
                )
            })?;
            (path, command_name(command).to_owned(), None)
        };
        Ok(Program::at(path, folders, label, login))
    }

    pub(super) fn orca() -> Result<Program, Failure> {
        let folders = search_path();
        let path = find(ORCA, &folders)
            .ok_or_else(|| Failure::Failed(State::NotInstalled, NO_ORCA.to_owned()))?;
        Ok(Program::at(path, folders, "Orca".to_owned(), None))
    }

    fn at(
        path: PathBuf,
        mut folders: Vec<PathBuf>,
        label: String,
        login: Option<&'static str>,
    ) -> Program {
        // what a program needs, such as the Node it runs on, is often beside it
        folders.extend(path.parent().map(Path::to_owned));
        Program {
            path,
            folders: std::env::join_paths(&folders).unwrap_or_default(),
            label,
            login,
            asking: false,
        }
    }

    pub(super) fn failed(&self, what: &str) -> Failure {
        Failure::Failed(State::Rejected, format!("{} {what}", self.label))
    }

    /// `said` is the program's own words, shown when Basa does not know how it signs in.
    pub(super) fn signed_out(&self, said: &str) -> Failure {
        let message = match self.login {
            Some(login) => format!(
                "{} is not signed in. Run `{login}` in a terminal.",
                self.label
            ),
            None if self.asking => format!(
                "{} needs you to sign in first. Sign in to it in a terminal.",
                self.label
            ),
            None => format!("{} needs you to sign in first: {}", self.label, clip(said)),
        };
        Failure::Failed(State::NotSignedIn, message)
    }

    /// The failure behind what the program said. omp and pi name a missing sign-in only in words.
    pub(super) fn refused(&self, said: &str) -> Failure {
        let signed_out = [
            "No API key found",
            "No model selected",
            "No models available",
        ];
        if self.login.is_some() && signed_out.iter().any(|words| said.contains(words)) {
            self.signed_out(said)
        } else if self.asking {
            self.failed(
                "stopped with an error. Run it in a terminal to see why, and check its sign-in, model and limit.",
            )
        } else {
            self.failed(&last_words(said))
        }
    }

    /// The program wrote something that is not the protocol.
    pub(super) fn unreadable(&self, line: &[u8]) -> Failure {
        const WHAT: &str = "does not speak the Agent Client Protocol.";
        if self.asking {
            self.failed(WHAT)
        } else {
            let line = clip(&String::from_utf8_lossy(line));
            self.failed(&format!("{WHAT} It wrote: {line}"))
        }
    }

    /// Starts the program in `folder` with its three streams piped.
    pub(super) fn start(&self, args: &[OsString], folder: &Path) -> Result<Child, Failure> {
        let mut command = Command::new(&self.path);
        command
            .args(args)
            .current_dir(folder)
            .env("PATH", &self.folders)
            // set when Basa itself was started from a Claude Code session, which then refuses a second one
            .env_remove("CLAUDECODE")
            .env_remove("CLAUDE_CODE_ENTRYPOINT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // set when Basa was started from a terminal in Orca: an agent would report to that terminal, and Orca's command
        // would speak for it or for another computer
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_some_and(|name| name.starts_with("ORCA_")) {
                command.env_remove(name);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // its own group, so that stopping it also stops what it started
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
            .spawn()
            .map_err(|error| self.failed(&format!("could not be started: {error}")))
    }

    pub(super) fn run(
        &self,
        args: &[OsString],
        folder: &Path,
        input: String,
        limit: Duration,
        stop: &dyn Fn() -> bool,
    ) -> Result<Finished, Failure> {
        let mut child = self.start(args, folder)?;
        if let Some(mut stdin) = child.stdin.take() {
            std::thread::spawn(move || {
                // a program that ends without reading its input is judged by its exit
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        let out = collect(child.stdout.take());
        let err = collect(child.stderr.take());
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if stop() => {
                    kill(&mut child);
                    return Err(Failure::Cancelled);
                }
                Ok(None) if start.elapsed() > limit => {
                    kill(&mut child);
                    return Err(self.failed("took too long to answer."));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => {
                    kill(&mut child);
                    return Err(self.failed(&format!("could not be followed: {error}")));
                }
            }
        };
        // it may have ended just as it was stopped
        if stop() {
            kill(&mut child);
            return Err(Failure::Cancelled);
        }
        // Something the program left running can hold the pipes open; what it wrote is here by then.
        let text = |from: mpsc::Receiver<Collected>| from.recv_timeout(Duration::from_secs(5)).ok();
        let out = text(out);
        if out.as_ref().is_some_and(|out| out.cut) {
            return Err(self.failed("answered with too much text."));
        }
        Ok(Finished {
            success: status.success(),
            out: out.map_or_else(String::new, |out| out.text),
            err: text(err).map_or_else(String::new, |err| err.text),
        })
    }
}

/// Reads `pipe` to its end, so that the program never waits for room in it.
pub(super) fn collect(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Collected> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut cut = false;
        if let Some(mut pipe) = pipe {
            let _ = pipe
                .by_ref()
                .take(OUTPUT_LIMIT as u64)
                .read_to_end(&mut bytes);
            cut = std::io::copy(&mut pipe, &mut std::io::sink()).is_ok_and(|more| more > 0);
        }
        let _ = send.send(Collected {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            cut,
        });
    });
    receive
}

pub(super) fn kill(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: a plain system call; the child is not reaped yet, so the group is still its own.
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

pub(super) fn scratch() -> Result<tempfile::TempDir, Failure> {
    tempfile::tempdir().map_err(|error| {
        Failure::Failed(
            State::Rejected,
            format!("A temporary folder could not be made: {error}"),
        )
    })
}

/// The models the program offers, once it is there and signed in; empty for one that does not say, and for Codex and
/// Claude Code, which `models` asks. Asks nothing of a model.
pub(super) fn check(config: &Config) -> Result<Vec<String>, Failure> {
    let program = Program::find(config)?;
    if config.provider == Provider::CustomCli {
        return cli_args(config).map(|_| Vec::new());
    }
    let folder = scratch()?;
    let folder = folder.path();
    let run =
        |asked: &[&str]| program.run(&args(asked), folder, String::new(), CHECK_LIMIT, &|| false);
    match config.provider {
        Provider::Omp => {
            let models = acp::models(&program, &omp_args(&program, folder, "")?, folder)?;
            // it starts without a sign-in and then has no model to offer
            if models.is_empty() {
                Err(program.signed_out(""))
            } else {
                Ok(models)
            }
        }
        Provider::CustomAcp => acp::models(&program, &custom_args(config), folder),
        Provider::Pi => {
            let done = run(&["--list-models", "--no-extensions", "--offline"])?;
            let models = pi_models(&done.out);
            if done.success && !models.is_empty() {
                Ok(models)
            } else {
                Err(program.refused(&format!("{}\n{}", done.out, done.err)))
            }
        }
        provider => {
            if provider == Provider::Codex {
                codex_features(&program, folder, &|| false)?;
            }
            let done = run(if provider == Provider::ClaudeCode {
                &["auth", "status"]
            } else {
                &["login", "status"]
            })?;
            if done.success {
                Ok(Vec::new())
            } else {
                Err(program.signed_out(&done.err))
            }
        }
    }
}

/// The models Codex or Claude Code offers. Asks nothing of a model.
pub(super) fn models(config: &Config) -> Result<Vec<String>, Failure> {
    let program = Program::find(config)?;
    let folder = scratch()?;
    if config.provider == Provider::ClaudeCode {
        claude_models(&program, folder.path())
    } else {
        codex_models(&program, folder.path())
    }
}

/// The names under `key`. A name goes to the program as an argument, so one that reads as a switch is left out.
pub(super) fn names<'a>(models: impl IntoIterator<Item = &'a Value>, key: &str) -> Vec<String> {
    models
        .into_iter()
        .filter_map(|model| model[key].as_str())
        .filter(|name| {
            !name.is_empty()
                && !name.starts_with('-')
                && !name.contains(|c: char| c.is_whitespace() || c.is_control())
        })
        .map(str::to_owned)
        .collect()
}

/// The program's answer. `heard` gets it in pieces as it arrives from a program that says it that way, which only the
/// protocol ones do.
pub(super) fn complete(
    config: &Config,
    messages: &[Message],
    heard: &mut dyn FnMut(&str),
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let mut program = Program::find(config)?;
    program.asking = true;
    let folder = scratch()?;
    let folder = folder.path();
    let model = config.model.trim();
    let answer = match config.provider {
        Provider::ClaudeCode => claude(&program, folder, model, messages, stop),
        Provider::Omp => {
            let asked = omp_args(&program, folder, &rules(messages))?;
            let prompt = transcript(messages, false);
            acp::complete(&program, &asked, folder, model, &prompt, heard, stop)
        }
        Provider::Pi => pi(&program, folder, model, messages, stop),
        Provider::CustomAcp => {
            let prompt = transcript(messages, true);
            let args = custom_args(config);
            acp::complete(&program, &args, folder, model, &prompt, heard, stop)
        }
        Provider::CustomCli => cli(&program, folder, config, messages, stop),
        _ => codex(&program, folder, model, messages, stop),
    }?;
    if answer.trim().is_empty() {
        return Err(program.failed("gave no answer."));
    }
    Ok(answer)
}

/// The conversation as one text, for a program that takes one prompt.
fn transcript(messages: &[Message], system: bool) -> String {
    messages
        .iter()
        .filter(|message| system || message.role != Role::System)
        .map(|message| {
            let who = match message.role {
                Role::System => "Instructions",
                Role::Person => "Person",
                Role::Assistant => "You answered",
            };
            format!("# {who}\n\n{}\n\n", message.text)
        })
        .collect()
}

/// What the model is told before the conversation.
fn rules(messages: &[Message]) -> String {
    messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.text.as_str())
        .collect()
}

/// Writes the instructions to a file, as a command line has a length limit and other programs can read it.
fn instructions(program: &Program, folder: &Path, text: &str) -> Result<PathBuf, Failure> {
    let path = folder.join("instructions.md");
    fs::write(&path, text).map_err(|error| {
        program.failed(&format!("could not be given its instructions: {error}"))
    })?;
    Ok(path)
}

fn omp_args(program: &Program, folder: &Path, rules: &str) -> Result<Vec<OsString>, Failure> {
    let mut asked = args(&OMP);
    asked.push(instructions(program, folder, rules)?.into());
    Ok(asked)
}

fn custom_args(config: &Config) -> Vec<OsString> {
    let command = config.command.iter();
    command
        .flat_map(|command| command.args.iter().map(OsString::from))
        .collect()
}

/// The person's arguments with the model filled in. A model the program would not get, or a gap without one, is refused
/// instead of asking another model than the one shown.
fn cli_args(config: &Config) -> Result<Vec<OsString>, Failure> {
    const MODEL: &str = "{model}";
    let model = config.model.trim();
    let args = config
        .command
        .as_ref()
        .map_or(&[][..], |command| &command.args);
    let takes_model = args.iter().any(|arg| arg.contains(MODEL));
    if takes_model && model.is_empty() {
        return Err(Failure::NotSetUp(
            "Enter the model that {model} in the arguments stands for.".to_owned(),
        ));
    }
    if !takes_model && !model.is_empty() {
        return Err(Failure::NotSetUp(
            "Put {model} in the arguments where the model goes, or leave the model empty."
                .to_owned(),
        ));
    }
    Ok(args
        .iter()
        .map(|arg| arg.replace(MODEL, model).into())
        .collect())
}

/// The last thing a failed program said.
pub(super) fn last_words(text: &str) -> String {
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    line.map_or_else(
        || "stopped without a reason.".to_owned(),
        |line| format!("stopped: {}", clip(line)),
    )
}

/// How Claude Code runs without tools, without the person's settings, commands and MCP servers, and saves nothing.
const CLAUDE: [&str; 8] = [
    "-p",
    "--tools",
    "",
    "--strict-mcp-config",
    "--setting-sources",
    "",
    "--disable-slash-commands",
    "--no-session-persistence",
];

fn claude(
    program: &Program,
    folder: &Path,
    model: &str,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let instructions = instructions(program, folder, &rules(messages))?;
    let mut asked = args(&CLAUDE);
    asked.extend(args(&["--output-format", "json", "--system-prompt-file"]));
    asked.push(instructions.into());
    if !model.is_empty() {
        asked.extend(args(&["--model", model]));
    }
    let done = program.run(
        &asked,
        folder,
        transcript(messages, false),
        ANSWER_LIMIT,
        stop,
    )?;
    let reply = serde_json::from_str::<Value>(done.out.trim()).ok();
    // the result alone, or the whole run with the result among its events
    let result = reply.as_ref().and_then(|reply| match reply {
        Value::Array(events) => events.iter().find(|event| event["type"] == "result"),
        reply => Some(reply),
    });
    match result {
        Some(result) if done.success && result["is_error"] != true => {
            Ok(result["result"].as_str().unwrap_or_default().to_owned())
        }
        Some(result) => {
            Err(program.refused(result["result"].as_str().unwrap_or(done.err.as_str())))
        }
        None => Err(program.refused(&done.err)),
    }
}

/// The models Claude Code names when a session starts, before anything is asked in it.
fn claude_models(program: &Program, folder: &Path) -> Result<Vec<String>, Failure> {
    const START: &str =
        r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#;
    let mut asked = args(&CLAUDE);
    asked.extend(args(&[
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ]));
    let done = program.run(&asked, folder, format!("{START}\n"), CHECK_LIMIT, &|| false)?;
    // another request can be answered first
    let reply = done
        .out
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|reply| {
            reply["type"] == "control_response" && reply["response"]["request_id"] == "models"
        })
        .unwrap_or_default();
    let reply = &reply["response"];
    let listed = reply["response"]["models"].as_array();
    let mut models = names(listed.into_iter().flatten(), "value");
    // the same as no name, which Basa offers itself
    models.retain(|name| name != "default");
    let said = reply["error"].as_str().unwrap_or(&done.err);
    some_models(program, models, said)
}

/// The models Codex shows in its own picker.
fn codex_models(program: &Program, folder: &Path) -> Result<Vec<String>, Failure> {
    let asked = args(&["debug", "models"]);
    let done = program.run(&asked, folder, String::new(), CHECK_LIMIT, &|| false)?;
    let reply = serde_json::from_str::<Value>(&done.out).unwrap_or_default();
    let listed = reply["models"].as_array().into_iter().flatten();
    let models = names(listed.filter(|model| model["visibility"] == "list"), "slug");
    some_models(program, models, &done.err)
}

fn some_models(program: &Program, models: Vec<String>, err: &str) -> Result<Vec<String>, Failure> {
    if models.is_empty() {
        Err(program.failed(&format!("did not list its models. {}", clip(err))))
    } else {
        Ok(models)
    }
}

/// The features this Codex knows. Fails unless they are listed with the one that runs commands: without the list its
/// tools would stay on, and the sandbox stops only writes. A broken `config.toml` is enough for that, as `exec` does not
/// read it.
fn codex_features(
    program: &Program,
    folder: &Path,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<String>, Failure> {
    let listed = program.run(
        &args(&["features", "list"]),
        folder,
        String::new(),
        CHECK_LIMIT,
        stop,
    )?;
    let known: Vec<String> = listed
        .out
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    if listed.success && known.iter().any(|name| name == "shell_tool") {
        Ok(known)
    } else {
        Err(program.failed(&format!(
            "was not used, as its tools could not be switched off. {}",
            clip(&listed.err)
        )))
    }
}

fn codex(
    program: &Program,
    folder: &Path,
    model: &str,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let known = codex_features(program, folder, stop)?;
    let answer = folder.join("answer.txt");
    let mut asked = args(&[
        "exec",
        "--ignore-user-config",
        "--ignore-rules",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--color",
        "never",
        // a search would send words of the person's notes to the web
        "--config",
        "web_search=\"disabled\"",
    ]);
    for feature in CODEX_FEATURES
        .iter()
        .filter(|name| known.iter().any(|known| known == *name))
    {
        asked.extend(args(&["--disable", feature]));
    }
    if !model.is_empty() {
        asked.extend(args(&["--model", model]));
    }
    asked.push("--output-last-message".into());
    asked.push(answer.clone().into());
    asked.push("-".into());
    let done = program.run(
        &asked,
        folder,
        transcript(messages, true),
        ANSWER_LIMIT,
        stop,
    )?;
    if !done.success {
        return Err(program.refused(&done.err));
    }
    fs::read_to_string(&answer).map_err(|error| program.failed(&format!("left no answer: {error}")))
}

/// The models in pi's table, as `provider/model`.
fn pi_models(table: &str) -> Vec<String> {
    table
        .lines()
        .map(|line| {
            let mut cells = line.split_whitespace();
            (cells.next().unwrap_or(""), cells.next().unwrap_or(""))
        })
        .skip_while(|row| *row != ("provider", "model"))
        .skip(1)
        .filter(|(_, model)| !model.is_empty())
        .map(|(provider, model)| format!("{provider}/{model}"))
        .collect()
}

fn pi(
    program: &Program,
    folder: &Path,
    model: &str,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let mut asked = args(&PI);
    asked.extend(args(&["--print", "--system-prompt"]));
    asked.push(instructions(program, folder, &rules(messages))?.into());
    if !model.is_empty() {
        asked.extend(args(&["--model", model]));
    }
    let input = transcript(messages, false);
    let done = program.run(&asked, folder, input, ANSWER_LIMIT, stop)?;
    if done.success {
        Ok(done.out)
    } else {
        Err(program.refused(&done.err))
    }
}

fn cli(
    program: &Program,
    folder: &Path,
    config: &Config,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let input = transcript(messages, true);
    let done = program.run(&cli_args(config)?, folder, input, ANSWER_LIMIT, stop)?;
    if done.success {
        Ok(done.out)
    } else if done.err.trim().is_empty() {
        Err(program.refused(&done.out))
    } else {
        Err(program.refused(&done.err))
    }
}

#[cfg(all(test, unix))]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in program that runs `script`.
    pub fn program(folder: &Path, script: &str) -> Program {
        let path = folder.join("program");
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Program {
            path,
            folders: "/usr/bin:/bin".into(),
            label: "Test".into(),
            login: None,
            asking: false,
        }
    }

    fn messages() -> Vec<Message> {
        [(Role::System, "rules"), (Role::Person, "question")]
            .map(|(role, text)| Message {
                role,
                text: text.into(),
            })
            .to_vec()
    }

    #[test]
    fn claude_gets_no_tools_and_its_result_is_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen");
        let program = program(
            dir.path(),
            &format!(
                "for a in \"$@\"; do echo \"[$a]\"; done > '{0}'; cat >> '{0}'\n\
                 echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"hello\"}}'",
                seen.display()
            ),
        );
        let answer = claude(&program, dir.path(), "", &messages(), &|| false);
        assert_eq!(answer.ok().unwrap(), "hello");
        let seen = fs::read_to_string(seen).unwrap();
        assert!(seen.contains("[--tools]\n[]\n[--strict-mcp-config]\n[--setting-sources]\n[]"));
        assert!(
            seen.contains("question") && !seen.contains("rules"),
            "{seen}"
        );
    }

    #[test]
    fn codex_and_claude_say_which_models_they_offer() {
        let dir = tempfile::tempdir().unwrap();
        let codex = program(
            dir.path(),
            r#"[ "$*" = "debug models" ] && echo '{"models":[{"slug":"a","visibility":"list"},{"slug":"b","visibility":"hide"},{"slug":"--c","visibility":"list"}]}'"#,
        );
        assert_eq!(codex_models(&codex, dir.path()).ok().unwrap(), ["a"]);
        let claude = program(
            dir.path(),
            r#"grep -q initialize && echo '{"type":"system"}' && echo '{"type":"control_response","response":{"request_id":"models","response":{"models":[{"value":"default"},{"value":"opus"}]}}}'"#,
        );
        assert_eq!(claude_models(&claude, dir.path()).ok().unwrap(), ["opus"]);
    }

    #[test]
    fn a_program_too_old_to_list_its_models_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let old = program(dir.path(), "echo 'unrecognized subcommand' >&2; exit 2");
        for listed in [
            codex_models(&old, dir.path()),
            claude_models(&old, dir.path()),
        ] {
            let Err(Failure::Failed(State::Rejected, message)) = listed else {
                panic!("a list out of nothing");
            };
            assert!(message.ends_with("did not list its models. unrecognized subcommand"));
        }
    }

    #[test]
    fn claude_models_reads_the_answer_to_its_own_request_and_says_why_an_error_gave_none() {
        let dir = tempfile::tempdir().unwrap();
        let claude = program(
            dir.path(),
            r#"grep -q initialize && echo '{"type":"control_response","response":{"subtype":"success","request_id":"other","response":{"models":[{"value":"wrong"}]}}}' && echo '{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"models":[{"value":"default"},{"value":"opus"}]}}}'"#,
        );
        assert_eq!(claude_models(&claude, dir.path()).ok().unwrap(), ["opus"]);

        let failed = program(
            dir.path(),
            r#"grep -q initialize && echo '{"type":"control_response","response":{"subtype":"error","request_id":"models","error":"not signed in"}}'; exit 2"#,
        );
        let Err(Failure::Failed(State::Rejected, message)) = claude_models(&failed, dir.path())
        else {
            panic!("an error answer gave a list");
        };
        assert!(message.contains("not signed in"), "{message}");
    }

    #[test]
    fn codex_is_sandboxed_and_only_known_features_are_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen");
        let program = program(
            dir.path(),
            &format!(
                "if [ \"$1\" = features ]; then echo 'shell_tool stable true'; exit; fi\n\
                 echo \"$@\" > '{}'; cat > /dev/null\n\
                 while [ $# -gt 0 ]; do [ \"$1\" = --output-last-message ] && echo hello > \"$2\"; shift; done",
                seen.display()
            ),
        );
        let answer = codex(&program, dir.path(), "m", &messages(), &|| false);
        assert_eq!(answer.ok().unwrap().trim(), "hello");
        let seen = fs::read_to_string(seen).unwrap();
        assert!(seen.contains("--ignore-user-config") && seen.contains("--sandbox read-only"));
        assert!(seen.contains("--disable shell_tool --model m"), "{seen}");
    }

    #[test]
    fn codex_is_not_asked_while_its_tools_cannot_be_switched_off() {
        for features in ["echo broken >&2; exit 1", "echo 'other stable true'"] {
            let dir = tempfile::tempdir().unwrap();
            let asked = dir.path().join("asked");
            let script = format!(
                "if [ \"$1\" = features ]; then {features}; exit; fi; touch '{}'",
                asked.display()
            );
            let program = program(dir.path(), &script);
            let answer = codex(&program, dir.path(), "", &messages(), &|| false);
            assert!(matches!(answer, Err(Failure::Failed(State::Rejected, _))));
            assert!(!asked.exists());
        }
    }

    #[test]
    fn a_custom_program_gets_its_own_arguments_and_never_a_model_it_was_not_given() {
        let dir = tempfile::tempdir().unwrap();
        let program = program(dir.path(), "echo \"[$1][$2]\"; cat");
        let mut config = Config {
            provider: Provider::CustomCli,
            base_url: String::new(),
            model: "m; touch x".into(),
            via_orca: false,
            command: Some(basa_vault::assistant::CustomProgram {
                name: String::new(),
                program: String::new(),
                args: vec!["--model={model}".into(), "$(a) b".into()],
            }),
        };
        let answer = cli(&program, dir.path(), &config, &messages(), &|| false);
        let answer = answer.ok().unwrap();
        assert!(
            answer.starts_with("[--model=m; touch x][$(a) b]\n# Instructions\n\nrules"),
            "{answer}"
        );
        config.model.clear();
        assert!(matches!(cli_args(&config), Err(Failure::NotSetUp(_))));
    }

    #[test]
    fn a_questions_error_carries_none_of_the_programs_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = program(dir.path(), "cat >/dev/null; echo PRIVATE >&2; exit 1").path;
        let config = Config {
            provider: Provider::CustomCli,
            base_url: String::new(),
            model: String::new(),
            via_orca: false,
            command: Some(basa_vault::assistant::CustomProgram {
                name: "Mine".into(),
                program: path.to_string_lossy().into_owned(),
                args: Vec::new(),
            }),
        };
        let answer = complete(&config, &messages(), &mut |_| {}, &|| false);
        let Err(Failure::Failed(_, message)) = answer else {
            panic!("answered");
        };
        assert!(
            message.starts_with("Mine") && !message.contains("PRIVATE"),
            "{message}"
        );
    }

    #[test]
    fn stopping_ends_the_program_and_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let late = dir.path().join("late");
        let program = program(
            dir.path(),
            &format!("(sleep 1; touch '{}') & wait", late.display()),
        );
        let start = Instant::now();
        let stopped = program.run(&[], dir.path(), String::new(), ANSWER_LIMIT, &|| {
            start.elapsed() > Duration::from_millis(200)
        });
        assert!(matches!(stopped, Err(Failure::Cancelled)));
        assert!(start.elapsed() < Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(1200));
        assert!(!late.exists());
    }
}
