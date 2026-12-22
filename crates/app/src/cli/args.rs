//! Command-line arguments into the JSON `arguments` object of an MCP `tools/call` (`spec/AGENT-API.md`
//! section 2.2): `snake_case` becomes `--kebab-case`, booleans take `true` or `false` except for
//! bare reply flags, arrays repeat the flag, objects are JSON text, `@path` or `-`, and Markdown
//! is `--content` or `--content-file`.
//! The door validates the result again; this module only decides what each token means.

use crate::door::args::reserved_writer;
use crate::door::replies::Failure;
use crate::door::table::{ArgSpec, Kind, Signature};
use serde_json::{Map, Value};
use std::io::Read;

/// Where flag values that name a file or standard input come from.
pub trait Input {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>>;
    fn read_stdin(&self) -> std::io::Result<Vec<u8>>;
}

pub struct RealInput;

impl Input for RealInput {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn read_stdin(&self) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        std::io::stdin().lock().read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// Flags every command takes, taken out of the argument list before the command is read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Globals {
    pub vault: Option<String>,
    pub writer: Option<String>,
    pub help: bool,
}

/// Split `--workspace <dir>` (or its older spelling `--vault`), `--writer <name>` and `--help` from
/// the rest of `args`.
pub fn split_globals(args: &[String]) -> Result<(Globals, Vec<String>), Failure> {
    let mut globals = Globals::default();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let token = args[i].as_str();
        match token {
            "--help" | "-h" => globals.help = true,
            "--workspace" | "--vault" | "--writer" => {
                // Errors name the argument `vault`, which callers match on, whichever spelling was typed.
                let name = match token {
                    "--writer" => "writer",
                    _ => "vault",
                };
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| Failure::bad_argument(name, format!("{token} needs a value")))?;
                let slot = if name == "vault" {
                    &mut globals.vault
                } else {
                    &mut globals.writer
                };
                if slot.replace(value.clone()).is_some() {
                    return Err(Failure::bad_argument(
                        name,
                        format!("{token} was given twice"),
                    ));
                }
                i += 1;
            }
            _ => rest.push(args[i].clone()),
        }
        i += 1;
    }
    if let Some(writer) = &globals.writer
        && reserved_writer(writer)
    {
        return Err(Failure::invalid(
            "bad_writer",
            format!("the writer name {writer:?} is reserved for Basa itself (app, sync, hub): give the agent its own name"),
        )
        .with("argument", "writer"));
    }
    Ok((globals, rest))
}

fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

/// The command-line flag of an argument: `--kebab-case` of its name unless the table says otherwise.
pub fn flag_of(spec: &ArgSpec) -> String {
    spec.flag.map_or_else(|| kebab(spec.name), str::to_string)
}

/// A flag value that may be literal text, `@path` or `-` (standard input).
struct Reader<'a> {
    input: &'a dyn Input,
    stdin_used: bool,
}

impl Reader<'_> {
    fn stdin(&mut self, argument: &str) -> Result<Vec<u8>, Failure> {
        if self.stdin_used {
            return Err(Failure::bad_argument(
                argument,
                "only one flag may read standard input",
            ));
        }
        self.stdin_used = true;
        self.input.read_stdin().map_err(|e| {
            Failure::bad_argument(argument, format!("cannot read standard input: {e}"))
        })
    }

    fn file(&self, argument: &str, path: &str) -> Result<Vec<u8>, Failure> {
        self.input
            .read_file(path)
            .map_err(|e| Failure::bad_argument(argument, format!("cannot read {path}: {e}")))
    }

    fn utf8(argument: &str, bytes: Vec<u8>) -> Result<String, Failure> {
        String::from_utf8(bytes).map_err(|_| {
            Failure::invalid("bad_utf8", format!("{argument} is not valid UTF-8"))
                .with("argument", argument)
        })
    }

    fn json(&mut self, argument: &str, text: &str) -> Result<Value, Failure> {
        let owned;
        let text = if text == "-" {
            owned = Self::utf8(argument, self.stdin(argument)?)?;
            owned.as_str()
        } else if let Some(path) = text.strip_prefix('@') {
            owned = Self::utf8(argument, self.file(argument, path)?)?;
            owned.as_str()
        } else {
            text
        };
        serde_json::from_str(text).map_err(|e| {
            Failure::invalid("bad_json", format!("{argument} is not valid JSON: {e}"))
                .with("argument", argument)
        })
    }
}

