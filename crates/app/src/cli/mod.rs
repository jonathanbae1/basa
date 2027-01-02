//! The command line (`spec/AGENT-API.md` section 2): `basa <group> <command> ... --workspace <dir>`.
//! JSON is the default for tool replies. Human output and CLI-only commands live here; MCP and
//! the hub call the same tool handlers through [`crate::door`].

pub mod args;
mod completions;
mod doctor;
mod format;
pub mod help;
pub mod import;
mod link;
mod skill;
pub mod sync;
pub mod vault_check;
mod watch;

use crate::door::Door;
use crate::door::args::validate_args;
use crate::door::replies::{Failure, exit_code};
use crate::door::table::{CliTable, TOOLS, ToolSpec, tool_for_command};
use args::{Globals, Input, RealInput};
use basa_core::ops::RejectCode;
use serde_json::{Map, Value};
use std::io::Write;
use std::path::Path;

/// What running a command produced.
pub enum Executed {
    /// Human text for standard output: help or the agent primer.
    Text(String),
    Reply(Value),
    Formatted {
        reply: Value,
        text: Option<String>,
        code: i32,
    },
    /// The process exit code of a command that is not a JSON reply (`mcp`).
    Exit(i32),
}

/// Run the command line and return the process exit code.
pub fn run(args: Vec<String>) -> i32 {
    match execute(&args, &RealInput) {
        Executed::Text(text) => {
            // A closed standard output leaves nobody to tell, so the write error is dropped.
            let _ = std::io::stdout().lock().write_all(text.as_bytes());
            0
        }
        Executed::Reply(reply) => {
            let code = exit_code(&reply);
            print_reply(&reply, None);
            code
        }
        Executed::Formatted { reply, text, code } => {
            print_reply(&reply, text.as_deref());
            code
        }
        Executed::Exit(code) => code,
    }
}

fn print_reply(reply: &Value, text: Option<&str>) {
    if let Some(Value::Array(warnings)) = reply.get("warnings") {
        for warning in warnings.iter().filter_map(Value::as_str) {
            eprintln!("basa: warning: {warning}");
        }
    }
    let mut out = std::io::stdout().lock();
    // A closed standard output leaves nobody to tell.
    let _ = match text {
        Some(text) => out.write_all(text.as_bytes()),
        None => writeln!(out, "{reply}"),
    };
}

pub fn execute(args: &[String], input: &dyn Input) -> Executed {
    let asks_for_help = args.iter().any(|a| a == "--help" || a == "-h");
    if args.first().is_some_and(|arg| arg == "mcp")
        && !asks_for_help
        && !args.iter().any(|arg| arg == "--format")
    {
        return Executed::Exit(crate::mcp::server::run(args[1..].to_vec()));
    }
    match dispatch(args, input) {
        Ok(executed) => executed,
        Err(failure) => Executed::Reply(failure.read_reply()),
    }
}

