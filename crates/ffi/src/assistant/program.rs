//! Codex and Claude Code as the model behind the assistant.
//!
//! The program is asked for text and nothing else. It starts in an empty temporary folder, without the person's own
//! settings, hooks, plugins and MCP servers, and without tools: Claude Code gets an empty tool list, Codex a read-only
//! sandbox with its tools switched off. It is never told where the vault is. Edits come back in its answer and go
//! through the same checks and the same coordinated write as any other model's.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use basa_vault::assistant::{Config, Provider};
use serde_json::Value;

use super::FfiAssistantCheckState as State;
use super::provider::{Failure, Message, Role, clip};

const ANSWER_LIMIT: Duration = Duration::from_mins(10);
const CHECK_LIMIT: Duration = Duration::from_secs(20);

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

fn name(provider: Provider) -> (&'static str, &'static str) {
    match provider {
        Provider::ClaudeCode => ("claude", "Claude Code"),
        _ => ("codex", "Codex"),
    }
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
        vec![format!("{program}.exe"), format!("{program}.cmd")]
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

struct Finished {
    success: bool,
    out: String,
    err: String,
}

/// An installed program, and the folders it finds its own helpers in.
struct Program {
    path: PathBuf,
    folders: OsString,
    label: &'static str,
}

impl Program {
    fn find(provider: Provider) -> Result<Program, Failure> {
        let (program, label) = name(provider);
        let folders = search_path();
        let path = find(program, &folders).ok_or_else(|| {
            Failure::Failed(
                State::NotInstalled,
                format!("{label} is not installed on this computer."),
            )
        })?;
        Ok(Program {
            path,
            folders: std::env::join_paths(&folders).unwrap_or_default(),
            label,
        })
    }

    fn failed(&self, what: &str) -> Failure {
        Failure::Failed(State::Rejected, format!("{} {what}", self.label))
    }

    fn run(
        &self,
        args: &[OsString],
        folder: &Path,
        input: String,
        limit: Duration,
        stop: &dyn Fn() -> bool,
    ) -> Result<Finished, Failure> {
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
        let mut child = command
            .spawn()
            .map_err(|error| self.failed(&format!("could not be started: {error}")))?;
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
        // Something the program left running can hold the pipes open; what it wrote is here by then.
        let text = |from: mpsc::Receiver<String>| {
            from.recv_timeout(Duration::from_secs(5))
                .unwrap_or_default()
        };
        Ok(Finished {
            success: status.success(),
            out: text(out),
            err: text(err),
        })
    }
}

fn collect(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receive
}

fn kill(child: &mut Child) {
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

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

fn scratch() -> Result<tempfile::TempDir, Failure> {
    tempfile::tempdir().map_err(|error| {
        Failure::Failed(
            State::Rejected,
            format!("A temporary folder could not be made: {error}"),
        )
    })
}

pub(super) fn check(provider: Provider) -> Result<(), Failure> {
    let program = Program::find(provider)?;
    let folder = scratch()?;
    let (asked, login) = match provider {
        Provider::ClaudeCode => (args(&["auth", "status"]), "claude auth login"),
        _ => (args(&["login", "status"]), "codex login"),
    };
    let done = program.run(&asked, folder.path(), String::new(), CHECK_LIMIT, &|| false)?;
    if done.success {
        Ok(())
    } else {
        Err(Failure::Failed(
            State::NotSignedIn,
            format!(
                "{} is not signed in. Run `{login}` in a terminal.",
                program.label
            ),
        ))
    }
}

pub(super) fn complete(
    config: &Config,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let program = Program::find(config.provider)?;
    let folder = scratch()?;
    let answer = if config.provider == Provider::ClaudeCode {
        claude(&program, folder.path(), config.model.trim(), messages, stop)
    } else {
        codex(&program, folder.path(), config.model.trim(), messages, stop)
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

fn write_file(program: &Program, path: &Path, text: &str) -> Result<(), Failure> {
    fs::write(path, text)
        .map_err(|error| program.failed(&format!("could not be given its instructions: {error}")))
}

/// The last thing a failed program said.
fn last_words(text: &str) -> String {
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    line.map_or_else(
        || "stopped without a reason.".to_owned(),
        |line| format!("stopped: {}", clip(line)),
    )
}

fn claude(
    program: &Program,
    folder: &Path,
    model: &str,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let system: String = messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.text.as_str())
        .collect();
    // a file, as a command line has a length limit and other programs can read it
    let instructions = folder.join("instructions.md");
    write_file(program, &instructions, &system)?;
    let mut asked = args(&[
        "-p",
        "--output-format",
        "json",
        "--tools",
        "",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--system-prompt-file",
    ]);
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
        Some(result) => Err(program.failed(&last_words(
            result["result"].as_str().unwrap_or(done.err.as_str()),
        ))),
        None => Err(program.failed(&last_words(&done.err))),
    }
}

fn codex(
    program: &Program,
    folder: &Path,
    model: &str,
    messages: &[Message],
    stop: &dyn Fn() -> bool,
) -> Result<String, Failure> {
    let known = program.run(
        &args(&["features", "list"]),
        folder,
        String::new(),
        CHECK_LIMIT,
        stop,
    )?;
    let known: Vec<&str> = known
        .out
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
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
    for feature in CODEX_FEATURES.iter().filter(|name| known.contains(name)) {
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
        return Err(program.failed(&last_words(&done.err)));
    }
    fs::read_to_string(&answer).map_err(|error| program.failed(&format!("left no answer: {error}")))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in program that runs `script`.
    fn program(folder: &Path, script: &str) -> Program {
        let path = folder.join("program");
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Program {
            path,
            folders: "/usr/bin:/bin".into(),
            label: "Test",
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
