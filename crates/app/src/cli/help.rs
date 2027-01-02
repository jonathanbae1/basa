//! `basa --help`, `basa help [<group> [<command>]]` and `<command> --help`: the overview, one
//! group, or one command with its arguments, a worked example and what to do with the reply.
//! Descriptions, examples and usage lines all come from the shared agent tool table.

use super::args::flag_of;
use super::completions::CLI_ONLY;
use crate::door::replies::Failure;
use crate::door::table::{ArgSpec, Effect, Kind, TOOLS, ToolSpec, tool_for_command};
use serde_json::Value;

const WIDTH: usize = 98;

const EXIT_CODES: &str = "\
Exit codes: 0 success (a read, or outcome applied/merged), 1 lock_timeout/io/internal, 2 invalid,
3 conflict (the outcome, or a write rejected with code conflict under --on-conflict reject),
4 read_only/over_limit/address/exists/not_found. Error replies stay JSON and have code, message, detail
and usually a hint that names the fix.";

/// The text of `basa`, `basa --help` and `basa help`.
pub fn overview() -> String {
    r"  ____    _    ____    _
 | __ )  / \  / ___|  / \
 |  _ \ / _ \ \___ \ / _ \     Markdown notes for people and agents
 | |_) / ___ \ ___) / ___ \
 |____/_/   \_\____/_/   \_\

Start here   Replace ~/Notes with your workspace folder of Markdown files.
  basa page list --workspace ~/Notes --format table
  basa search meeting --workspace ~/Notes --format table
  basa page read Meeting.md --workspace ~/Notes
  basa link Meeting.md --workspace ~/Notes

Explore      Run basa help <command> for options and examples.
  page, search, tags, graph, link      Find, edit and share pages
  db, template, file, batch, change    Work with rows, files and changes
  tasks, task, personal-task(s)        Find and complete tasks
  workspace, doctor, watch, import     Check, monitor or import a workspace
  sync, serve                          Sync devices or run a hub
  guide, mcp, skill, blocks            Set up agents and shell tools

  basa help page           Browse page commands
  basa page edit --help    See how to edit a page safely
  basa help all            Browse the full command reference
  basa guide               Read the agent guide
"
    .into()
}

fn catalog() -> String {
    let mut out = String::from(
        "Usage: basa <command> [options] --workspace <dir>
Run `basa help <group> <command>` for an example or `basa guide` for the agent guide.

Commands:
",
    );
    for spec in TOOLS {
        out.push_str(&format!("  {}\n      {}\n", usage(spec), spec.title));
    }
    for command in CLI_ONLY {
        out.push_str(&format!("  {}\n      {}\n", command.usage, command.title));
    }
    out.push_str(
        "
A page is a page id or a workspace-relative path ending in .md (never a title; find one with `basa search`).
A JSON value is literal text, @path (a file) or - (standard input). Workspace commands take
--workspace <dir>, the workspace folder (--vault, its older name, still works);
commands that write take --writer <name> (default cli): give each agent its own name, the person sees
it in the history and the app's Inbox. db add-property, db update-property and db save-view also need the
person's grant for that writer in writers.json in Basa's state directory; without it they answer
schema_not_granted.
Replies are JSON by default. --format table or md shows list results as a table and leaves other replies
as JSON; --format text shows any successful reply for reading. Error replies are always JSON.
",
    );
    out.push_str(EXIT_CODES);
    out.push('\n');
    out
}