fn dispatch(args: &[String], input: &dyn Input) -> Result<Executed, Failure> {
    let (globals, rest) = args::split_globals(args)?;
    let (format, rest) = format::extract(rest)?;
    if rest.is_empty() {
        return Ok(Executed::Text(help::overview()));
    }
    if globals.help {
        return help::topic(&rest).map(Executed::Text);
    }
    let group = group_name(&rest[0]);
    let command = rest.get(1).map_or("", String::as_str);
    match group {
        "help" => return help::topic(&rest[1..]).map(Executed::Text),
        "blocks" => {
            if command != "--schema" || rest.len() != 2 {
                return Err(Failure::bad_argument(
                    "schema",
                    "usage: basa blocks --schema",
                ));
            }
            return Ok(Executed::Reply(basa_core::rich_blocks::schema()));
        }
        "version" | "--version" | "-V" => {
            if let Some(extra) = rest.get(1) {
                return Err(Failure::bad_argument(
                    "positional",
                    format!("unexpected argument {extra}: version takes no arguments"),
                ));
            }
            return Ok(Executed::Text(
                concat!("basa ", env!("CARGO_PKG_VERSION"), "\n").to_string(),
            ));
        }
        "guide" => {
            if let Some(extra) = rest.get(1) {
                return Err(Failure::bad_argument(
                    "positional",
                    format!("unexpected argument {extra}: guide takes no arguments"),
                ));
            }
            return Ok(Executed::Text(crate::guide::GUIDE.to_string()));
        }
        "mcp" => {
            let mut words = rest[1..].to_vec();
            if let Some(vault) = globals.vault {
                words.extend(["--workspace".into(), vault]);
            }
            if let Some(writer) = globals.writer {
                words.extend(["--writer".into(), writer]);
            }
            return Ok(Executed::Exit(crate::mcp::server::run(words)));
        }
        "watch" => {
            if let Some(extra) = rest.get(1) {
                return Err(Failure::bad_argument(
                    "positional",
                    format!("unexpected argument {extra}"),
                ));
            }
            return watch::run(Path::new(vault_of(&globals)?)).map(Executed::Exit);
        }
        "link" => return link::run(&rest[1..], &globals),
        "completions" => return completions::run(&rest[1..]).map(Executed::Text),
        "doctor" => {
            let reply = doctor::run(Path::new(vault_of(&globals)?), &rest[1..])?;
            let code = i32::from(reply["ok"] != true);
            let text = matches!(format, format::Format::Table | format::Format::Text)
                .then(|| format.render(&reply, doctor::TABLE))
                .flatten();
            return Ok(Executed::Formatted { reply, text, code });
        }
        "serve" => return crate::serve::run(&rest[1..], &globals),
        "sync" if tool_for_command(group, command).is_none() => {
            return sync::run(&rest[1..], &globals).map(|reply| present(reply, format, None));
        }
        _ => {}
    }
    match group {
        "skill" => skill::run(&rest[1..]),
        "import" | "workspace" if tool_for_command(group, command).is_none() => {
            let words = rest.get(2..).unwrap_or_default();
            match (group, command) {
                ("import", "notion") => {
                    import::run(words, &globals, input).map(|reply| present(reply, format, None))
                }
                ("workspace", "check") => {
                    if let Some(extra) = words.first() {
                        return Err(Failure::bad_argument(
                            "positional",
                            format!("unexpected argument {extra}"),
                        ));
                    }
                    vault_check::run(vault_of(&globals)?).map(|reply| present(reply, format, None))
                }
                _ => Err(unknown_command(&rest)),
            }
        }
        _ => {
            let (spec, words) = if let Some(spec) = tool_for_command(group, "") {
                (spec, &rest[1..])
            } else {
                let spec =
                    tool_for_command(group, command).ok_or_else(|| unknown_command(&rest))?;
                (spec, &rest[2..])
            };
            let alternate = spec.signature.args.iter().find_map(|arg| {
                let choice = arg.cli_choice?;
                let flag = format!("--{}", args::flag_of(arg));
                words
                    .windows(2)
                    .any(|pair| pair[0] == flag && pair[1] == choice.name)
                    .then_some((flag, choice))
            });
            let normalized = alternate.as_ref().map(|(flag, choice)| {
                words
                    .iter()
                    .enumerate()
                    .map(|(index, word)| {
                        if index > 0 && words[index - 1] == *flag && word == choice.name {
                            choice.replacement.to_string()
                        } else {
                            word.clone()
                        }
                    })
                    .collect::<Vec<_>>()
            });
            let words = normalized.as_deref().unwrap_or(words);
            let arguments = args::tool_arguments(&spec.signature, words, input)?;
            let arguments = validate_args(&spec.signature, &arguments)?;
            let vault = vault_of(&globals)?;
            let writer = globals.writer.as_deref().unwrap_or("cli");
            // Only the person's writers.json grants schema changes; no flag or argument of the call does
            let schema = crate::grants::schema_granted(writer).map_err(|message| {
                Failure::new(RejectCode::Io, "writers_config", message)
                    .with("file", crate::grants::FILE)
            })?;
            let mut door = match Door::open(Path::new(vault), writer, schema) {
                Ok(door) => door,
                Err(reply) => return Ok(Executed::Reply(reply)),
            };
            let call = alternate.map_or(spec.call, |(_, choice)| choice.call);
            let table = table_of(spec, &arguments);
            let reply = door.run(spec, call, arguments);
            Ok(present(reply, format, table))
        }
    }
}

