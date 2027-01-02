//! Shell completion candidates come from the door table and the CLI-only help entries.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use crate::door::{replies::Failure, table::TOOLS};

pub(super) struct CliCommand {
    paths: &'static [&'static str],
    pub usage: &'static str,
    pub title: &'static str,
}

pub(super) const CLI_ONLY: &[CliCommand] = &[
    CliCommand {
        paths: &["link"],
        usage: "link <page> [--markdown]",
        title: "Print a link that opens a page in Basa",
    },
    CliCommand {
        paths: &["import notion"],
        usage: "import notion <source> [--dry-run true|false] [--notion-meta <dir>]",
        title: "Import a Notion export into an empty workspace",
    },
    CliCommand {
        paths: &["workspace check"],
        usage: "workspace check",
        title: "Check a workspace's files read-only and report problems",
    },
    CliCommand {
        paths: &["mcp"],
        usage: "mcp [--writer <name>]",
        title: "Start the MCP server on standard input and output",
    },
    CliCommand {
        paths: &[
            "serve init",
            "serve token add",
            "serve token revoke",
            "serve token list",
            "serve device remove",
        ],
        usage: "serve [init | token add|revoke|list | device remove | --listen <addr>]",
        title: "Run the hub for sync and the HTTP door, and manage its tokens",
    },
    CliCommand {
        paths: &["sync"],
        usage: "sync --hub <url> --token-file <file> [--device <name>] [--release true]",
        title: "Run one sync cycle of this workspace with a hub",
    },
    CliCommand {
        paths: &["watch"],
        usage: "watch",
        title: "Stream JSON lines for workspace changes until interrupted",
    },
    CliCommand {
        paths: &["completions bash", "completions fish", "completions zsh"],
        usage: "completions zsh|bash|fish",
        title: "Generate shell command completions",
    },
    CliCommand {
        paths: &["doctor"],
        usage: "doctor [--hub <url>] [--token <token>] [--search-index status|clear|rebuild]",
        title: "Diagnose workspace state, locking and hub credentials",
    },
    CliCommand {
        paths: &["blocks --schema"],
        usage: "blocks --schema",
        title: "Print the rich block schema as JSON (no workspace required)",
    },
    CliCommand {
        paths: &["skill print", "skill install"],
        usage: "skill print | install [--to claude|codex|agents|<dir>] [--force]",
        title: "Print or install the Basa skill for coding agents",
    },
    CliCommand {
        paths: &["guide"],
        usage: "guide",
        title: "Print the agent primer",
    },
    CliCommand {
        paths: &["version"],
        usage: "version | --version | -V",
        title: "Print the version of basa",
    },
    CliCommand {
        paths: &["help all"],
        usage: "help [all | <group> [<command>]]",
        title: "Show the overview, full reference or one help topic",
    },
];

type Candidates = BTreeMap<String, BTreeSet<&'static str>>;

fn add_path(entries: &mut Candidates, words: impl IntoIterator<Item = &'static str>) {
    let mut prefix = String::new();
    for word in words {
        entries.entry(prefix.clone()).or_default().insert(word);
        if !prefix.is_empty() {
            prefix.push(' ');
        }
        prefix.push_str(word);
    }
}

fn candidates() -> Candidates {
    let mut entries = Candidates::new();
    for spec in TOOLS {
        add_path(
            &mut entries,
            [spec.command.0, spec.command.1]
                .into_iter()
                .filter(|word| !word.is_empty()),
        );
    }
    for command in CLI_ONLY {
        for path in command.paths {
            add_path(&mut entries, path.split_ascii_whitespace());
        }
    }
    entries
}

pub(super) fn run(words: &[String]) -> Result<String, Failure> {
    let [shell] = words else {
        return Err(Failure::bad_argument(
            "shell",
            "use `basa completions zsh|bash|fish`",
        ));
    };
    let candidates = candidates();
    match shell.as_str() {
        "zsh" => Ok(posix(&candidates, true)),
        "bash" => Ok(posix(&candidates, false)),
        "fish" => Ok(fish(&candidates)),
        _ => Err(Failure::bad_argument(
            "shell",
            "completions supports zsh, bash or fish",
        )),
    }
}

const POSIX_SCAN: &str = r#"  for word in "$@"; do
    if [ -n "$option" ]; then option=''; continue; fi
    case "$word" in
      --workspace|--vault|--writer|--format) option=$word ;;
      --*) return 1 ;;
      *) key="${key:+$key }$word" ;;
    esac
  done
  case "$option" in
    --format) choices='json table md text'; if [ "$key" = 'page read' ]; then choices="$choices markdown blocks tree"; fi ;;
    --workspace|--vault|--writer) return 1 ;;
    *)
      case "$key" in
"#;

fn posix(candidates: &Candidates, zsh: bool) -> String {
    let mut out = String::from(if zsh {
        "#compdef basa\nlocal key='' option='' word choices\nset -- \"${(@)words[2,$((CURRENT - 1))]}\"\n"
    } else {
        "_basa() {\n  local key='' option='' word choices\n  set -- \"${COMP_WORDS[@]:1:$((COMP_CWORD - 1))}\"\n"
    });
    out.push_str(POSIX_SCAN);
    for (key, words) in candidates {
        write!(out, "        '{key}') choices='").unwrap();
        for (i, word) in words.iter().enumerate() {
            if i != 0 {
                out.push(' ');
            }
            out.push_str(word);
        }
        out.push_str("' ;;\n");
    }
    out.push_str("        *) return 1 ;;\n      esac ;;\n  esac\n");
    out.push_str(if zsh {
        "  compadd -- ${=choices}\n"
    } else {
        "  COMPREPLY=( $(compgen -W \"$choices\" -- \"${COMP_WORDS[COMP_CWORD]}\") )\n}\ncomplete -o default -F _basa basa\n"
    });
    out
}

fn fish(candidates: &Candidates) -> String {
    let mut out = String::from(
        r#"function __basa_candidates
    set -l key
    set -l option
    set -l words (commandline -opc)
    set -e words[1]
    for word in $words
        if test -n "$option"
            set option
            continue
        end
        switch $word
            case --workspace --vault --writer --format
                set option $word
            case '--*'
                return
            case '*'
                set -a key $word
        end
    end
    if test -n "$option"
        return
    end
    switch "$key"
"#,
    );
    for (key, words) in candidates {
        writeln!(out, "        case '{key}'").unwrap();
        write!(out, "            printf '%s\\n'").unwrap();
        for word in words {
            write!(out, " '{word}'").unwrap();
        }
        out.push('\n');
    }
    out.push_str("    end\nend\ncomplete -c basa -a '(__basa_candidates)'\ncomplete -c basa -l workspace -r -a '(__fish_complete_directories)'\ncomplete -c basa -l writer -r\ncomplete -c basa -l format -x -a 'json table md text'\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zsh_has_every_tool_command_in_its_group() {
        let script = run(&["zsh".to_owned()]).unwrap();
        for spec in TOOLS {
            let (group, command) = spec.command;
            let (prefix, word) = if command.is_empty() {
                ("", group)
            } else {
                (group, command)
            };
            let arm = format!("'{prefix}') choices='");
            assert!(
                script.lines().any(|line| line
                    .trim()
                    .strip_prefix(&arm)
                    .and_then(|line| line.split_once('\''))
                    .is_some_and(|(choices, _)| choices
                        .split_ascii_whitespace()
                        .any(|choice| choice == word))),
                "missing basa {group} {command}"
            );
        }
    }
}