/// The help for the words after `help` (or before `--help`). An empty list is the overview.
pub fn topic(words: &[String]) -> Result<String, Failure> {
    let group = super::group_name(words.first().map(String::as_str).unwrap_or_default());
    let command = words.get(1).map(String::as_str).unwrap_or_default();
    if group.is_empty() {
        return Ok(overview());
    }
    if let Some(spec) = tool_for_command(group, command) {
        return Ok(command_help(spec));
    }
    match (group, command) {
        ("all", "") => Ok(catalog()),
        ("link", "") => Ok(LINK.to_string()),
        ("import", "notion" | "") => Ok(IMPORT.to_string()),
        ("workspace", "check") => Ok(VAULT_CHECK.to_string()),
        ("workspace", "") => Ok(format!("{}\n{VAULT_CHECK}", group_help(group))),
        ("skill", _) => Ok(SKILL.to_string()),
        ("mcp", _) => Ok(MCP.to_string()),
        ("serve", _) => Ok(SERVE.to_string()),
        ("sync", _) => Ok(SYNC.to_string()),
        ("blocks", _) => Ok("basa blocks --schema\n\nPrint the JSON schema for rich Markdown callouts and fences without opening a vault. MCP clients can read the same JSON at basa://blocks/schema.\n".into()),
        ("guide", _) => Ok(GUIDE.to_string()),
        ("version" | "--version" | "-V", _) => Ok("basa version\nbasa --version\nbasa -V\n\nPrint this build's version as plain text. Needs no workspace.\n".into()),
        ("watch", _) => Ok("basa watch --workspace <dir>\n\nPrint one line of JSON per workspace change batch until interrupted, with the changed and removed paths, their class and any known writer.\n".into()),
        ("completions", _) => Ok("basa completions zsh|bash|fish\n\nGenerate shell completion definitions. Save zsh output as _basa on fpath before compinit. Source the Bash or fish output in that shell.\n".into()),
        ("doctor", _) => Ok("basa doctor --workspace <dir> [--hub <url>] [--token <token>] [--search-index status|clear|rebuild] [--format table]\n\nCheck workspace state and, when configured, the hub and its device bearer token. The hub URL defaults to the one stored by basa sync; the token is not stored. The local search index is checked by default. Clear or rebuild affects only derived search data. Print each check and how to fix any failure. Exit 1 if any check fails.\n".into()),
        ("help", _) => Ok(overview()),
        (_, "") if TOOLS.iter().any(|spec| spec.command.0 == group) => Ok(group_help(group)),
        _ => Err(Failure::bad_argument(
            "command",
            format!(
                "no help for {:?}: run `basa help all` for the commands",
                words.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
            ),
        )),
    }
}

fn group_help(group: &str) -> String {
    let mut out =
        format!("basa {group}: commands (run `basa help {group} <command>` for one):\n\n");
    for spec in TOOLS.iter().filter(|t| t.command.0 == group) {
        out.push_str(&format!(
            "  {group} {:<16} {}\n",
            spec.command.1, spec.title
        ));
    }
    out
}

const SKILL: &str = "\
basa skill print
basa skill install [--to claude|codex|agents|<dir>] [--force]

The Basa skill is a SKILL.md that teaches a coding agent how to work in a workspace with these
commands and tools. print writes it to standard output. install writes it where the agent looks for
skills: claude (the default) is ~/.claude/skills, or $CLAUDE_CONFIG_DIR/skills; codex and agents are
~/.agents/skills, which omp and pi read too; any other value is a skills folder, and the file becomes
<dir>/basa/SKILL.md. A copy you have edited is left alone unless you pass --force. Neither needs a
workspace.

Example:
  basa skill install --to claude
";

const LINK: &str = "\
basa link <page> --workspace <dir> [--markdown]

Print a basa://page/<id> link that opens the page in Basa.
Use a page id or a path relative to the workspace, including .md.
Add --markdown to use the page title as the link text.

Example:
  basa link Meeting.md --workspace ~/Notes
  basa link 'Work/Team notes.md' --workspace ~/Notes --markdown
";

const IMPORT: &str = "\
basa import notion <source> --workspace <target> [--dry-run true|false] [--notion-meta <dir>]

Import a Notion \"Markdown & CSV\" export (the .zip Notion delivers, or the unpacked folder) into a
new workspace. --workspace names the target folder, which must be empty or absent; an import never
writes into an existing workspace. --dry-run true plans and counts without writing.

--notion-meta <dir> describes the export's databases with the files scripts/notion/capture.js
downloaded from notion.so (one <collection id>.json each; see scripts/notion/README.md). A database
whose Notion id (the 32 hex characters in its CSV or folder name) matches a capture gets Notion's
exact property types, option colours, descriptions and date and number formats, its formulas, its
relations (across the databases of the import), rollups, sub-items and dependencies, all its views
(filters, sorts, grouping, shown properties, wrap, frozen columns, board order) and its rows' typed
values, so dates keep their year. A row Notion has and the export lacks is created with an empty
body; an inline database becomes a child page with a live embed where its page linked it. Without
--notion-meta the import is unchanged.