/// A reply in the format asked for. An error reply is JSON in every format.
/// The columns of a command's human-readable table. `page list --show` asks for other things than
/// child pages, which have other fields to show.
fn table_of(spec: &ToolSpec, arguments: &Map<String, Value>) -> Option<CliTable> {
    let columns: &'static [&'static str] = match arguments.get("show").and_then(Value::as_str) {
        Some("meetings") => &["title", "started", "length", "open_actions", "path"],
        Some("trash") => &["title", "trashed_at", "id"],
        _ => return spec.cli_table,
    };
    Some(CliTable::new("pages", columns))
}

fn present(reply: Value, format: format::Format, table: Option<CliTable>) -> Executed {
    let code = exit_code(&reply);
    let text = table
        .and_then(|table| format.render(&reply, table))
        .or_else(|| (format == format::Format::Text && code == 0).then(|| format::text(&reply)));
    match text {
        Some(text) => Executed::Formatted {
            reply,
            text: Some(text),
            code,
        },
        None => Executed::Reply(reply),
    }
}

/// The name of a command group. `vault` is the older name of `workspace` and keeps working.
pub fn group_name(word: &str) -> &str {
    if word == "vault" { "workspace" } else { word }
}

/// `--workspace` is required on every command and is never taken from the environment (section 2.1).
pub fn vault_of(globals: &Globals) -> Result<&str, Failure> {
    globals.vault.as_deref().ok_or_else(|| {
        let here = std::env::current_dir()
            .ok()
            .and_then(|dir| enclosing_vault(&dir).map(Path::to_path_buf));
        Failure::bad_argument(
            "vault",
            match here {
                Some(dir) => format!(
                    "--workspace <dir> is required; the current folder is in the workspace {}",
                    dir.display()
                ),
                None => "--workspace <dir> is required".to_owned(),
            },
        )
    })
}

/// The nearest folder at or above `dir` that Basa has opened as a workspace: it holds Basa's own folder.
fn enclosing_vault(dir: &Path) -> Option<&Path> {
    dir.ancestors()
        .find(|folder| folder.join(basa_core::vault_paths::OWN_DIR).is_dir())
}