fn value_of(spec: &ArgSpec, text: &str, reader: &mut Reader) -> Result<Value, Failure> {
    let name = spec.name;
    Ok(match spec.kind {
        Kind::Int { .. } => Value::from(text.parse::<i64>().map_err(|_| {
            Failure::bad_argument(name, format!("--{} takes an integer", flag_of(spec)))
        })?),
        Kind::Bool => match text {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => {
                return Err(Failure::bad_argument(
                    name,
                    format!("--{} takes true or false", flag_of(spec)),
                ));
            }
        },
        Kind::JsonArray(_) | Kind::JsonObject { .. } => reader.json(name, text)?,
        Kind::BaseRevision | Kind::NullablePage if text == "null" => Value::Null,
        _ => Value::String(text.to_string()),
    })
}

/// The arguments of `spec` from the words after the command. A word that starts with `--` is a flag
/// and takes the next word as its value unless it is a reply flag; the first other word is the positional.
pub fn tool_arguments(
    spec: &Signature,
    words: &[String],
    input: &dyn Input,
) -> Result<Value, Failure> {
    let mut reader = Reader {
        input,
        stdin_used: false,
    };
    let mut out = Map::new();
    let mut i = 0;
    while i < words.len() {
        let word = words[i].as_str();
        let Some(flag) = word.strip_prefix("--").filter(|f| !f.is_empty()) else {
            let Some(name) = spec.positional else {
                return Err(Failure::bad_argument(
                    "positional",
                    format!("unexpected argument {word}"),
                ));
            };
            let a = spec
                .args
                .iter()
                .find(|a| a.name == name)
                .expect("positional is an argument");
            if out.contains_key(name) {
                return Err(Failure::bad_argument(
                    name,
                    format!("unexpected argument {word}"),
                ));
            }
            let value = value_of(a, word, &mut reader)?;
            out.insert(name.to_string(), value);
            i += 1;
            continue;
        };
        let content_file = flag.strip_suffix("-file").and_then(|base| {
            spec.args
                .iter()
                .find(|a| matches!(a.kind, Kind::FileText { .. }) && flag_of(a) == base)
        });
        let a = spec
            .args
            .iter()
            .find(|a| flag_of(a) == flag)
            .or(content_file)
            .ok_or_else(|| Failure::bad_argument(flag, format!("unknown flag --{flag}")))?;
        i += 1;
        let value = if a.kind == Kind::ReplyFlag {
            Value::Bool(true)
        } else {
            let text = words
                .get(i)
                .ok_or_else(|| Failure::bad_argument(a.name, format!("--{flag} needs a value")))?;
            i += 1;
            if content_file.is_some_and(|c| c.name == a.name) && flag != flag_of(a) {
                let bytes = if text == "-" {
                    reader.stdin(a.name)?
                } else {
                    reader.file(a.name, text)?
                };
                Value::String(Reader::utf8(a.name, bytes)?)
            } else {
                value_of(a, text, &mut reader)?
            }
        };
        if a.kind == Kind::TextList {
            let list = out
                .entry(a.name.to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(items) = list {
                items.push(value);
            }
        } else if out.insert(a.name.to_string(), value).is_some() {
            return Err(Failure::bad_argument(
                a.name,
                format!(
                    "{} was given twice (--content and --content-file are exclusive)",
                    a.name
                ),
            ));
        }
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::door::table::tool_spec;
    use serde_json::json;
    use std::collections::HashMap;

    struct Fake {
        files: HashMap<&'static str, Vec<u8>>,
        stdin: Vec<u8>,
    }

    impl Input for Fake {
        fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
        }

        fn read_stdin(&self) -> std::io::Result<Vec<u8>> {
            Ok(self.stdin.clone())
        }
    }

    fn fake() -> Fake {
        Fake {
            files: HashMap::from([
                ("ops.json", br#"[{"op":"append","markdown":"x"}]"#.to_vec()),
                ("body.md", "# Hi\n".as_bytes().to_vec()),
                ("bad.md", vec![0xff, 0xfe]),
            ]),
            stdin: b"from stdin".to_vec(),
        }
    }

    fn words(s: &[&str]) -> Vec<String> {
        s.iter().map(std::string::ToString::to_string).collect()
    }

    fn parse(tool: &str, w: &[&str]) -> Result<Value, Failure> {
        tool_arguments(&tool_spec(tool).unwrap().signature, &words(w), &fake())
    }

    #[test]
    fn globals_are_taken_from_anywhere() {
        let (g, rest) = split_globals(&words(&[
            "page", "--vault", "/v", "read", "p", "--writer", "bot",
        ]))
        .unwrap();
        assert_eq!(g.vault.as_deref(), Some("/v"));
        assert_eq!(g.writer.as_deref(), Some("bot"));
        assert!(!g.help);
        assert_eq!(rest, ["page", "read", "p"]);
        assert!(split_globals(&words(&["--vault"])).is_err());
        assert!(split_globals(&words(&["--vault", "a", "--vault", "b"])).is_err());
        assert!(split_globals(&words(&["page", "-h"])).unwrap().0.help);
    }

    #[test]
    fn kebab_flags_and_positional_become_arguments() {
        let v = parse(
            "edit_page",
            &[
                "Projects/Plan.md",
                "--base-revision",
                "abc",
                "--content",
                "# x",
                "--resolves",
                "a",
                "--resolves",
                "b",
            ],
        )
        .unwrap();
        assert_eq!(
            v,
            json!({"page":"Projects/Plan.md","base_revision":"abc","content":"# x","resolves":["a","b"]})
        );
    }

    #[test]
    fn flag_value_forms() {
        let v = parse(
            "list_pages",
            &["--limit", "5", "--offset", "10", "--parent", "k3f9a2"],
        )
        .unwrap();
        assert_eq!(v, json!({"limit":5,"offset":10,"parent":"k3f9a2"}));
        let v = parse(
            "get_graph",
            &["--tags", "true", "--orphans", "false", "--depth", "2"],
        )
        .unwrap();
        assert_eq!(v, json!({"tags":true,"orphans":false,"depth":2}));
        let v = parse(
            "create_page",
            &[
                "--title",
                "N",
                "--tag",
                "a",
                "--tag",
                "b",
                "--properties",
                r#"{"Status":"Applied"}"#,
            ],
        )
        .unwrap();
        assert_eq!(
            v,
            json!({"title":"N","tags":["a","b"],"properties":{"Status":"Applied"}})
        );
        let v = parse(
            "edit_page",
            &["p", "--base-revision", "null", "--ops", "@ops.json"],
        )
        .unwrap();
        assert_eq!(v["base_revision"], Value::Null);
        assert_eq!(v["ops"], json!([{"op":"append","markdown":"x"}]));
        let v = parse("search_pages", &["-spec foo", "--limit", "3"]).unwrap();
        assert_eq!(v["query"], "-spec foo");
    }

    #[test]
    fn content_comes_from_text_file_or_stdin() {
        let v = parse(
            "append_to_page",
            &["p", "--base-revision", "r", "--content-file", "body.md"],
        )
        .unwrap();
        assert_eq!(v["content"], "# Hi\n");
        let v = parse(
            "append_to_page",
            &["p", "--base-revision", "r", "--content-file", "-"],
        )
        .unwrap();
        assert_eq!(v["content"], "from stdin");
        let f = parse(
            "append_to_page",
            &["p", "--base-revision", "r", "--content-file", "bad.md"],
        )
        .unwrap_err();
        assert_eq!(f.reason, "bad_utf8");
        let f = parse(
            "append_to_page",
            &[
                "p",
                "--base-revision",
                "r",
                "--content",
                "a",
                "--content-file",
                "body.md",
            ],
        )
        .unwrap_err();
        assert_eq!(f.reason, "bad_argument");
        let f = parse(
            "append_to_page",
            &["p", "--base-revision", "r", "--content-file", "missing.md"],
        )
        .unwrap_err();
        assert_eq!(f.reason, "bad_argument");
    }

    #[test]
    fn only_one_flag_reads_standard_input() {
        let f = parse(
            "edit_page",
            &[
                "p",
                "--base-revision",
                "r",
                "--content-file",
                "-",
                "--ops",
                "-",
            ],
        )
        .unwrap_err();
        assert_eq!(f.reason, "bad_argument");
        assert!(f.message.contains("standard input"));
    }

    #[test]
    fn parse_failures_name_the_argument() {
        assert_eq!(
            parse("list_pages", &["--limit", "five"])
                .unwrap_err()
                .detail["argument"],
            "limit"
        );
        assert_eq!(
            parse("get_graph", &["--tags"]).unwrap_err().reason,
            "bad_argument"
        );
        assert_eq!(
            parse("get_graph", &["--tags", "yes"]).unwrap_err().reason,
            "bad_argument"
        );
        assert_eq!(
            parse("list_pages", &["--nope", "1"]).unwrap_err().detail["argument"],
            "nope"
        );
        assert_eq!(
            parse("list_pages", &["stray"]).unwrap_err().reason,
            "bad_argument"
        );
        assert_eq!(
            parse("read_page", &["a", "b"]).unwrap_err().reason,
            "bad_argument"
        );
        assert_eq!(
            parse("list_pages", &["--limit", "1", "--limit", "2"])
                .unwrap_err()
                .reason,
            "bad_argument"
        );
        assert_eq!(
            parse("update_row", &["r", "--properties", "{not json"])
                .unwrap_err()
                .reason,
            "bad_json"
        );
        // Flags of other tools, and the underscore spelling, do not exist.
        assert!(parse("list_pages", &["--base_revision", "x"]).is_err());
        assert!(parse("list_tags", &["--limit", "1"]).is_err());
    }
}