Example:
  basa import notion ~/Downloads/export.zip --workspace ~/Notes --dry-run true
  basa import notion ~/Downloads/export --workspace ~/Notes --notion-meta ~/Downloads/notion-capture

Reply: pages, databases, rows, attachments and findings (what was skipped or kept as text).
";

const VAULT_CHECK: &str = "\
basa workspace check --workspace <dir>

Open the workspace read-only and report: pages that cannot be edited (read_only), duplicate or invalid
ids, duplicate block ids, conflict copies. Changes nothing. basa vault check is the same command.

Example:
  basa workspace check --workspace ~/Notes
";

const MCP: &str = "\
basa mcp --workspace <dir> [--writer <name>] [--tools <name,...>]

Start the MCP server (protocol 2025-11-25) on standard input and output. The tools are the same as the
commands: search_pages, read_page, edit_page, ... Each tool's description carries a worked example, and
the server's instructions summarise the agent primer. --writer names this agent in the history and the
app's Inbox (default mcp); run one server per agent. Schema changes (create_database, add_property,
update_property, save_view) need the person's grant for this writer in writers.json in Basa's state directory; without it
those tools are refused with schema_not_granted. No flag or argument of a call grants it.

The server also offers prompts, which a client shows as ready-made requests: weekly_review (what changed
and what is due, read only), triage_inbox (sort the notes under the workspace's Inbox page) and
file_conversation (save a conversation as a source page). Resources: basa://guide is the agent primer and
basa://blocks/schema the rich block schema, also available from `basa blocks --schema`.

Use --tools read_page,edit_page to list and call just those tools directly. Omit --tools for the full
list. This reduces discovery traffic, not permissions: resources, prompts and batch operations are unchanged.

Example (a client's MCP configuration):
  command: basa    args: [\"mcp\", \"--workspace\", \"/path/to/Notes\", \"--writer\", \"claude\"]
";

const SERVE: &str = "\
basa serve init --workspace <dir>
basa serve --workspace <dir> [--listen 127.0.0.1:7420] [--allow-origin <origin>]...
basa serve token add <name> [--agent] [--schema] --workspace <dir>
basa serve token revoke <name> --workspace <dir>
basa serve token list --workspace <dir>
basa serve device remove <name|device id> --workspace <dir>

The hub of sync. `init` makes the workspace a hub: an epoch, a sequence counter and an empty
token file in the state directory, and `git init` in the workspace. The server binds loopback only and speaks
plain HTTP; `tailscale serve --https=8443 http://127.0.0.1:7420` gives it TLS. Every route needs
`Authorization: Bearer <token>`:
  GET /v1/manifest, GET|PUT /v1/blobs/<rev>, POST /v1/push   sync routes (device tokens)
  GET|POST /v1/inbox                                           the Inbox's read state (device tokens)
  POST /v1/call/<tool>                                         one tool's arguments in, the CLI's JSON out
  POST|GET|DELETE /mcp                                        MCP Streamable HTTP (JSON or SSE)
For /mcp, requests with an Origin header are forbidden by default. Repeat --allow-origin to permit
specific origins, such as https://agent.example. Requests without Origin need no allowlist entry.
`token add` prints the token once; the hub keeps its hash. The token's name is the writer of every write
it makes. `--agent` marks a token for the HTTP door and /mcp: it cannot use the sync routes. `--schema` lets the
token's writer change a database's schema (create_database, add_property, update_property, save_view); no token has it
unless the person sets it. `token revoke`
takes effect on the next request. `device remove` revokes the token and deletes the device's receipts. The
hub commits to git after a change settles (5 s); files over 15 MB stay out of git and the commit records
their path and hash.

Example:
  basa serve init --workspace ~/Notes && basa serve token add mac --workspace ~/Notes && basa serve --workspace ~/Notes
";

const SYNC: &str = "\
basa sync --workspace <dir> --hub <url> --token-file <file> [--device <name>] [--release true]
basa sync status|hold|release --workspace <dir>

Run one sync cycle of the workspace with a hub: push what changed here since the last sync, take
what changed there, and print the report as JSON. For a device without the app (a Linux box, a test); the app runs
the same cycle itself. The hub URL must be https:// (a token is never sent over plain HTTP), except
http://127.0.0.1:<port> for a hub on the same machine. It and --device are kept in the workspace's state
directory, so after the first run only --token-file is needed. The token file holds the hub's token
(`basa serve token add <name>`) and must be readable by its owner only (chmod 600).

The report: `pushed` and `adopted` (counts of puts, moves, deletes), `conflicts` (the hub kept both versions; the
copy's name is there), `deferred` (items typed in while the cycle ran: they go next cycle, nothing is lost),
`rejected` (ops the hub refused), `excluded` and `incomplete` (what could not be compared and why), `errors`.
`complete` is true when every item of the hub's state was processed. Exit code 0, or 1 when the cycle
stopped on an error (the next run resumes from what was saved).

A sync hold pauses this device's sync while an agent does a job of many writes: `basa sync hold`
and `basa sync release` take and release it (`basa help sync hold`). While it is held the cycle walks
and sends nothing: the report has `held` (holder, reason, taken_ms, expires_ms, expired), `code` is
`held` and the exit code is 1. An expired hold stays until the person releases it. --release true is
the person's override: it releases any hold, then syncs. `basa sync status` prints the hold (null when
sync is not held), whether this device has a hub, and how many operations wait.

Example:
  basa sync --workspace ~/Notes --hub https://hub.example.com:8443 --token-file ~/.basa-token --device laptop
";

const GUIDE: &str = "\
basa guide

Print the agent primer: how to find, read, edit and create pages, what base_revision is and where it
comes from, what to do after a conflict, block addresses, the shape of ops, the Markdown conventions
Basa understands, writer names and the version history commands.
";

/// `group command <positional> --flag <placeholder> ...` for the catalog and the usage line.
fn usage(spec: &ToolSpec) -> String {
    let mut parts = vec![
        format!("{} {}", spec.command.0, spec.command.1)
            .trim()
            .to_string(),
    ];
    if let Some(name) = spec.signature.positional {
        parts.push(format!("<{name}>"));
    }
    for arg in spec
        .signature
        .args
        .iter()
        .filter(|a| spec.signature.positional != Some(a.name))
    {
        let mut flag = flag_usage(arg);
        let file_text = matches!(arg.kind, Kind::FileText { .. });
        if file_text {
            flag.push_str(&format!(" | --{}-file <path|->", flag_of(arg)));
        }
        parts.push(match (arg.required, arg.kind == Kind::TextList) {
            (_, true) => format!("[{flag}]..."),
            (true, false) if file_text => format!("({flag})"),
            (true, false) => flag,
            (false, false) => format!("[{flag}]"),
        });
    }
    if spec.effect != Effect::Read {
        parts.push("[--writer <name>]".to_string());
    }
    parts.join(" ")
}

fn flag_usage(arg: &ArgSpec) -> String {
    let name = flag_of(arg);
    let placeholder = match arg.kind {
        Kind::ReplyFlag => return format!("--{name}"),
        Kind::Page => "<page>".to_string(),
        Kind::NullablePage => "<page|null>".to_string(),
        Kind::Text => format!("<{}>", arg.name.replace('_', "-")),
        Kind::FileText { label, .. } => format!("<{}>", label.to_ascii_lowercase()),
        Kind::Int { .. } => "<n>".to_string(),
        Kind::Bool => "true|false".to_string(),
        Kind::TextList => "<text>".to_string(),
        Kind::JsonArray(_) | Kind::JsonObject { .. } => "<json|@file|->".to_string(),
        Kind::Revision => "<revision>".to_string(),
        Kind::BaseRevision => "<revision|null>".to_string(),
        Kind::Choice(choices) => {
            let mut placeholder = choices.join("|");
            if let Some(choice) = arg.cli_choice {
                placeholder.push('|');
                placeholder.push_str(choice.name);
            }
            placeholder
        }
    };
    format!("--{name} {placeholder}")
}

/// The full help of one command.
fn command_help(spec: &ToolSpec) -> String {
    let mut out = String::new();
    out.push_str(&format!("basa {}\n\n", usage(spec)));
    out.push_str(&format!("{}\n", spec.title));
    out.push_str(&wrap(&cli_words(spec.description), 0));
    out.push_str("\narguments:\n");
    for arg in spec.signature.args {
        let name = if spec.signature.positional == Some(arg.name) {
            format!("<{}>", arg.name)
        } else {
            flag_usage(arg)
        };
        let requirement = if arg.required { "required" } else { "optional" };
        let mut text = format!("({requirement}) {}", cli_words(arg.description));
        if let Some(default) = arg.default {
            text.push_str(&format!(" Default {}.", default.json()));
        }
        out.push_str(&format!("  {name}\n{}", wrap(&text, 6)));
        if let Kind::FileText { label: what, .. } = arg.kind {
            out.push_str(&format!(
                "  --{}-file <path|->\n      The same {what} read from a file, or from standard input with -.\n",
                flag_of(arg)
            ));
        }
    }
    out.push_str(
        "  --workspace <dir>\n      (required) The workspace: the folder that holds the Markdown files.\n",
    );
    if spec.effect != Effect::Read {
        out.push_str("  --writer <name>\n");
        out.push_str(&wrap(
            "(optional) Who you are in the page history and the app's Inbox: 1 to 32 letters, digits, _ or -. Default cli.",
            6,
        ));
    }
    out.push_str("\nExample:\n");
    out.push_str(&format!("  {}\n", example_command(spec)));
    if spec
        .signature
        .args
        .iter()
        .any(|a| a.kind == Kind::BaseRevision || a.name == "base_revision")
    {
        out.push_str(
            "  (the revision comes from `basa page read`; after your own write, from that write's reply)\n",
        );
    }
    out.push('\n');
    out.push_str(EXIT_CODES);
    out.push_str("\nMore: `basa guide`.\n");
    out
}

/// The descriptions are written for the MCP tools; on the command line a tool is its command and
/// `base_revision` is `--base-revision`.
fn cli_words(text: &str) -> String {
    let mut out = text.replace("base_revision", "--base-revision");
    for spec in TOOLS {
        let command = format!("{} {}", spec.command.0, spec.command.1);
        out = out.replace(spec.signature.name, &format!("`basa {}`", command.trim()));
    }
    out
}

/// The tokens of the example command after `basa`, unquoted: what `args::tool_arguments` receives.
fn example_words(spec: &ToolSpec, example: &Value) -> Vec<String> {
    let mut words = Vec::new();
    let Some(args) = example.as_object() else {
        return words;
    };
    if let Some(name) = spec.signature.positional
        && let Some(value) = args.get(name)
    {
        words.push(text_of(value));
    }
    for arg in spec
        .signature
        .args
        .iter()
        .filter(|a| spec.signature.positional != Some(a.name))
    {
        let Some(value) = args.get(arg.name) else {
            continue;
        };
        let flag = format!("--{}", flag_of(arg));
        match value {
            Value::Bool(true) if arg.kind == Kind::ReplyFlag => words.push(flag),
            Value::Array(items) if arg.kind == Kind::TextList => {
                for item in items {
                    words.push(flag.clone());
                    words.push(text_of(item));
                }
            }
            _ => {
                words.push(flag);
                words.push(text_of(value));
            }
        }
    }
    words
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A shell-ready command for an example: `basa --writer claude page edit <page> ... --workspace ~/Notes`.
fn example_command(spec: &ToolSpec) -> String {
    let mut parts = vec!["basa".to_string()];
    if spec.effect != Effect::Read {
        parts.push("--writer claude".to_string());
    }
    parts.push(
        format!("{} {}", spec.command.0, spec.command.1)
            .trim()
            .to_string(),
    );
    parts.extend(
        example_words(spec, &(spec.example)())
            .iter()
            .map(|w| shell_quote(w)),
    );
    parts.push("--workspace ~/Notes".to_string());
    parts.join(" ")
}

fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-./:@%+=,".contains(&b));
    if plain {
        return word.to_string();
    }
    if word.contains('\n') {
        let escaped = word
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
            .replace('\n', "\\n");
        return format!("$'{escaped}'");
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// `text` broken at word boundaries into lines of at most `WIDTH` characters, each indented.
fn wrap(text: &str, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() + indent > WIDTH {
            out.push_str(&format!("{pad}{line}\n"));
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push_str(&format!("{pad}{line}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::args::{Input, tool_arguments};

    struct NoInput;

    impl Input for NoInput {
        fn read_file(&self, _: &str) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
        fn read_stdin(&self) -> std::io::Result<Vec<u8>> {
            Ok(Vec::new())
        }
    }

    fn words(parts: &[&str]) -> Vec<String> {
        parts.iter().map(std::string::ToString::to_string).collect()
    }

    #[test]
    fn every_example_command_parses_to_the_example_arguments() {
        for spec in TOOLS {
            let example = (spec.example)();
            let parsed = tool_arguments(&spec.signature, &example_words(spec, &example), &NoInput)
                .unwrap_or_else(|f| panic!("{}: {}", spec.signature.name, f.message));
            assert_eq!(parsed, example, "{}", spec.signature.name);
        }
    }

    #[test]
    fn every_table_argument_is_parsed_described_and_listed_in_mcp() {
        use crate::door::table::Signature;
        use crate::mcp::schema::tools_list;
        use serde_json::json;

        let tools = tools_list(|_| true);
        let listed = tools.as_array().unwrap();
        assert_eq!(listed.len(), TOOLS.len());
        for (spec, tool) in TOOLS.iter().zip(listed) {
            let Signature {
                name,
                positional,
                args,
            } = spec.signature;
            assert_eq!(tool["name"], name);
            let schema = &tool["inputSchema"];
            let properties = schema["properties"].as_object().unwrap();
            assert_eq!(properties.len(), args.len(), "{name}");
            let required: Vec<_> = args
                .iter()
                .filter(|arg| arg.required)
                .map(|arg| arg.name)
                .collect();
            assert_eq!(schema["required"], json!(required), "{name}");

            let help = topic(&words(&[spec.command.0, spec.command.1])).unwrap();
            let (_, arguments) = help.split_once("\narguments:\n").unwrap();
            let (arguments, _) = arguments.split_once("\nExample:\n").unwrap();
            for arg in args {
                let context = format!("{name}.{}", arg.name);
                let flag = format!("--{}", flag_of(arg));
                let property = properties
                    .get(arg.name)
                    .unwrap_or_else(|| panic!("{context} missing"));
                let (raw, parsed, schema_type) = match arg.kind {
                    Kind::Page => (
                        "Example.md".to_string(),
                        json!("Example.md"),
                        json!("string"),
                    ),
                    Kind::NullablePage => {
                        ("null".to_string(), Value::Null, json!(["string", "null"]))
                    }
                    Kind::Text | Kind::FileText { .. } => {
                        ("some text".to_string(), json!("some text"), json!("string"))
                    }
                    Kind::Int { min, max } => {
                        assert_eq!(property["minimum"], min, "{context}");
                        let upper = (max < i64::from(i32::MAX)).then_some(max);
                        assert_eq!(property["maximum"], json!(upper), "{context}");
                        (min.to_string(), json!(min), json!("integer"))
                    }
                    Kind::Bool | Kind::ReplyFlag => {
                        ("true".to_string(), json!(true), json!("boolean"))
                    }
                    Kind::TextList => {
                        assert_eq!(property["items"]["type"], "string", "{context}");
                        (
                            "one element".to_string(),
                            json!(["one element"]),
                            json!("array"),
                        )
                    }
                    Kind::JsonArray(_) => {
                        assert_eq!(property["items"]["type"], "object", "{context}");
                        ("[{}]".to_string(), json!([{}]), json!("array"))
                    }
                    Kind::JsonObject { min_properties } => {
                        assert_eq!(
                            property["minProperties"],
                            json!(min_properties),
                            "{context}"
                        );
                        ("{\"key\":0}".to_string(), json!({"key":0}), json!("object"))
                    }
                    Kind::Revision => {
                        let revision = "a".repeat(64);
                        assert_eq!(property["pattern"], "^[0-9a-f]{64}$", "{context}");
                        (revision.clone(), json!(revision), json!("string"))
                    }
                    Kind::BaseRevision => {
                        assert_eq!(property["pattern"], "^[0-9a-f]{64}$", "{context}");
                        ("null".to_string(), Value::Null, json!(["string", "null"]))
                    }
                    Kind::Choice(choices) => {
                        assert_eq!(property["enum"], json!(choices), "{context}");
                        (choices[0].to_string(), json!(choices[0]), json!("string"))
                    }
                };
                if let Kind::FileText { min_length, .. } = arg.kind {
                    assert_eq!(property["minLength"], json!(min_length), "{context}");
                }
                assert_eq!(property["type"], schema_type, "{context}");
                let mut words = vec![flag.clone()];
                if arg.kind != Kind::ReplyFlag {
                    words.push(raw);
                }
                let actual = tool_arguments(&spec.signature, &words, &NoInput)
                    .unwrap_or_else(|failure| panic!("{context}: {}", failure.message));
                assert_eq!(actual, json!({(arg.name): parsed}), "{context}");

                // Positional arguments accept a flag too, but help prints their positional spelling.
                let display = if positional == Some(arg.name) {
                    format!("<{}>", arg.name)
                } else {
                    flag
                };
                assert!(
                    arguments.lines().any(|line| {
                        line.strip_prefix("  ")
                            .and_then(|line| line.split(' ').next())
                            == Some(display.as_str())
                    }),
                    "{context}: {display} missing from help"
                );
            }
        }
    }

    #[test]
    fn a_command_help_has_arguments_an_example_and_exit_codes() {
        let text = topic(&words(&["page", "edit"])).unwrap();
        for needle in [
            "basa page edit <page> --base-revision <revision|null>",
            "arguments:",
            "--ops <json|@file|->",
            "(required)",
            "Example:",
            "basa --writer claude page edit Projects/Plan.md --base-revision 722d8895",
            "Exit codes:",
            "--workspace <dir>",
            "--writer <name>",
        ] {
            assert!(text.contains(needle), "{needle:?} missing from:\n{text}");
        }
    }

    #[test]
    fn the_tags_command_documents_its_modes_and_the_revision() {
        let text = topic(&words(&["page", "tags"])).unwrap();
        for needle in [
            "basa page tags <page> --base-revision <revision> --mode add|remove|set",
            "--tag <text>",
            "basa --writer claude page tags Projects/Plan.md --base-revision",
        ] {
            assert!(text.contains(needle), "{needle:?} missing from:\n{text}");
        }
        assert!(group_help("page").contains("page tags"));
    }

    #[test]
    fn every_command_of_the_table_has_help() {
        for spec in TOOLS {
            let text = topic(&words(&[spec.command.0, spec.command.1])).unwrap();
            assert!(text.contains("Example:"), "{}", spec.signature.name);
            assert!(
                text.contains(&format!("basa {}", spec.command.0)),
                "{}",
                spec.signature.name
            );
        }
        for pair in [
            &["import", "notion"][..],
            &["vault", "check"][..],
            &["mcp"][..],
            &["serve"][..],
            &["sync"][..],
            &["guide"][..],
            &["page"][..],
            &["db"][..],
            &["file"][..],
        ] {
            assert!(topic(&words(pair)).is_ok(), "{pair:?}");
        }
        assert!(topic(&words(&["page", "nope"])).is_err());
    }

    #[test]
    fn overview_fits_a_standard_terminal_and_links_to_the_full_catalog() {
        let overview = overview();
        assert!(overview.lines().count() <= 24);
        assert!(overview.lines().all(|line| line.len() <= 80));
        assert!(overview.contains("basa help all"));
        assert!(overview.contains("basa guide"));
        let text = topic(&words(&["all"])).unwrap();
        for spec in TOOLS {
            assert!(
                text.contains(
                    &format!("  {} {}", spec.command.0, spec.command.1)
                        .trim_end()
                        .to_string()
                ),
                "{}",
                spec.signature.name
            );
        }
        for needle in [
            "page history",
            "page diff",
            "page restore",
            "basa guide",
            "basa help <group> <command>",
        ] {
            assert!(text.contains(needle), "{needle}");
        }
    }

    #[test]
    fn examples_are_quoted_for_a_shell() {
        assert_eq!(shell_quote("Projects/Plan.md"), "Projects/Plan.md");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("a\nb"), "$'a\\nb'");
        assert_eq!(shell_quote("[{\"op\":1}]"), "'[{\"op\":1}]'");
    }
}