/// An unknown command names what the group does take, so the next call can be right.
fn unknown_command(words: &[String]) -> Failure {
    let shown: Vec<&str> = words.iter().take(2).map(String::as_str).collect();
    let group = words.first().map(String::as_str).unwrap_or_default();
    let known: Vec<&str> = TOOLS
        .iter()
        .filter(|t| t.command.0 == group && !t.command.1.is_empty())
        .map(|t| t.command.1)
        .collect();
    let advice = if known.is_empty() {
        "run `basa --help` for the commands".to_string()
    } else {
        format!(
            "{group} takes: {}; run `basa help {group}`",
            known.join(", ")
        )
    };
    Failure::bad_argument(
        "command",
        format!("unknown command {:?}: {advice}", shown.join(" ")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run_words(words: &[&str]) -> Executed {
        let args: Vec<String> = words.iter().map(std::string::ToString::to_string).collect();
        execute(&args, &RealInput)
    }

    fn reply(words: &[&str]) -> Value {
        match run_words(words) {
            Executed::Reply(v) => v,
            _ => panic!("expected a reply"),
        }
    }

    fn text(words: &[&str]) -> String {
        match run_words(words) {
            Executed::Text(t) => t,
            _ => panic!("expected text for {words:?}"),
        }
    }

    #[test]
    fn help_prints_text_not_json() {
        assert!(text(&[]).contains("page edit"));
        assert!(text(&["--help"]).contains("basa guide"));
        assert!(text(&["page", "--help"]).contains("page read"));
        assert_eq!(text(&["help"]), text(&[]));
        assert!(text(&["help", "all"]).contains("page history"));
    }

    #[test]
    fn every_command_explains_itself_two_ways() {
        for words in [
            &["page", "edit"][..],
            &["db", "update-row"][..],
            &["search"][..],
        ] {
            let mut asked: Vec<&str> = vec!["help"];
            asked.extend(words);
            let by_help = text(&asked);
            let mut flagged: Vec<&str> = words.to_vec();
            flagged.push("--help");
            assert_eq!(by_help, text(&flagged), "{words:?}");
            assert!(by_help.contains("Example:"), "{words:?}");
            assert!(by_help.contains("arguments:"), "{words:?}");
        }
    }

    #[test]
    fn guide_prints_the_primer() {
        let primer = text(&["guide"]);
        assert!(primer.starts_with("# Basa for agents"));
        assert!(primer.contains("base_revision"));
        let r = reply(&["guide", "extra"]);
        assert_eq!(exit_code(&r), 2);
    }

    #[test]
    fn every_spelling_of_version_prints_it_as_text() {
        let expected = format!("basa {}\n", env!("CARGO_PKG_VERSION"));
        for spelling in ["version", "--version", "-V"] {
            assert_eq!(text(&[spelling]), expected, "{spelling}");
        }
        assert_eq!(exit_code(&reply(&["--version", "extra"])), 2);
        assert!(text(&["help", "version"]).contains("basa --version"));
        assert!(text(&["--version", "--help"]).contains("basa --version"));
        assert!(text(&["help", "all"]).contains("--version"));
    }

    #[test]
    fn help_for_an_unknown_command_is_a_reply_that_says_where_to_look() {
        let r = reply(&["help", "page", "wat"]);
        assert_eq!(r["code"], "invalid");
        assert!(r["message"].as_str().unwrap().contains("basa help all"));
    }

    #[test]
    fn parse_failures_are_json_replies_with_exit_2() {
        for words in [
            &["page", "read", "p"][..],            // no --vault
            &["page", "wat", "--vault", "/v"][..], // unknown command
            &["wat", "--vault", "/v"][..],
            &["page", "read", "--vault", "/v"][..], // no page
            &["page", "list", "--limit", "x", "--vault", "/v"][..],
            &["vault", "check", "extra", "--vault", "/v"][..],
            &["import", "notion", "--vault", "/v"][..],
            &["page"][..],
        ] {
            let r = reply(words);
            assert_eq!(exit_code(&r), 2, "{words:?}: {r}");
            assert_eq!(r["code"], "invalid");
            assert_eq!(r["detail"]["reason"], "bad_argument");
        }
    }

    #[test]
    fn an_unknown_command_names_the_commands_of_its_group() {
        let r = reply(&["page", "wat", "--vault", "/v"]);
        let message = r["message"].as_str().unwrap();
        for command in ["list", "read", "edit", "history", "restore"] {
            assert!(message.contains(command), "{message}");
        }
    }

    #[test]
    fn argument_errors_carry_a_hint_that_names_the_fix() {
        let r = reply(&["page", "append", "p.md", "--content", "x", "--vault", "/v"]);
        assert_eq!(r["detail"]["argument"], "base_revision");
        assert!(r["hint"].as_str().unwrap().contains("read_page"), "{r}");
    }

    #[test]
    fn a_bad_writer_is_reported_before_the_vault_is_touched() {
        let r = reply(&["tags", "--vault", "/nonexistent", "--writer", "bad name"]);
        assert_eq!(r["detail"]["reason"], "bad_writer");
        assert_eq!(r["detail"]["argument"], "writer");
        assert_eq!(
            r["detail"],
            json!({"reason":"bad_writer","argument":"writer"})
        );
    }
}
