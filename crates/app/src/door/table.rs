//! Tool identities, signatures, handlers and documentation shared by the CLI and MCP.

use super::Door;
use super::output;
use super::replies::read_result;
use basa_core::model::COLORS;
use basa_sync::hold;
use basa_vault::retrieval::call;
use serde_json::{Map, Value, json};

/// The type of one argument, used by validation, CLI parsing and JSON Schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A page reference: a workspace-relative `.md` path or a page id (section 3.1).
    Page,
    /// A page reference, or `null` for none (the top level). On the command line `null` is the word `null`.
    NullablePage,
    Text,
    /// Text that can also be supplied with the CLI's corresponding `-file` flag.
    FileText {
        label: &'static str,
        min_length: Option<usize>,
    },
    Int {
        min: i64,
        max: i64,
    },
    Bool,
    /// A bare CLI switch or MCP boolean, not an HTTP or batch operation argument.
    ReplyFlag,
    /// An array of strings; the CLI repeats the flag.
    TextList,
    JsonArray(ArrayItems),
    JsonObject {
        min_properties: Option<usize>,
    },
    /// 64 lowercase hex characters.
    Revision,
    /// A revision, or `null` (a write that creates a folder-only page's file).
    BaseRevision,
    Choice(&'static [&'static str]),
}

/// Shape of a JSON-array argument's items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayItems {
    BlockOp,
    Filter,
    Sort,
    Aggregate,
    NewOption,
    OptionEdit,
    BatchCall,
    Class,
    ReadPart,
    /// An entry of `create_database`'s properties.
    Property,
    /// An entry of `create_database`'s views.
    View,
}

#[derive(Debug, Clone, Copy)]
pub enum DefaultValue {
    Text(&'static str),
    Int(i64),
    Bool(bool),
}

impl DefaultValue {
    pub fn json(self) -> Value {
        match self {
            Self::Text(value) => Value::from(value),
            Self::Int(value) => Value::from(value),
            Self::Bool(value) => Value::from(value),
        }
    }
}

pub type Handler = fn(&mut Door, &Map<String, Value>) -> Value;

/// A CLI-only choice mapped to a valid tool value before validation.
#[derive(Debug, Clone, Copy)]
pub struct CliChoice {
    pub name: &'static str,
    pub replacement: &'static str,
    pub call: Handler,
}

#[derive(Debug, Clone, Copy)]
pub struct ArgSpec {
    /// The tool argument, `snake_case`.
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    /// The CLI flag when it is not the kebab-case of `name` (`tags` is `--tag`).
    pub flag: Option<&'static str>,
    pub description: &'static str,
    pub schema_description: Option<&'static str>,
    pub default: Option<DefaultValue>,
    pub cli_choice: Option<CliChoice>,
}

/// The arguments of a tool, also used by CLI-only commands such as `import notion`.
#[derive(Debug, Clone, Copy)]
pub struct Signature {
    pub name: &'static str,
    /// The argument taken as the command's first positional.
    pub positional: Option<&'static str>,
    pub args: &'static [ArgSpec],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Read,
    Write,
    Destructive,
}

/// The array and columns to present in a human-readable CLI reply.
#[derive(Debug, Clone, Copy)]
pub struct CliTable {
    pub rows: &'static str,
    pub columns: &'static [&'static str],
}

impl CliTable {
    pub const fn new(rows: &'static str, columns: &'static [&'static str]) -> Self {
        Self { rows, columns }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub signature: Signature,
    /// `(group, command)` on the command line; the command is empty for `search`, `tags`, `graph`.
    pub command: (&'static str, &'static str),
    pub title: &'static str,
    pub description: &'static str,
    /// Construct a worked example only when help or `tools/list` needs it.
    pub example: fn() -> Value,
    /// Construct the tool-specific reply shape; argument refusals are shared by all tools.
    reply: fn() -> Value,
    pub effect: Effect,
    pub cli_table: Option<CliTable>,
    /// Run the tool with already validated arguments.
    pub call: Handler,
}

impl ToolSpec {
    pub fn output_schema(&self) -> Value {
        output::with_refusal((self.reply)())
    }
}

pub const fn arg(
    name: &'static str,
    kind: Kind,
    required: bool,
    description: &'static str,
) -> ArgSpec {
    ArgSpec {
        name,
        kind,
        required,
        description,
        flag: None,
        schema_description: None,
        default: None,
        cli_choice: None,
    }
}

impl ArgSpec {
    const fn with_flag(mut self, flag: &'static str) -> Self {
        self.flag = Some(flag);
        self
    }

    const fn with_default(mut self, default: DefaultValue) -> Self {
        self.default = Some(default);
        self
    }

    const fn with_schema_description(mut self, description: &'static str) -> Self {
        self.schema_description = Some(description);
        self
    }

    const fn with_cli_choice(mut self, choice: CliChoice) -> Self {
        self.cli_choice = Some(choice);
        self
    }
}

const MARKDOWN: Kind = Kind::FileText {
    label: "Markdown",
    min_length: None,
};
const OBJECT: Kind = Kind::JsonObject {
    min_properties: None,
};
const READ_FORMAT_DEFAULT: &str = "markdown";
pub(super) const PAGE_LIMIT_DEFAULT: i64 = 200;
pub(super) const SEARCH_LIMIT_DEFAULT: i64 = 20;
pub(super) const ROW_LIMIT_DEFAULT: i64 = 50;
pub(super) const OFFSET_DEFAULT: i64 = 0;
pub(super) const GRAPH_DEPTH_DEFAULT: i64 = 1;
pub(super) const GRAPH_TAGS_DEFAULT: bool = false;
pub(super) const GRAPH_HIERARCHY_DEFAULT: bool = false;
pub(super) const GRAPH_ORPHANS_DEFAULT: bool = true;
pub(super) const CONFLICT_DEFAULT: &str = "copy";

const TASK_LIST: ArgSpec = arg(
    "list",
    Kind::Text,
    false,
    "The list the task is on, by name (letter case ignored); a name that is not one of the lists yet makes it. An empty string takes the task off its list. At most 200 characters.",
);
const TASK_PRIORITY: ArgSpec = arg(
    "priority",
    Kind::Choice(&basa_vault::personal::PRIORITIES),
    false,
    "How urgent the task is.",
);
const TASK_TAGS: ArgSpec = arg(
    "tags",
    Kind::TextList,
    false,
    "Tags without the #, each one word with no spaces or commas, at most 50. They replace the task's tags.",
)
.with_flag("tag");
const TASK_REMIND: ArgSpec = arg(
    "remind",
    Kind::Text,
    false,
    "When to remind the person, local time as YYYY-MM-DD HH:MM.",
);
const TASK_REPEAT: ArgSpec = arg(
    "repeat",
    Kind::Choice(&["none", "daily", "weekly", "monthly", "yearly"]),
    false,
    "How often the task comes back once it is completed.",
);
const PAGE: ArgSpec = arg(
    "page",
    Kind::Page,
    true,
    "A page: its id, or its workspace-relative path ending in .md (for example Projects/Plan.md). Not a title; find the id or path with search_pages.",
);
const DATABASE: ArgSpec = arg(
    "database",
    Kind::Page,
    true,
    "A database page: its id, its workspace-relative path ending in .md, or its unique exact title.",
);
const IDEMPOTENCY_KEY: ArgSpec = arg(
    "idempotency_key",
    Kind::Text,
    false,
    "A name for this write, up to 200 characters, so that a retry writes nothing twice: for filing a conversation use <app>:<conversation id>:<turn index>. The same key with the same arguments returns the first reply with replayed true and changes nothing; the same key with other arguments is rejected (invalid, idempotency_mismatch). base_revision and resolves do not count as arguments here, so a retry that read the page again is still a repeat. A call that changed a file is remembered, a conflict that wrote a conflict copy included, and so is one that landed without changing a file; a refusal that wrote nothing is not, so a corrected retry runs. Entries are kept 7 days.",
);
const RESOLVES: ArgSpec = arg(
    "resolves",
    Kind::TextList,
    false,
    "File names of this page's conflict copies (conflict.file of a conflict reply, or conflict_copies of read_page), for example \"Plan (conflict claude 2026-11-12 093015).md\". They are deleted when this write ends applied or merged; pass them when you redo a conflicted edit.",
);
const ON_CONFLICT: ArgSpec = arg("on_conflict", Kind::Choice(&[CONFLICT_DEFAULT, "reject"]), false, "What happens when your change overlaps a newer edit of the page. copy (the default) keeps your version beside the page as a conflict copy and replies conflict; reject writes nothing and replies rejected with code conflict. Pass reject when no person is watching your work (a scheduled or bulk job): read the page again and decide again instead of leaving copies behind.").with_default(DefaultValue::Text(CONFLICT_DEFAULT));
const ITEMS: ArgSpec = arg(
    "limit",
    Kind::Int {
        min: 1,
        max: call::ITEMS_MAX as i64,
    },
    false,
    "Most items in one reply.",
)
.with_default(DefaultValue::Int(call::ITEMS_DEFAULT as i64));
const CURSOR: ArgSpec = arg(
    "cursor",
    Kind::Text,
    false,
    "next_cursor of the last reply, with the same arguments.",
);
const MAX_TOKENS: ArgSpec = arg(
    "max_tokens",
    Kind::Int {
        min: 1,
        max: 25_000,
    },
    false,
    "Approximate size of the reply; 4000 when neither limit is given.",
);
const MAX_BYTES: ArgSpec = arg(
    "max_bytes",
    Kind::Int {
        min: 1,
        max: 75_000,
    },
    false,
    "Hard limit of the reply as compact JSON.",
);
const OFFSET: ArgSpec = arg(
    "offset",
    Kind::Int {
        min: 0,
        max: i32::MAX as i64,
    },
    false,
    "Entries to skip.",
)
.with_default(DefaultValue::Int(OFFSET_DEFAULT));
const BASE_REVISION: ArgSpec = arg(
    "base_revision",
    Kind::Revision,
    true,
    "The revision you got from read_page, or from your last successful write to this page: 64 lowercase hex characters. It names the version your edit is based on; if the page has moved on, Basa merges or reports a conflict.",
);
const NULLABLE_BASE_REVISION: ArgSpec = ArgSpec { kind: Kind::BaseRevision, ..BASE_REVISION }
    .with_schema_description("The revision you got from read_page, or from your last successful write to this page: 64 lowercase hex characters. null only for a folder-only page (path null), whose file does not exist yet.");
const STRUCTURE_BASE_REVISION: ArgSpec = ArgSpec {
    description: "The revision you got from read_page, or from your last successful write to this page: 64 lowercase hex characters. A move or a rename cannot merge: if the page's file is at another revision nothing is changed and the reply is a conflict.",
    ..BASE_REVISION
};

const SCHEMA_DATABASE: ArgSpec = arg(
    "database",
    Kind::Page,
    true,
    "The database page: its id or its path ending in .md. Not a title; find it with search_pages.",
);
const NUMBER_FORMAT: ArgSpec = arg(
    "number_format",
    Kind::Choice(&["number", "commas", "percent", "currency"]),
    false,
    "A number property only: how the app shows the number. The stored value is the plain number.",
);
const CURRENCY: ArgSpec = arg(
    "currency",
    Kind::Text,
    false,
    "A number property only: the ISO 4217 code of a currency format, for example USD.",
);
const DECIMALS: ArgSpec = arg(
    "decimals",
    Kind::Int { min: 0, max: 6 },
    false,
    "A number property only: digits after the decimal point the app shows, 0 to 6.",
);
const DATE_FORMAT: ArgSpec = arg(
    "date_format",
    Kind::Text,
    false,
    "A date property only: the display pattern the app uses, for example YYYY-MM-DD. An empty string clears it.",
);
const PROPERTY_DESCRIPTION: ArgSpec = arg(
    "description",
    Kind::Text,
    false,
    "The tooltip on the property's column header, up to 2000 characters. An empty string clears it.",
);

const NEW_PROPERTY_NAME: ArgSpec = arg(
    "name",
    Kind::Text,
    true,
    "The new property's name, 1 to 200 characters. It must not be taken by another property of the database (letter case ignored) or be a key Basa manages (id, order, title, tags ...): call an ID column something like Item ID.",
);
const NEW_PROPERTY_TYPE: ArgSpec = arg(
    "type",
    Kind::Choice(super::schema::NEW_PROPERTY_TYPES),
    true,
    "text, number, select, multiSelect, date, checkbox, url, id, relation, subItems or dependencies. id numbers every row (see prefix). relation links rows to rows of target. subItems and dependencies make the database's own pair of self relations: name is the link a row holds (for example Parent item, or Blocked by) and reverse the other side (Sub-items or Blocking when left out). Formula, rollup, button, created and edited properties are set up in the app.",
);
const NEW_OPTIONS: ArgSpec = arg(
    "options",
    Kind::JsonArray(ArrayItems::NewOption),
    false,
    "select and multiSelect only: the options, for example [{\"name\":\"High\",\"color\":\"red\"},{\"name\":\"Low\"}]. A colour left out takes the next one of the palette.",
);
const ID_PREFIX: ArgSpec = arg(
    "prefix",
    Kind::Text,
    false,
    "An id property only: what comes before each row's number, up to 32 characters, so BUG gives BUG-1, BUG-2. Left out or empty, rows are numbered 1, 2.",
);
const RELATION_TARGET: ArgSpec = arg(
    "target",
    Kind::Page,
    false,
    "A relation only: the database whose rows it links to, by id or path. This database when left out.",
);
const RELATION_REVERSE: ArgSpec = arg(
    "reverse",
    Kind::Text,
    false,
    "A relation, subItems or dependencies only: the name of the property added to the target database that shows the links back. A relation without it is one-way.",
);
const RELATION_LIMIT: ArgSpec = arg(
    "limit",
    Kind::Int { min: 1, max: 500 },
    false,
    "A relation only: the most rows one row may link to; no limit when left out.",
);
const VIEW_TYPE: ArgSpec = arg(
    "type",
    Kind::Choice(&[
        "table", "board", "calendar", "list", "gallery", "chart", "timeline",
    ]),
    false,
    "The view's layout. A replaced view keeps its type when left out; a new view is a table.",
);
const VIEW_FILTER: ArgSpec = arg(
    "filter",
    Kind::JsonArray(ArrayItems::Filter),
    false,
    "Conditions, all of which must match, as in list_rows, for example [{\"property\":\"Status\",\"op\":\"is\",\"value\":\"Applied\"}].",
);
const VIEW_SORT: ArgSpec = arg(
    "sort",
    Kind::JsonArray(ArrayItems::Sort),
    false,
    "Sort keys, in order, as in list_rows.",
);
const VIEW_GROUP_BY: ArgSpec = arg(
    "group_by",
    Kind::Text,
    false,
    "A select, multiSelect or checkbox property name to group by (a board's columns).",
);
const VIEW_SUB_GROUP: ArgSpec = arg(
    "sub_group",
    Kind::Text,
    false,
    "A select, multiSelect or checkbox property name that splits the groups into lanes (a board's sub-groups); needs group_by. An empty string removes it; left out, a replaced view keeps its own while it is still grouped.",
);
const VIEW_DATE_PROPERTY: ArgSpec = arg(
    "date_property",
    Kind::Text,
    false,
    "A date property name: what a calendar or timeline places rows by.",
);
const VIEW_FILTER_MODE: ArgSpec = arg(
    "filter_mode",
    Kind::Choice(&["and", "or"]),
    false,
    "and (all filters match) or or (any does); and when left out.",
);
const VIEW_VISIBLE: ArgSpec = arg(
    "visible",
    Kind::TextList,
    false,
    "The shown property names, in order; the title is always shown. The CLI repeats the flag. Not with hidden.",
);
const VIEW_HIDDEN: ArgSpec = arg(
    "hidden",
    Kind::TextList,
    false,
    "Property names to hide; the rest are shown. The CLI repeats the flag. Not with visible.",
);

/// One entry of `create_database`'s properties: what `add_property` takes of a property.
pub(super) const PROPERTY_ENTRY: Signature = Signature {
    name: "a properties entry",
    positional: None,
    args: &[
        NEW_PROPERTY_NAME,
        NEW_PROPERTY_TYPE,
        NEW_OPTIONS,
        NUMBER_FORMAT,
        CURRENCY,
        DECIMALS,
        DATE_FORMAT,
        PROPERTY_DESCRIPTION,
        ID_PREFIX,
        RELATION_TARGET,
        RELATION_REVERSE,
        RELATION_LIMIT,
    ],
};
/// One entry of `create_database`'s views: what `save_view` takes of a view.
pub(super) const VIEW_ENTRY: Signature = Signature {
    name: "a views entry",
    positional: None,
    args: &[
        arg(
            "name",
            Kind::Text,
            true,
            "The view's name, 1 to 200 characters; unique in the database.",
        ),
        VIEW_TYPE,
        VIEW_FILTER,
        VIEW_SORT,
        VIEW_GROUP_BY,
        VIEW_SUB_GROUP,
        VIEW_DATE_PROPERTY,
        VIEW_FILTER_MODE,
        VIEW_VISIBLE,
        VIEW_HIDDEN,
    ],
};

/// The revision of `Projects/Plan.md` in `spec/AGENT-API.md` section 2.3, used in the examples.
const EXAMPLE_REVISION: &str = "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9";
/// An older revision of the same page, as `page_history` would list it.
const EXAMPLE_OLDER_REVISION: &str =
    "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58";

/// The tools in agent API section order, starting with the original page, search and database tools.
pub const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        signature: Signature {
            name: "list_pages",
            positional: None,
            args: &[
                arg("parent", Kind::Page, false, "A page: its id, or its path in the workspace ending in .md. With show meetings, only meetings under it; not with trash or favorites."),
                arg("show", Kind::Choice(&["children", "meetings", "trash", "favorites"]), false, "Which pages to list: the child pages (the default), every meeting, the trash or the person's Favorites.").with_default(DefaultValue::Text("children")),
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Page size.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
                OFFSET,
            ],
        },
        command: ("page", "list"),
        title: "List pages, meetings, the trash or Favorites",
        description: "List pages. show \"children\" (default): the child pages of parent, or the pages at the top of \
the workspace when no parent is given, in sibling order. show \"meetings\": every recorded meeting, newest first, with \
started (local time), length, actions and open_actions; read one with read_page (its note, then the Transcript \
toggle), put it somewhere with move_page, delete it with trash_page. show \"trash\": what untrash_page can put back, \
newest first, with trashed_at. show \"favorites\": the person's Favorites in their order. Each entry has id, path, \
title, tags and subpage_count, plus folder or favorite true for a workspace folder or a favorite; pass an id or path \
to the other tools to name the page. A list carries no revision: call read_page before you write.",
        example: || json!({ "parent": "Projects/Plan.md", "limit": 20 }),
        effect: Effect::Read,
        reply: output::list_pages,
        cli_table: Some(CliTable::new("pages", &["title", "path", "kind", "tags"])),
        call: |door, args| read_result(door.list_pages(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "read_page",
            positional: Some("page"),
            args: &[
                arg("page", Kind::Page, true, "A page: its id, or its workspace-relative path ending in .md (for example Projects/Plan.md), or the path of a conflict copy. Not a title; find the id or path with search_pages."),
                arg("format", Kind::Choice(&[READ_FORMAT_DEFAULT, "blocks"]), false, "markdown returns content (the body text); blocks returns blocks, each with its address and block_id, to use as an edit target. The command line also accepts tree.").with_default(DefaultValue::Text(READ_FORMAT_DEFAULT)).with_cli_choice(CliChoice {
            name: "tree", replacement: READ_FORMAT_DEFAULT, call: Door::cli_read_tree,
        }),
                arg("revision", Kind::Revision, false, "Read this stored version instead of the current file: a revision from page_history, or one an earlier read or write handed out."),
                arg("compact", Kind::ReplyFlag, false, "Return only content and revision for current, editable Markdown without conflict copies. Other reads keep the full reply.").with_default(DefaultValue::Bool(false)),
            ],
        },
        command: ("page", "read"),
        title: "Read a page",
        description: "Read a page. The reply's revision is what you pass as base_revision when you write to \
this page; read again after any conflict. format \"markdown\" (default) returns the body as content; \
format \"blocks\" returns each top-level block with its address, block_id and markdown, and an address is \
what edit_page takes as target. Also returns tags, properties (a database row's values), parent, \
read_only (null when Basa can edit the page) and conflict_copies. revision reads an older stored version \
instead, including one listed by page_history. The path of a conflict copy can be read too.",
        example: || json!({ "page": "Projects/Plan.md", "format": "blocks" }),
        effect: Effect::Read,
        reply: output::read_page,
        cli_table: None,
        call: |door, args| read_result(door.read_page(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "search_pages",
            positional: Some("query"),
            args: &[
                arg("query", Kind::Text, true, "The search query, for example: weekly review #project"),
                arg("limit", Kind::Int { min: 1, max: 50 }, false, "Most results.").with_default(DefaultValue::Int(SEARCH_LIMIT_DEFAULT)),
                arg("tag", Kind::Text, false, "Only pages tagged with this tag or a subtag, e.g. project matches project/notes."),
                arg("parent", Kind::Page, false, "Only this page and its descendants; use its id or path, e.g. Projects.md."),
                arg("database", Kind::Page, false, "Only the rows of this database; use its id or path, e.g. Projects/Reviews.md."),
                arg("modified_after", Kind::Text, false, "Only pages modified after this UTC date (YYYY-MM-DD), e.g. 2026-11-11 starts at midnight on November 12."),
                arg("modified_before", Kind::Text, false, "Only pages modified before midnight UTC on this date (YYYY-MM-DD), e.g. 2026-11-13 ends before November 13."),
                arg("meetings", Kind::Bool, false, "true searches meetings only: their titles, notes and transcripts.").with_default(DefaultValue::Bool(false)),
            ],
        },
        command: ("search", ""),
        title: "Search pages",
        description: "Search titles and text: all words must match, \"phrases\", -word excludes, #tag filters. \
Titles also match Korean initial consonants (ㅎㄷ finds 현대) and word-start abbreviations (jobapp finds \
Job Applications). This is how to find a page's id or path from its title: each result has id, path, \
title, modification time and snippets. A body hit includes the best matching block's edit_page address. \
Meeting transcripts are searched like any text; meetings true leaves every other page out.",
        example: || json!({ "query": "weekly review", "tag": "project", "parent": "Projects.md", "database": "Projects/Reviews.md", "modified_after": "2026-11-11", "modified_before": "2026-11-13", "limit": 10 }),
        effect: Effect::Read,
        reply: output::search_pages,
        cli_table: Some(CliTable::new("results", &["title", "path", "score", "best_block.snippet"])),
        call: |door, args| read_result(door.search_pages(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "create_page",
            positional: None,
            args: &[
                arg("title", Kind::Text, true, "Page title, 1 to 500 characters. It becomes the file name; do not repeat it as a heading in content."),
                arg("content", MARKDOWN, false, "Markdown body, written as supplied. Tasks are \"- [ ] text\", a due date is \"📅 YYYY-MM-DD\" inside the task and \"📅 YYYY-MM-DD HH:MM\" adds a reminder at that local time, \"+ [ ] text\" is a checklist item that is not a task, tags are #tag, links are [[Page Title]], callouts are \"> [!note] Title\"."),
                arg("parent", Kind::Page, false, "A page: its id, or its workspace-relative path ending in .md."),
                arg("tags", Kind::TextList, false, "Tags for the frontmatter, without the #.").with_flag("tag"),
                arg("properties", OBJECT, false, "Row values by property name, for example {\"Status\":\"Applied\"}; only when parent is a database."),
                arg("kind", Kind::Choice(&["page", "database"]), false, "database makes an empty database with a table view; fill it with add_property, save_view and create_row. It needs the person's grant of schema changes, and it cannot be a row of another database.").with_default(DefaultValue::Text("page")),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "create"),
        title: "Create a page",
        description: "Create a page and return its id, path and revision. Never replaces a file; a name already \
taken gets a numeric suffix. title is the page's name, so do not repeat it as a # heading in content. \
Give parent to create a subpage, or a database page to create a row (properties then sets its values, except computed ones, which are refused). \
content is Markdown: tasks \"- [ ] text 📅 2026-12-01 #tag\" (add a time, \"📅 2026-12-01 09:00\", for a reminder), checklist items \"+ [ ] text\" (not tasks), links [[Page Title]], callouts \"> [!note] \
Title\", pipe tables; tags go to the page's frontmatter. kind \"database\" makes a database instead (schema grant \
needed). The reply is an outcome (applied, conflict or rejected) like edit_page's.",
        example: || json!({
                "title": "Meeting notes",
                "content": "## Agenda\n\n- [ ] Review the budget 📅 2026-12-01 #finance",
                "tags": ["meeting"],
                "parent": "Projects/Plan.md"
            }),
        effect: Effect::Write,
        reply: output::block_write,
        cli_table: None,
        call: Door::create_page,
    },
    ToolSpec {
        signature: Signature {
            name: "edit_page",
            positional: Some("page"),
            args: &[
                PAGE,
                NULLABLE_BASE_REVISION,
                arg("ops", Kind::JsonArray(ArrayItems::BlockOp), false, "Array of block operations, all resolved against base_revision, for example [{\"op\":\"replace\",\"target\":{\"block_id\":\"a1b2\"},\"markdown\":\"New text\"}]. op: replace | insert_before | insert_after | delete | append | assign_id. target: a block address copied from read_page with format \"blocks\". markdown: required except for delete and assign_id."),
                arg("content", MARKDOWN, false, "Markdown that replaces the whole body (everything after the frontmatter); give ops or content, not both."),
                RESOLVES,
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
                arg("compact", Kind::ReplyFlag, false, "Return only outcome, revision and noop for a clean applied whole-body edit. Block edits, merges, conflicts, warnings, replays and errors keep the full reply.").with_default(DefaultValue::Bool(false)),
            ],
        },
        command: ("page", "edit"),
        title: "Edit a page",
        description: "Change a page you have read, by block operations (ops) or by replacing the whole body \
(content). Pass base_revision: the revision from read_page, or from your last write to this page. Each \
op is {op, target, markdown}; op is replace, insert_before, insert_after, delete (no markdown), append \
(target optional) or assign_id (no markdown). To edit one block, read with format \"blocks\" and copy that \
block's address into target. All targets resolve against base_revision and the call is all or nothing. \
Reply outcome: applied or merged = your change is in the file, and the reply's revision is your next \
base_revision; conflict = nothing was written, your version is in conflict.file: read the page again, \
redo the edit with the new revision and pass that file name in resolves; rejected = see code, message \
and hint.",
        example: || json!({
                "page": "Projects/Plan.md",
                "base_revision": EXAMPLE_REVISION,
                "ops": [{
                    "op": "replace",
                    "target": { "heading_path": ["Plan", "Week 2"], "index": 0 },
                    "markdown": "Ship the CLI and the MCP server."
                }]
            }),
        effect: Effect::Destructive,
        reply: output::edit_page,
        cli_table: None,
        call: |door, args| door.edit_page(args, false),
    },
    ToolSpec {
        signature: Signature {
            name: "append_to_page",
            positional: Some("page"),
            args: &[
                PAGE,
                BASE_REVISION,
                arg("content", Kind::FileText { label: "Markdown", min_length: Some(1) }, true, "Non-empty Markdown to add after the last block, for example \"- [ ] Call back 📅 2026-12-01 #job\"."),
                RESOLVES,
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "append"),
        title: "Append to a page",
        description: "Append Markdown after the last block of a page, against the revision you read. The safest \
edit: two writers who both append both survive. base_revision is the revision from read_page or from your \
last write to this page. The reply is an outcome as for edit_page: applied or merged (revision is your \
next base_revision), conflict, or rejected.",
        example: || json!({
                "page": "Projects/Plan.md",
                "base_revision": EXAMPLE_REVISION,
                "content": "- [ ] Send the invoice 📅 2026-12-01 #finance"
            }),
        effect: Effect::Write,
        reply: output::block_write,
        cli_table: None,
        call: |door, args| door.edit_page(args, true),
    },
    ToolSpec {
        signature: Signature {
            name: "trash_page",
            positional: Some("page"),
            args: &[
                PAGE,
                BASE_REVISION,
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "trash"),
        title: "Trash a page",
        description: "Move a page and its subpages to .trash/ if its file is still at base_revision (the \
revision from read_page). untrash_page puts it back; no tool deletes a page for good.",
        example: || json!({ "page": "Projects/Old plan.md", "base_revision": EXAMPLE_REVISION }),
        effect: Effect::Destructive,
        reply: output::trash_page,
        cli_table: None,
        call: Door::trash_page,
    },
    ToolSpec {
        signature: Signature {
            name: "todays_note",
            positional: None,
            args: &[
                arg("date", Kind::Text, false, "YYYY-MM-DD; default today in local time."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "today"),
        title: "Open today's note",
        description: "Open the daily note for a day, creating the journal and the note if they do not exist. \
The reply is a read: use its revision as base_revision for append_to_page or edit_page.",
        example: || json!({ "date": "2026-12-01" }),
        effect: Effect::Write,
        reply: output::todays_note,
        cli_table: None,
        call: |door, args| read_result(door.todays_note(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "list_tags",
            positional: None,
            args: &[],
        },
        command: ("tags", ""),
        title: "List tags",
        description: "List every tag with the number of pages that carry it. A page carries a tag written in \
its frontmatter or as #tag in its text. search_pages \"#tag\" finds the pages.",
        example: || json!({}),
        effect: Effect::Read,
        reply: output::list_tags,
        cli_table: Some(CliTable::new("tags", &["tag", "count"])),
        call: |door, _| door.list_tags(),
    },
    ToolSpec {
        signature: Signature {
            name: "get_graph",
            positional: None,
            args: &[
                arg("tags", Kind::Bool, false, "Add tag nodes and links.").with_default(DefaultValue::Bool(GRAPH_TAGS_DEFAULT)),
                arg("hierarchy", Kind::Bool, false, "Add parent to child links.").with_default(DefaultValue::Bool(GRAPH_HIERARCHY_DEFAULT)),
                arg("orphans", Kind::Bool, false, "With false, drop nodes of degree 0.").with_default(DefaultValue::Bool(GRAPH_ORPHANS_DEFAULT)),
                arg("focus", Kind::Page, false, "A page: its id, or its workspace-relative path ending in .md."),
                arg("depth", Kind::Int { min: 1, max: 5 }, false, "Links to follow from focus; only with focus.").with_default(DefaultValue::Int(GRAPH_DEPTH_DEFAULT)),
            ],
        },
        command: ("graph", ""),
        title: "Get the link graph",
        description: "Nodes and links between pages, optionally with tags and hierarchy, optionally around one \
page (focus, with depth). A link is a [[Page Title]] in the text.",
        example: || json!({ "focus": "Projects/Plan.md", "depth": 2 }),
        effect: Effect::Read,
        reply: output::get_graph,
        cli_table: None,
        call: |door, args| read_result(door.get_graph(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "list_rows",
            positional: Some("database"),
            args: &[
                DATABASE,
                arg("view", Kind::Text, false, "A saved view's id or name; its filters and sorts apply first."),
                arg("filter", Kind::JsonArray(ArrayItems::Filter), false, "Array of conditions, all must match, for example [{\"property\":\"Status\",\"op\":\"is\",\"value\":\"Applied\"}]. op: contains | notContains | is | isNot | empty | notEmpty | gt | lt | checked | unchecked."),
                arg("sort", Kind::JsonArray(ArrayItems::Sort), false, "Sort keys, in order, for example [{\"property\":\"Date Found\",\"dir\":\"desc\"}]."),
                arg("limit", Kind::Int { min: 1, max: 200 }, false, "Page size.").with_default(DefaultValue::Int(ROW_LIMIT_DEFAULT)),
                OFFSET,
                arg("group_by", Kind::Text, false, "Group by a select, multi-select or checkbox property, e.g. Status. Group counts are before paging."),
                arg("aggregate", Kind::JsonArray(ArrayItems::Aggregate), false, "Array of table calculations, e.g. [{\"property\":\"Fit Score\",\"fn\":\"avg\"}]. fn: count | count_values | sum | min | max | avg | earliest | latest. Calculations cover all filtered rows, also per group when grouping."),
            ],
        },
        command: ("db", "rows"),
        title: "List database rows",
        description: "List the rows of a database page (kind database) with the database's property schema \
(name, type, options, and the settings of a number format, button, relation or rollup) and each row's values, \
filtered and sorted. Formula, rollup, reverse-relation, created and edited cells are filled in; a property \
marked computed cannot be set. Groups link to the current page of rows by id; group counts and calculations \
cover all matching rows before paging. A row is a page: read it with read_page before update_row, because \
rows carry no revision here.",
        example: || json!({
                "database": "Opportunities.md",
                "view": "By status",
                "group_by": "Status",
                "aggregate": [{ "property": "Fit Score", "fn": "avg" }],
                "limit": 20
            }),
        effect: Effect::Read,
        reply: output::list_rows,
        cli_table: Some(CliTable::new("rows", &["title", "path", "values"])),
        call: |door, args| read_result(door.list_rows(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "update_row",
            positional: Some("row"),
            args: &[
                arg("row", Kind::Page, true, "A page that is a direct child of a database: its id or its path ending in .md."),
                BASE_REVISION,
                arg("properties", Kind::JsonObject { min_properties: Some(1) }, true, "Property name to new value, for example {\"Status\":\"Interview\"}; null clears a value. At least one entry."),
                RESOLVES,
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "update-row"),
        title: "Update a database row",
        description: "Set property values of a database row (a direct child of a database); null clears a \
value. base_revision is the row's revision from read_page. Value by property type: text and url a \
string; number a number; checkbox true or false; date \"YYYY-MM-DD\"; select one option name; multiSelect \
an array of option names; relation an array like [\"[[Acme]]\"]. A computed property (formula, rollup, button, created, edited, or the other \
side of a relation) is rejected as computed_property; the hint says which property to set instead. An unknown \
property or option is rejected and the reply lists the valid ones: the database schema is never changed.",
        example: || json!({
                "row": "Pipeline/Acme.md",
                "base_revision": EXAMPLE_REVISION,
                "properties": { "Status": "Interview", "Due": "2026-12-01" }
            }),
        effect: Effect::Destructive,
        reply: output::update_row,
        cli_table: None,
        call: Door::update_row,
    },
    ToolSpec {
        signature: Signature {
            name: "update_page_tags",
            positional: Some("page"),
            args: &[
                PAGE,
                BASE_REVISION,
                arg("mode", Kind::Choice(&["add", "remove", "set"]), true, "add puts the tags in, remove takes them out, set makes the frontmatter list exactly the given tags."),
                arg("tags", Kind::TextList, false, "Tags without the #, for example [\"project\", \"q4\"]. Required for add and remove; leave out with mode set to clear the list.").with_flag("tag"),
                RESOLVES,
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "tags"),
        title: "Add, remove or set a page's tags",
        description: "Change the tags in a page's frontmatter (tags: ...), against the revision you read. mode add \
puts the given tags in, remove takes them out, set makes the list exactly the given tags (no tags clears \
it). A tag is letters, digits, _, - and /, without the #. Only the frontmatter list changes: a #tag written \
in the text stays, so list_tags and search_pages can still find the page by it. base_revision is the revision \
from read_page or from your last write to this page. The reply is an outcome as for edit_page, with tags: \
the frontmatter tags after the write. Two writers who change different keys both survive; two who change \
tags both conflict.",
        example: || json!({
                "page": "Projects/Plan.md",
                "base_revision": EXAMPLE_REVISION,
                "mode": "add",
                "tags": ["project", "q4"]
            }),
        effect: Effect::Destructive,
        reply: output::update_page_tags,
        cli_table: None,
        call: Door::update_page_tags,
    },
    ToolSpec {
        signature: Signature {
            name: "page_history",
            positional: Some("page"),
            args: &[
                PAGE,
            ],
        },
        command: ("page", "history"),
        title: "List the versions of a page",
        description: "List the earlier versions of a page, newest first, the current one first: revision, \
t_ms and time (UTC), writer, source (current, change or snapshot) and kind. Every listed revision can be \
read (read_page with revision), compared (page_diff) or put back (restore_page).",
        example: || json!({ "page": "Projects/Plan.md" }),
        effect: Effect::Read,
        reply: output::page_history,
        cli_table: Some(CliTable::new("versions", &["time", "writer", "source", "revision"])),
        call: |door, args| read_result(door.page_history(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "page_diff",
            positional: Some("page"),
            args: &[
                PAGE,
                arg("from", Kind::Revision, true, "The older revision, from page_history (or one a read or write handed out)."),
                arg("to", Kind::Revision, false, "The newer revision; default the current file."),
            ],
        },
        command: ("page", "diff"),
        title: "Compare two versions of a page",
        description: "Show what changed in a page between two versions: frontmatter (changed keys, old and \
new) and hunks of the body, whose lines have kind context, added or removed, text, and changed (UTF-16 \
ranges inside the line that differ). from is an older revision from page_history; to defaults to the \
current file. Use it to see what another writer did, or to check a version before restore_page.",
        example: || json!({ "page": "Projects/Plan.md", "from": EXAMPLE_OLDER_REVISION }),
        effect: Effect::Read,
        reply: output::page_diff,
        cli_table: None,
        call: |door, args| read_result(door.page_diff(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "restore_page",
            positional: Some("page"),
            args: &[
                PAGE,
                arg("revision", Kind::Revision, true, "The version to put back: a revision from page_history."),
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "restore"),
        title: "Restore a version of a page",
        description: "Put an earlier version of a page back as its current content, as a normal write by your \
writer; the version it replaces stays in the history. revision is from page_history. A restore discards \
every change made after that version, so look at page_diff first. A version of a database with other properties or \
views needs the person's grant of schema changes (else schema_not_granted). The reply is an outcome as for edit_page.",
        example: || json!({ "page": "Projects/Plan.md", "revision": EXAMPLE_OLDER_REVISION }),
        effect: Effect::Destructive,
        reply: output::restore_page,
        cli_table: None,
        call: Door::restore_page,
    },
    ToolSpec {
        signature: Signature {
            name: "sync_hold",
            positional: None,
            args: &[
                arg("reason", Kind::Text, true, "What the job is, shown to the person while sync is paused."),
                arg("minutes", Kind::Int { min: 1, max: hold::MAX_MINUTES as i64 }, false, "Minutes until the hold expires, 1 to 60.").with_default(DefaultValue::Int(hold::DEFAULT_MINUTES as i64)),
            ],
        },
        command: ("sync", "hold"),
        title: "Pause sync for a job",
        description: "Pause this device's sync before a job of more than about 20 writes, or one that should be \
reviewed before anyone else sees it. While held, no sync cycle runs in either direction: the pages keep \
the revisions you read, and the job is published in one push after sync_release. Calling it again \
extends your own hold with a new reason and expiry. minutes (default 15, at most 60) is when it expires; \
an expired hold keeps sync paused and only the person can release it, so extend it during a long job. \
Another writer's hold answers lock_timeout with detail.reason held: never release it. The hub answers \
not_supported; take the hold on the device where you write.",
        example: || json!({ "reason": "Import 40 rows from the March export", "minutes": 15 }),
        effect: Effect::Write,
        reply: output::sync_hold,
        cli_table: None,
        call: |door, args| read_result(door.sync_hold(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "sync_release",
            positional: None,
            args: &[],
        },
        command: ("sync", "release"),
        title: "Resume sync after a job",
        description: "Release your sync hold when the job is done and checked; the next cycle publishes it. Only \
your own hold (your writer name) is released, and only before it expires; released is null when you \
held none.",
        example: || json!({}),
        effect: Effect::Write,
        reply: output::sync_release,
        cli_table: None,
        call: |door, _| read_result(door.sync_release()),
    },
    ToolSpec {
        signature: Signature {
            name: "add_attachment",
            positional: Some("name"),
            args: &[
                arg("name", Kind::Text, true, "The file name with its extension and no folder, for example dashboard-2026-11-30.html."),
                arg("content", Kind::FileText { label: "text", min_length: None }, true, "The file's text (UTF-8), at most 4,000,000 bytes."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("file", "add"),
        title: "Add a file to the attachments",
        description: "Store a text file (an HTML dashboard, a CSV, an SVG) as a new file under attachments/. It never \
replaces a file: a taken name gets a number (dashboard 2.html), and the reply's path and name say what was \
stored, with its size and revision (SHA-256). Then link it from a page with a relative Markdown link to that \
path, using edit_page or append_to_page; from Work/Plan.md that is [Dashboard](../attachments/dashboard.html). \
The app's Inbox lists that page edit, which the person can revert; the file itself is not an Inbox item. \
content is UTF-8 text up to 4,000,000 bytes. A name that would be stored as a page (.md or .canvas, after \
cleaning: x.m-d is stored as x.md) is refused: create_page makes pages.",
        example: || json!({ "name": "dashboard-2026-11-30.html", "content": "<!doctype html><title>Dashboard</title>" }),
        effect: Effect::Write,
        reply: output::add_attachment,
        cli_table: None,
        call: |door, args| read_result(door.add_attachment(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "describe_database",
            positional: Some("database"),
            args: &[DATABASE],
        },
        command: ("db", "describe"),
        title: "Describe a database",
        description: "Read a database's properties and saved views without listing rows. The schema includes \
option ids and colours, formula text, and number, relation, rollup and button settings. Views show the stored \
filters, sorts, grouping and columns. Use these names for list_rows and update_row.",
        example: || json!({ "database": "Opportunities.md" }),
        effect: Effect::Read,
        reply: output::describe_database,
        cli_table: None,
        call: |door, args| read_result(door.describe_database(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "create_row",
            positional: Some("database"),
            args: &[
                arg("database", Kind::Page, true, "The database page: its id or its path ending in .md. Not a title; find it with search_pages."),
                arg("properties", OBJECT, true, "Property name to value, for example {\"Status\":\"Applied\",\"Company\":\"Acme\"}; {} makes a row with no values. Properties not given stay empty."),
                arg("title", Kind::Text, false, "The row's title, 1 to 500 characters; it becomes the file name. Untitled when left out."),
                arg("content", MARKDOWN, false, "Markdown body of the row page, written as supplied. Empty when left out."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "create-row"),
        title: "Create a database row",
        description: "Create a row in a database and return its id, path, revision and properties. Every value is checked \
against the database's schema before anything is written, and one that does not fit is rejected naming the \
property, the value you gave and, for select and multiSelect, the option names that are allowed; nothing is \
written then. Value by property type: text and url a string; number a number; checkbox true or false; date \
\"YYYY-MM-DD\"; select one option name; multiSelect an array of option names; relation an array like \
[\"[[Acme]]\"]. A computed property (formula, rollup, button, created, edited, or the other side of a relation) \
is rejected as computed_property. The schema is never changed. A second call creates a second row (a taken \
file name gets a number); to change a row that may exist already use upsert_row. The reply is an outcome \
(applied or rejected) like create_page's, plus properties: the row's values by property name, as update_row replies.",
        example: || json!({
                "database": "Pipeline.md",
                "title": "Acme Platform Engineer",
                "properties": { "Company": "Acme", "Status": "Applied", "Due": "2026-12-01" },
                "content": "Referred by Kim."
            }),
        effect: Effect::Write,
        reply: output::create_row,
        cli_table: None,
        call: Door::create_row,
    },
    ToolSpec {
        signature: Signature {
            name: "upsert_row",
            positional: Some("database"),
            args: &[
                arg("database", Kind::Page, true, "The database page: its id or its path ending in .md. Not a title; find it with search_pages."),
                arg("match", OBJECT, true, "Which row is meant: {\"property\":\"Company\",\"value\":\"Acme\"}. property is a property name or title (not a computed one); value is a non-empty string or a number. A row matches as list_rows' is filter says: select, date and title ignore case, text compares whole values ignoring case."),
                arg("properties", OBJECT, true, "Property name to value, as in create_row; null clears a value. {} is allowed. The match property is set to the match value on a created row unless properties sets it."),
                arg("title", Kind::Text, false, "The row's title, 1 to 500 characters. On a created row it names the file (the match value when the match is on title, else Untitled); on an existing row a different title is written as the title: key."),
                arg("content", MARKDOWN, false, "Markdown body. Written when the row is created. An existing row's body is never rewritten: content must equal it, or the call is rejected as content_on_update; use edit_page to change a body."),
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "upsert-row"),
        title: "Create or update a database row",
        description: "Find the row whose match property equals the match value, then make it hold properties. No row \
matches: one is created as create_row does, with the match property set to the match value. One row \
matches: only the values that differ are written, against that row's current revision, so the write is applied \
or merged and never stale; when every given value is already there, nothing is written and the reply is \
applied with noop true and the row's current revision, so a repeated call is harmless. Two or more rows \
match: rejected as invalid, detail.reason ambiguous_match, detail.candidates listing each id, path and title; \
nothing is written, so pick one and call update_row. properties (or title, for a match on title) may repeat the \
match value but not change it: that is rejected as invalid, detail.reason match_conflict, because a repeat would \
create another row. The reply is an outcome as for create_row and update_row, \
plus properties (the row's values by property name, as update_row replies) and created (true when the call made the row). Values are \
checked as in create_row.",
        example: || json!({
                "database": "Pipeline.md",
                "match": { "property": "Company", "value": "Acme" },
                "properties": { "Status": "Interview" },
                "title": "Acme Platform Engineer"
            }),
        effect: Effect::Destructive,
        reply: output::upsert_row,
        cli_table: None,
        call: Door::upsert_row,
    },
    ToolSpec {
        signature: Signature {
            name: "changes_since",
            positional: None,
            args: &[
                arg("cursor", Kind::Text, false, "Resume after this opaque next_cursor from the same workspace. Omit to start at the oldest retained change."),
                arg("writer", Kind::Text, false, "Only changes by this exact writer, for example nightly-import.").with_flag("by-writer"),
                arg("folder", Kind::Text, false, "Only changes under this workspace-relative folder, for example Projects/2026. Includes subfolders."),
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Most changes to return.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
            ],
        },
        command: ("workspace", "changes"),
        title: "List coordinated workspace changes",
        description: "List committed changes in the workspace's retained write journal, oldest first. Direct writes \
are not journaled and are not listed. Save next_cursor to resume or poll for more changes with the same filters. \
If your cursor has expired, start again without it.",
        example: || json!({ "writer": "nightly-import", "folder": "Projects/2026", "limit": 30 }),
        effect: Effect::Read,
        reply: output::changes_since,
        cli_table: Some(CliTable::new("changes", &["time_ms", "path", "writer", "outcome", "revision"])),
        call: |door, args| door.changes_since(args),
    },
    ToolSpec {
        signature: Signature {
            name: "backlinks",
            positional: Some("page"),
            args: &[PAGE],
        },
        command: ("page", "backlinks"),
        title: "Find backlinks to a page",
        description: "List the passages that link to this page. Each entry gives the linking page's id, path and \
title, a snippet, and the enclosing top-level block's address (as in read_page format blocks) and block_id if it has one.",
        example: || json!({ "page": "Projects/Plan.md" }),
        effect: Effect::Read,
        reply: output::backlinks,
        cli_table: Some(CliTable::new("backlinks", &["title", "path", "snippet"])),
        call: |door, args| read_result(door.backlinks(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "list_tasks",
            positional: None,
            args: &[
                arg("status", Kind::Choice(&["open", "done", "all"]), false, "Show unchecked, checked, or all tasks.").with_default(DefaultValue::Text("open")),
                arg("due_before", Kind::Text, false, "Only tasks due strictly before this YYYY-MM-DD date."),
                arg("due_after", Kind::Text, false, "Only tasks due strictly after this YYYY-MM-DD date."),
                arg("overdue", Kind::Bool, false, "When true, only unchecked tasks due before date.").with_default(DefaultValue::Bool(false)),
                arg("date", Kind::Text, false, "Reference date for overdue, YYYY-MM-DD. When omitted, use the machine's local date."),
                arg("tag", Kind::Text, false, "Only tasks with this task or page tag, for example work/review. Case-insensitive."),
                arg("parent", Kind::Page, false, "Limit to this page and its descendants, by page id or workspace-relative path ending in .md."),
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Most tasks to return.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
                OFFSET,
            ],
        },
        command: ("tasks", ""),
        title: "List workspace tasks",
        description: "List tasks from the workspace's Tasks view, including their page, top-level block address, \
position inside the block, text, done state, tags, due date and reminder time (remind_at, HH:MM local time) when \
present. Checklist items (\"+ [ ]\") are not tasks and are not listed. Filters combine.",
        example: || json!({ "overdue": true, "date": "2026-12-10", "tag": "work/review", "parent": "Projects/Plan.md" }),
        effect: Effect::Read,
        reply: output::list_tasks,
        cli_table: Some(CliTable::new("tasks", &["text", "done", "due", "path"])),
        call: |door, args| read_result(door.list_tasks(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "reschedule_task",
            positional: Some("page"),
            args: &[
                PAGE,
                ArgSpec { description: "The exact page revision returned by list_tasks.", ..BASE_REVISION },
                arg("index", Kind::Int { min: 0, max: i32::MAX as i64 }, true, "The page-wide index from list_tasks, not item_index."),
                arg("due", Kind::Text, true, "YYYY-MM-DD, or clear to remove all due markers."),
                arg("remind_at", Kind::Text, false, "Local HH:MM, or clear to remove the time. Omit to keep it."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("task", "reschedule"),
        title: "Reschedule a task",
        description: "Change a checkbox task's due date. Use page_id, revision and index from the same list_tasks entry. Refresh the list if the page changed.",
        example: || json!({ "page": "Projects/Plan.md", "base_revision": EXAMPLE_REVISION, "index": 0, "due": "2026-12-12" }),
        effect: Effect::Destructive,
        reply: output::restore_page,
        cli_table: None,
        call: Door::reschedule_task,
    },
    ToolSpec {
        signature: Signature {
            name: "list_personal_tasks",
            positional: None,
            args: &[
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Most tasks to return.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
                OFFSET,
            ],
        },
        command: ("personal-tasks", ""),
        title: "List personal tasks",
        description: "List My tasks on this device, including completed tasks, and the names of the person's lists (lists). Each entry has an id, title, done, due, time and revision, plus list, priority, tags, remind (local time) and repeat when set. Use list_tasks for page checkboxes instead.",
        example: || json!({}),
        effect: Effect::Read,
        reply: output::list_personal_tasks,
        cli_table: Some(CliTable::new("tasks", &["id", "title", "done", "due", "time"])),
        call: Door::list_personal_tasks,
    },
    ToolSpec {
        signature: Signature {
            name: "reschedule_personal_task",
            positional: Some("id"),
            args: &[
                arg("id", Kind::Text, true, "Personal task id from list_personal_tasks."),
                ArgSpec { description: "The revision of that personal task.", ..BASE_REVISION },
                arg("due", Kind::Text, true, "YYYY-MM-DD, or clear to remove the date, time, reminder and repeat."),
                arg("time", Kind::Text, false, "Local HH:MM. Omit to keep the time. Cannot accompany clear."),
            ],
        },
        command: ("personal-task", "reschedule"),
        title: "Reschedule a personal task",
        description: "Move a My tasks item on this device, reopening it and shifting its reminder. Refresh list_personal_tasks if the revision changed. This is not a page edit or an Inbox item.",
        example: || json!({ "id": "call", "base_revision": EXAMPLE_REVISION, "due": "2026-12-12", "time": "15:00" }),
        effect: Effect::Destructive,
        reply: output::reschedule_personal_task,
        cli_table: None,
        call: Door::reschedule_personal_task,
    },
    ToolSpec {
        signature: Signature {
            name: "move_page",
            positional: Some("page"),
            args: &[
                PAGE,
                STRUCTURE_BASE_REVISION,
                arg("parent", Kind::NullablePage, true, "The new parent: a page id or a workspace-relative path ending in .md, or null for the top level (on the command line: the word null). A page cannot move into itself or its own subpages, into a database, or out of one."),
                arg("position", Kind::Int { min: 0, max: i32::MAX as i64 }, false, "Zero-based place among the new siblings, 0 first. Leave out to put the page last."),
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "move"),
        title: "Move a page",
        description: "Move a page and its subpages under another page, or to the top level, if its file is still at \
base_revision (the revision from read_page). The page keeps its id and its title; a name the new folder already has \
gets a number suffix. Links that would stop resolving are rewritten, as the app does, in the page, its subpages and \
every page that linked to them: the reply lists those pages with their new revisions as retargeted. The reply is an \
outcome as for trash_page: applied, conflict (the page changed since base_revision: nothing moved; read it again), or \
rejected. The page's revision in the reply is your next base_revision.",
        example: || json!({
            "page": "Projects/Plan.md",
            "base_revision": EXAMPLE_REVISION,
            "parent": "Archive.md",
            "position": 0
        }),
        effect: Effect::Destructive,
        reply: output::move_page,
        cli_table: None,
        call: Door::move_page,
    },
    ToolSpec {
        signature: Signature {
            name: "rename_page",
            positional: Some("page"),
            args: &[
                PAGE,
                STRUCTURE_BASE_REVISION,
                arg("title", Kind::Text, true, "The new title, 1 to 500 characters after trimming. The file is named after it."),
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "rename"),
        title: "Rename a page",
        description: "Give a page a new title, if its file is still at base_revision (the revision from read_page). \
The file and the folder of its subpages are renamed with it. Links that stop resolving, such as [[Old title]], are \
rewritten, as the app does, in every page that linked to it: the reply lists those pages with their new revisions as \
retargeted. The reply is an outcome as for trash_page: applied, conflict (the page changed since base_revision: \
nothing was renamed; read it again), or rejected, for example with code exists when another page of the folder has \
that name. The page's revision in the reply is your next base_revision.",
        example: || json!({
            "page": "Projects/Plan.md",
            "base_revision": EXAMPLE_REVISION,
            "title": "Plan 2027"
        }),
        effect: Effect::Destructive,
        reply: output::rename_page,
        cli_table: None,
        call: Door::rename_page,
    },
    ToolSpec {
        signature: Signature {
            name: "untrash_page",
            positional: Some("page"),
            args: &[
                arg("page", Kind::Page, true, "A page in the trash: its id (the id of trash_page's reply), or its path in .trash/, for example .trash/Old plan.md."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "untrash"),
        title: "Put a trashed page back",
        description: "Put a page that trash_page moved to .trash/ back, with its subpages and conflict copies, as the \
app's Restore does: under the folder it came from when a page outside the trash still has that folder, else at the top \
level. Its bytes and id are unchanged; a name that is taken gets a number suffix. The reply is an outcome as for \
trash_page with restored_from (the path in .trash/) and subpages (the pages that came back with it). It takes no \
base_revision: the trash holds exactly the version that was trashed.",
        example: || json!({ "page": "k3f9a2" }),
        effect: Effect::Write,
        reply: output::untrash_page,
        cli_table: None,
        call: Door::untrash_page,
    },
    ToolSpec {
        signature: Signature {
            name: "add_property",
            positional: Some("database"),
            args: &[
                SCHEMA_DATABASE,
                BASE_REVISION,
                NEW_PROPERTY_NAME,
                NEW_PROPERTY_TYPE,
                NEW_OPTIONS,
                NUMBER_FORMAT,
                CURRENCY,
                DECIMALS,
                DATE_FORMAT,
                PROPERTY_DESCRIPTION,
                ID_PREFIX,
                RELATION_TARGET,
                RELATION_REVERSE,
                RELATION_LIMIT,
                ON_CONFLICT,
                RESOLVES,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "add-property"),
        title: "Add a database property",
        description: "Add a property (a column) to a database's schema. The person must have granted this writer \
schema changes: without the grant the call is rejected as invalid with detail.reason schema_not_granted and \
nothing is written. The schema lives in the database page, so read it first (read_page) and pass its revision as \
base_revision: a stale base merges when the schema has not changed since, and otherwise conflicts, as every page \
write does (on_conflict as in edit_page). The property gets a stable id made from its name; views, formulas and \
relations refer to that id. Rows keep their values; a row whose frontmatter already has a key of this name now \
holds that value in the new property. A view that lists its columns shows the new one. The reply is a write \
outcome plus property, the new property as describe_database shows it. An id property then numbers the rows \
that have no value (rows_rewritten). A relation, subItems or dependencies with a reverse side also replies with \
reverse; when the other database cannot be written the first property stays and reverse_failed says why.",
        example: || json!({
            "database": "Pipeline.md",
            "base_revision": EXAMPLE_REVISION,
            "name": "Priority",
            "type": "select",
            "options": [{ "name": "High", "color": "red" }, { "name": "Low" }]
        }),
        effect: Effect::Write,
        reply: output::add_property,
        cli_table: None,
        call: Door::add_property,
    },
    ToolSpec {
        signature: Signature {
            name: "update_property",
            positional: Some("database"),
            args: &[
                SCHEMA_DATABASE,
                BASE_REVISION,
                arg("property", Kind::Text, true, "The property to change: its name (letter case ignored) or its id, as describe_database shows them."),
                arg("name", Kind::Text, false, "Rename the property to this. Every row's key follows."),
                arg("type", Kind::Choice(super::schema::PROPERTY_TYPES), false, "Change the property's type to this. Needs convert_value. Only text, number, select, multiSelect, date, checkbox and url properties can be changed."),
                arg("convert_value", Kind::Bool, false, "With type: true converts every row's value to the new type as the app does (an option name becomes text, text with a number becomes a number, a value that does not fit is cleared); false changes only the type and leaves the rows' values as they are. Without type it is refused."),
                arg("options", Kind::JsonArray(ArrayItems::OptionEdit), false, "select and multiSelect only, applied after the type change: [{\"name\":\"Applied\",\"color\":\"green\"}] adds an option or recolours it, {\"name\":\"Applied\",\"rename_to\":\"Submitted\"} renames it, {\"name\":\"Old\",\"remove\":true} removes it. Rows follow a rename; a row holding a removed option loses that value."),
                NUMBER_FORMAT,
                CURRENCY,
                DECIMALS,
                DATE_FORMAT,
                PROPERTY_DESCRIPTION,
                ID_PREFIX,
                ON_CONFLICT,
                RESOLVES,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "update-property"),
        title: "Change a database property",
        description: "Rename a property, change its type, or edit its options, colours and settings. The person \
must have granted this writer schema changes: without the grant the call is rejected as invalid with \
detail.reason schema_not_granted and nothing is written. Pass the database page's revision as base_revision (as \
add_property). A rename rewrites the key of every row that holds a value, and a change of type with \
convert_value true converts every row's value, each row as a write of its own after the schema has landed; the \
reply's rows_rewritten counts them and rows_failed lists a row that changed while it was rewritten (its value \
then stays under the old name). A rename is refused (invalid, row_key_exists) when a row already has another \
frontmatter key of the new name. A formula that names the property by its old name is not rewritten. A new \
prefix of an id property rewrites each row's ID, keeping its number. The reply is a \
write outcome plus property (as describe_database shows it) and rows_rewritten.",
        example: || json!({
            "database": "Pipeline.md",
            "base_revision": EXAMPLE_REVISION,
            "property": "Status",
            "name": "Stage",
            "options": [{ "name": "Applied", "color": "green" }]
        }),
        effect: Effect::Destructive,
        reply: output::update_property,
        cli_table: None,
        call: Door::update_property,
    },
    ToolSpec {
        signature: Signature {
            name: "save_view",
            positional: Some("database"),
            args: &[
                SCHEMA_DATABASE,
                BASE_REVISION,
                arg("view", Kind::Text, true, "The view to replace, by its id or its name (letter case ignored), as describe_database shows them. A view that does not exist is created and named this, unless name says otherwise."),
                arg("name", Kind::Text, false, "The view's name, 1 to 200 characters; unique in the database. Renames a replaced view."),
                VIEW_TYPE,
                VIEW_FILTER,
                VIEW_SORT,
                VIEW_GROUP_BY,
                VIEW_SUB_GROUP,
                VIEW_DATE_PROPERTY,
                VIEW_FILTER_MODE,
                VIEW_VISIBLE,
                VIEW_HIDDEN,
                ON_CONFLICT,
                RESOLVES,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "save-view"),
        title: "Create or replace a database view",
        description: "Save a view of a database: create it, or replace the definition of the view that view names. \
The person must have granted this writer schema changes: without the grant the call is rejected as invalid with \
detail.reason schema_not_granted and nothing is written. Pass the database page's revision as base_revision (as \
add_property). Replacing sets the view's type, filter, sort, group_by, date_property, filter_mode and columns to \
what you pass, and what you leave out is cleared (a view's id, name and its app-only settings such as widths, \
wrap and calculations stay); a new view that leaves group_by or date_property out gets the first select or \
date property when its type needs one. Describe the database first (describe_database) to see the stored view. \
The reply is a write outcome plus view (as describe_database shows it) and created.",
        example: || json!({
            "database": "Pipeline.md",
            "base_revision": EXAMPLE_REVISION,
            "view": "Open by date",
            "type": "table",
            "filter": [{ "property": "Status", "op": "isNot", "value": "Done" }],
            "sort": [{ "property": "Due", "dir": "asc" }],
            "hidden": ["Notes"]
        }),
        effect: Effect::Destructive,
        reply: output::save_view,
        cli_table: None,
        call: Door::save_view,
    },
    ToolSpec {
        signature: Signature {
            name: "create_database",
            positional: None,
            args: &[
                arg("title", Kind::Text, false, "The database page's title, 1 to 500 characters; Untitled when left out."),
                arg("parent", Kind::Page, false, "A page to create the database under: its id, or its workspace-relative path ending in .md. Top level when left out; not a database."),
                arg("properties", Kind::JsonArray(ArrayItems::Property), false, "The columns, in order, each as add_property takes one, for example [{\"name\":\"Status\",\"type\":\"select\",\"options\":[{\"name\":\"To do\"}]},{\"name\":\"Item ID\",\"type\":\"id\",\"prefix\":\"BUG\"}]. A relation left without target links the new database to itself."),
                arg("views", Kind::JsonArray(ArrayItems::View), false, "The views, in order, each as save_view takes one, for example [{\"name\":\"Board\",\"type\":\"board\",\"group_by\":\"Status\"}]. One table view when left out."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("db", "create"),
        title: "Create a database",
        description: "Create a database page with its properties and views in one call. The person must have granted \
this writer schema changes: without the grant the call is rejected as invalid with detail.reason \
schema_not_granted and nothing is written. Never replaces a file; a name already taken gets a numeric suffix. Fill \
it with create_row. The reply is a write outcome plus, when it landed, properties and views as describe_database \
shows them; a relation's reverse side in another database that could not be written is listed in reverse_failed.",
        example: || json!({
            "title": "Bugs",
            "parent": "Projects/Plan.md",
            "properties": [
                { "name": "Item ID", "type": "id", "prefix": "BUG" },
                { "name": "Status", "type": "select", "options": [{ "name": "Open" }, { "name": "Fixed" }] },
                { "name": "Blocked by", "type": "dependencies" }
            ],
            "views": [{ "name": "Board", "type": "board", "group_by": "Status" }]
        }),
        effect: Effect::Write,
        reply: output::create_database,
        cli_table: None,
        call: Door::create_database,
    },
    ToolSpec {
        signature: Signature {
            name: "list_templates",
            positional: None,
            args: &[],
        },
        command: ("template", "list"),
        title: "List workspace templates",
        description: "List the templates stored directly under the workspace's Templates page. Each entry has its \
id, path, title and template_for (a database id or null). Built-in app starters are not stored in the workspace.",
        example: || json!({}),
        effect: Effect::Read,
        reply: output::list_templates,
        cli_table: Some(CliTable::new("templates", &["title", "path", "template_for"])),
        call: |door, _| door.list_templates(),
    },
    ToolSpec {
        signature: Signature {
            name: "apply_template",
            positional: Some("template"),
            args: &[
                arg("template", Kind::Page, true, "Template id or workspace-relative .md path from list_templates."),
                arg("title", Kind::Text, false, "Title of the new page or row. Defaults to the template title."),
                arg("parent", Kind::Page, false, "Parent page id or .md path (a database parent makes a row). Omit for a top-level page."),
                arg("tz_offset_minutes", Kind::Int { min: -1439, max: 1439 }, false, "Minutes east of UTC for date and time placeholders. Defaults to UTC.").with_default(DefaultValue::Int(0)),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("template", "apply"),
        title: "Create a page or row from a template",
        description: "Create a new page or row, filling title, date and time placeholders and copying the template's \
body, properties and subpages. A database template can only make rows of its database. \
This never fills or overwrites an existing page.",
        example: || json!({ "template": "Templates/Meeting.md", "title": "Review", "parent": "Projects.md" }),
        effect: Effect::Write,
        reply: output::apply_template,
        cli_table: None,
        call: Door::apply_template,
    },
    ToolSpec {
        signature: Signature {
            name: "apply_batch",
            positional: None,
            args: &[
                arg("calls", Kind::JsonArray(ArrayItems::BatchCall), true, "The writes to make, in order: 1 to 100 objects {tool, arguments}. Every call is planned against the pages as the earlier calls leave them, nothing is written until all of them would land, and then every file lands together. A later call may name an earlier reply's revision, id or path as {\"$ref\": \"0.revision\"}."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("batch", "apply"),
        title: "Apply several writes all or nothing",
        description: "Make 1 to 100 writes as one: create_page, edit_page, append_to_page, trash_page, update_row, \
create_row, upsert_row, move_page and the other tools that write pages, in order. Each call is checked against the \
state the earlier calls leave, and its arguments are those of the tool (base_revision included: a page the batch \
creates has no revision yet, so a later call names it as {\"$ref\": \"0.revision\"}). A batch behaves as \
on_conflict reject: any refusal or conflict rejects the whole batch with failed_call, the index of the call, \
and detail.call_reply, that call's own reply, and no file has changed. Otherwise the reply is applied with \
results, one reply per call in order, and batch, the batch's id; either every file landed or, if the \
process dies half way, the next process to open the workspace finishes the batch before it reads anything. While a \
batch cannot be finished, every call to the workspace is refused with code io and reason batch_pending. With an \
idempotency_key a repeat returns the first reply with replayed true and writes nothing. Not batchable: \
add_attachment, the personal task tools, sync_hold, sync_release and apply_batch itself.",
        example: || json!({
            "calls": [
                { "tool": "create_page", "arguments": { "title": "Meeting notes", "parent": "Projects/Plan.md" } },
                { "tool": "append_to_page", "arguments": {
                    "page": { "$ref": "0.path" },
                    "base_revision": { "$ref": "0.revision" },
                    "content": "- [ ] Send the notes"
                } }
            ],
            "idempotency_key": "claude:conv-42:7"
        }),
        effect: Effect::Destructive,
        reply: output::apply_batch,
        cli_table: None,
        call: Door::apply_batch,
    },
    ToolSpec {
        signature: Signature {
            name: "duplicate_page",
            positional: Some("page"),
            args: &[PAGE, IDEMPOTENCY_KEY],
        },
        command: ("page", "duplicate"),
        title: "Duplicate a page",
        description: "Copy a page and its subpages beside it, as the app's Duplicate does. The copy is titled \
\"<title> (copy)\" and every copied page gets a new id; the original is not changed. The files the page links are \
not copied. The reply has the copy's id, path and revision, and revisions: each page written with its revision. To \
make a page from a template use apply_template.",
        example: || json!({ "page": "Projects/Plan.md" }),
        effect: Effect::Write,
        reply: output::apply_template,
        cli_table: None,
        call: Door::duplicate_page,
    },
    ToolSpec {
        signature: Signature {
            name: "update_page_settings",
            positional: Some("page"),
            args: &[
                PAGE,
                BASE_REVISION,
                arg("icon", Kind::Text, false, "An emoji, up to 16 characters. An empty string removes the icon."),
                arg("cover", Kind::Text, false, "The cover: the workspace-relative path of an image, or gradient-1 to gradient-12. Not a web address. An empty string removes the cover."),
                arg("favorite", Kind::Bool, false, "true adds the page to the end of the person's Favorites, false takes it out."),
                arg("hide_tasks", Kind::Bool, false, "true leaves the page's tasks out of the Tasks view and list_tasks, false shows them."),
                arg("folder", Kind::Bool, false, "true makes the page a workspace folder (the sidebar shows it as a folder; its note stays), false makes it an ordinary page again. To put pages in a folder use move_page."),
                ON_CONFLICT,
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("page", "settings"),
        title: "Change a page's icon, cover, Favorites or folder setting",
        description: "Set a page's icon, its cover, whether it is a favorite, whether its tasks are shown and whether it \
is a workspace folder, against the revision you read. Give at least one; a setting you leave out is not changed. Only the frontmatter changes. Set \
these when the person asked for it: they are how the person's own sidebar looks. The reply is an outcome as for \
edit_page; reordered lists other favorites whose place was rewritten, with their new revisions.",
        example: || json!({
            "page": "Projects/Plan.md",
            "base_revision": EXAMPLE_REVISION,
            "icon": "🧭",
            "favorite": true
        }),
        effect: Effect::Destructive,
        reply: output::update_page_settings,
        cli_table: None,
        call: Door::update_page_settings,
    },
    ToolSpec {
        signature: Signature {
            name: "save_template",
            positional: Some("page"),
            args: &[
                PAGE,
                arg("database", Kind::Page, false, "Make it a template for rows of this database, by id or path ending in .md. A row's own database is used when this is left out."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("template", "save"),
        title: "Save a page as a template",
        description: "Copy a page and its subpages under the workspace's Templates page, which is made when there is none. \
The page itself is not changed. {{title}}, {{date}} and {{time}} in the copy are filled when apply_template uses it. \
A page that is a template already is refused; edit it with edit_page. The reply is as for apply_template.",
        example: || json!({ "page": "Projects/Plan.md" }),
        effect: Effect::Write,
        reply: output::apply_template,
        cli_table: None,
        call: Door::save_template,
    },
    ToolSpec {
        signature: Signature {
            name: "create_template",
            positional: Some("database"),
            args: &[
                SCHEMA_DATABASE,
                arg("title", Kind::Text, false, "The template's title. Untitled when left out."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("template", "create"),
        title: "Create an empty template for a database",
        description: "Make an empty template for rows of a database, under the workspace's Templates page. Fill it with \
edit_page and update_row, starting from the revision of the reply. For a template that is not for a database, \
write a page and call save_template. The reply is as for apply_template.",
        example: || json!({ "database": "Pipeline.md", "title": "New application" }),
        effect: Effect::Write,
        reply: output::apply_template,
        cli_table: None,
        call: Door::create_template,
    },
    ToolSpec {
        signature: Signature {
            name: "complete_task",
            positional: Some("page"),
            args: &[
                PAGE,
                ArgSpec { description: "The exact page revision returned by list_tasks.", ..BASE_REVISION },
                arg("index", Kind::Int { min: 0, max: i32::MAX as i64 }, true, "The page-wide index from list_tasks, not item_index."),
                arg("done", Kind::Bool, false, "true checks the task, false opens it again.").with_default(DefaultValue::Bool(true)),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("task", "complete"),
        title: "Complete or reopen a task",
        description: "Check or uncheck a checkbox task in a page. Use page_id, revision and index from the same \
list_tasks entry, and refresh the list if the page changed. Only the checkbox changes. To add a task, append \
\"- [ ] text\" with append_to_page; to reword one, replace its block with edit_page.",
        example: || json!({ "page": "Projects/Plan.md", "base_revision": EXAMPLE_REVISION, "index": 0 }),
        effect: Effect::Destructive,
        reply: output::restore_page,
        cli_table: None,
        call: Door::complete_task,
    },
    ToolSpec {
        signature: Signature {
            name: "create_personal_task",
            positional: None,
            args: &[
                arg("title", Kind::Text, true, "What to do, 1 to 500 characters."),
                arg("due", Kind::Text, false, "YYYY-MM-DD."),
                arg("time", Kind::Text, false, "Local HH:MM; only with due."),
                TASK_LIST,
                TASK_PRIORITY,
                TASK_TAGS,
                TASK_REMIND,
                TASK_REPEAT,
            ],
        },
        command: ("personal-task", "create"),
        title: "Create a personal task",
        description: "Add a task to the end of My tasks on this device, with its list, priority, tags, reminder \
and repeat when given. It sets a reminder only when remind is given. A repeated call adds a second task, so check \
list_personal_tasks before you retry. This is not a page edit or an Inbox item.",
        example: || json!({ "title": "Call the venue", "due": "2026-12-12", "time": "15:00", "list": "Offsite", "priority": "high", "remind": "2026-12-12 14:00" }),
        effect: Effect::Write,
        reply: output::create_personal_task,
        cli_table: None,
        call: Door::create_personal_task,
    },
    ToolSpec {
        signature: Signature {
            name: "update_personal_task",
            positional: Some("id"),
            args: &[
                arg("id", Kind::Text, true, "Personal task id from list_personal_tasks."),
                ArgSpec { description: "The revision of that personal task.", ..BASE_REVISION },
                arg("title", Kind::Text, false, "The new title, 1 to 500 characters."),
                arg("done", Kind::Bool, false, "true completes the task, false opens it again."),
                TASK_LIST,
                TASK_PRIORITY,
                TASK_TAGS,
                TASK_REMIND,
                TASK_REPEAT,
            ],
        },
        command: ("personal-task", "update"),
        title: "Complete or change a personal task",
        description: "Change a My tasks item on this device: give at least one of title, done, list, priority, \
tags, remind and repeat; what you leave out stays. An empty string clears list or remind, none clears priority \
or repeat, and an empty tags list clears tags. Completing a task that repeats moves it to its next date and leaves it \
open, as the app does; the reply shows done and due as they are now. To change the date use reschedule_personal_task. \
Personal tasks are deleted only by the person. Refresh list_personal_tasks if the revision changed. This is not a page \
edit or an Inbox item.",
        example: || json!({ "id": "call", "base_revision": EXAMPLE_REVISION, "done": true }),
        effect: Effect::Destructive,
        reply: output::update_personal_task,
        cli_table: None,
        call: Door::update_personal_task,
    },
    ToolSpec {
        signature: Signature {
            name: "list_files",
            positional: None,
            args: &[
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Page size.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
                OFFSET,
            ],
        },
        command: ("file", "list"),
        title: "List files that are not pages",
        description: "List the workspace's attachments and other files that are not pages, by path, with size, \
modification time and the pages that link each one (linked_from; empty means no page links it). Hidden files, the \
trash and the files of My tasks are left out. The hub answers local_only; use a device that has the workspace.",
        example: || json!({ "limit": 50 }),
        effect: Effect::Read,
        reply: output::list_files,
        cli_table: Some(CliTable::new("files", &["path", "size"])),
        call: |door, args| read_result(door.list_files(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "read_file",
            positional: Some("path"),
            args: &[
                arg("path", Kind::Text, true, "The file's workspace-relative path from list_files, for example attachments/report.csv."),
            ],
        },
        command: ("file", "read"),
        title: "Read a text file",
        description: "Read a file that is not a page, such as a CSV, an SVG or an HTML dashboard. content is its text, \
or null with binary true when the file is not UTF-8 text. A file over 4,000,000 bytes is refused. Read pages with \
read_page. The hub answers local_only; use a device that has the workspace.",
        example: || json!({ "path": "attachments/dashboard-2026-11-30.html" }),
        effect: Effect::Read,
        reply: output::read_file,
        cli_table: None,
        call: |door, args| read_result(door.read_file(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "list_agent_changes",
            positional: None,
            args: &[
                arg("writer", Kind::Text, false, "Only changes by this exact writer, for example nightly-import.").with_flag("by-writer"),
                arg("limit", Kind::Int { min: 1, max: 1000 }, false, "Most changes to return.").with_default(DefaultValue::Int(PAGE_LIMIT_DEFAULT)),
                OFFSET,
            ],
        },
        command: ("change", "list"),
        title: "List changes agents made",
        description: "List the page changes agents made in the last days, newest first, as the app's Inbox does. from \
and to are the page's revisions before and after the change: pass them to page_diff to see it or to revert_change to \
undo it. from is null when the change created the page. Whether the person has read a change is not shown.",
        example: || json!({ "writer": "nightly-import", "limit": 30 }),
        effect: Effect::Read,
        reply: output::list_agent_changes,
        cli_table: Some(CliTable::new("changes", &["time", "writer", "kind", "path"])),
        call: |door, args| read_result(door.list_agent_changes(args)),
    },
    ToolSpec {
        signature: Signature {
            name: "revert_change",
            positional: Some("page"),
            args: &[
                PAGE,
                arg("from", Kind::Revision, true, "The page's revision before the change: from of the list_agent_changes entry."),
                arg("to", Kind::Revision, true, "The page's revision after the change: to of the same entry."),
                IDEMPOTENCY_KEY,
            ],
        },
        command: ("change", "revert"),
        title: "Undo one change to a page",
        description: "Undo one change and keep the edits made since, as Revert in the app's Inbox does. It is refused, \
with nothing written, when the same place was edited later (detail.reason revert_conflict). A change that created the \
page has no earlier version; use trash_page. Undoing a change to a database's properties or views needs the person's \
grant of schema changes. Undo your own changes, or others the person named. Several can be undone \
together with apply_batch. The reply is an outcome as for edit_page.",
        example: || json!({ "page": "Projects/Plan.md", "from": EXAMPLE_OLDER_REVISION, "to": EXAMPLE_REVISION }),
        effect: Effect::Destructive,
        reply: output::restore_page,
        cli_table: None,
        call: Door::revert_change,
    },
    ToolSpec {
        signature: Signature {
            name: "list_conflicts",
            positional: None,
            args: &[],
        },
        command: ("workspace", "conflicts"),
        title: "List conflict copies",
        description: "List every conflict copy in the workspace with the page it copies (of, page_id and title; page_id is \
null when that page is gone). To settle one, read the copy and the page with read_page, write what should stay with \
edit_page, and pass the copy's file name in resolves, which deletes the copy. Settle copies you made, or others the \
person named.",
        example: || json!({}),
        effect: Effect::Read,
        reply: output::list_conflicts,
        cli_table: Some(CliTable::new("conflicts", &["path", "of"])),
        call: |door, _| door.list_conflicts(),
    },
    ToolSpec {
        signature: Signature {
            name: "sync_status",
            positional: None,
            args: &[],
        },
        command: ("sync", "status"),
        title: "Show this device's sync state",
        description: "Say whether this device syncs with a hub (configured), its device name, whether it has synced \
(synced), the hub's sequence number it has taken in (seq), how many operations wait to be settled (pending), and the \
hold that pauses sync, or null. It reads this device's files and does not ask the hub, so edits not yet looked at by a \
sync are not counted. The hub answers not_supported.",
        example: || json!({}),
        effect: Effect::Read,
        reply: output::sync_status,
        cli_table: None,
        call: |door, _| read_result(door.sync_status()),
    },
    ToolSpec {
        signature: Signature {
            name: "query_database",
            positional: Some("database"),
            args: &[
                DATABASE,
                arg("within", Kind::Page, false, "Only a database below this page, when several share the title."),
                arg("view", Kind::Text, false, "A saved view's id or name; its filters apply too."),
                arg("filter", OBJECT, false, "{\"property\",\"op\",\"value\"}, or {\"all\":[..]} or {\"any\":[..]} of these. op: those of list_rows, gte, lte, unreadable (values that do not fit the column). For dates, relative replaces value: today, yesterday, tomorrow, weekAgo, weekAhead, monthAgo, monthAhead."),
                arg("classes", Kind::JsonArray(ArrayItems::Class), false, "Named filters to count apart in one call, e.g. attended, scheduled. Records in none, in several or undetermined are counted too."),
                arg("select", Kind::TextList, false, "Columns to return. Without it, only each record's source."),
                arg("sort", Kind::JsonArray(ArrayItems::Sort), false, "Sort keys, in order."),
                arg("aggregate", Kind::JsonArray(ArrayItems::Aggregate), false, "Calculations over all matching records, and per group or class."),
                arg("group_by", Kind::Text, false, "Return groups with counts instead of records."),
                arg("date_unit", Kind::Choice(&["day", "week", "month", "year"]), false, "For group_by on a date; month by default."),
                arg("largest_first", Kind::Bool, false, "Groups with the most records first."),
                ITEMS, CURSOR, MAX_TOKENS, MAX_BYTES,
            ],
        },
        command: ("db", "query"),
        title: "Count, group and look up database records",
        description: "Answer how many, which or how much from a database without reading its pages. total counts every \
matching record; items are one page of them, each with its source to cite. Values that do not fit their column are \
never guessed: unless counts_complete is true, say what gaps names.",
        example: || json!({
            "database": "Opportunities.md",
            "filter": { "property": "Status", "op": "is", "value": "Applied" },
            "select": ["Status", "Fit Score"],
            "limit": 20
        }),
        effect: Effect::Read,
        reply: output::retrieval,
        cli_table: None,
        call: |door, args| read_result(door.retrieve(call::QUERY_DATABASE, args)),
    },
    ToolSpec {
        signature: Signature {
            name: "find_passages",
            positional: Some("query"),
            args: &[
                arg("query", Kind::Text, true, "As in search_pages."),
                arg("ranking", Kind::Choice(&["relevance"]), false, "Use relevance to favor distinctive terms and passages covering more of the query. Omit for search_pages ordering. Keep the same choice with a cursor."),
                arg("within", Kind::TextList, false, "Only these pages and the pages below them, by id or path."),
                arg("modified_after", Kind::Text, false, "Only pages changed after this UTC day (YYYY-MM-DD), not on it."),
                arg("modified_before", Kind::Text, false, "Only pages changed before this UTC day, not on it."),
                arg("per_page", Kind::Int { min: 0, max: 20 }, false, "Passages to quote from each page, the best first; more_passages counts the others.").with_default(DefaultValue::Int(call::PER_PAGE_DEFAULT as i64)),
                ITEMS, CURSOR, MAX_TOKENS, MAX_BYTES,
            ],
        },
        command: ("page", "search-passages"),
        title: "Find the passages that answer a question",
        description: "Search like search_pages, but quote the matching passages, transcript lines included. Each has a \
spot: read more around it with read_parts instead of reading the page.",
        example: || json!({ "query": "weekly review", "per_page": 2 }),
        effect: Effect::Read,
        reply: output::retrieval,
        cli_table: None,
        call: |door, args| read_result(door.retrieve(call::FIND_PASSAGES, args)),
    },
    ToolSpec {
        signature: Signature {
            name: "outline_page",
            positional: Some("page"),
            args: &[PAGE, ITEMS, CURSOR, MAX_TOKENS, MAX_BYTES],
        },
        command: ("page", "outline"),
        title: "Show a page's properties and sections",
        description: "A page's metadata and its sections without their text. Read the ones you need with read_parts.",
        example: || json!({ "page": "Projects/Plan.md" }),
        effect: Effect::Read,
        reply: output::retrieval,
        cli_table: None,
        call: |door, args| read_result(door.retrieve(call::OUTLINE_PAGE, args)),
    },
    ToolSpec {
        signature: Signature {
            name: "read_parts",
            positional: None,
            args: &[
                arg("parts", Kind::JsonArray(ArrayItems::ReadPart), true, "1 to 50 parts. Only page: the whole body."),
                ITEMS, CURSOR, MAX_TOKENS, MAX_BYTES,
            ],
        },
        command: ("page", "parts"),
        title: "Read parts of several pages",
        description: "Read sections, passages or whole pages in one call. An item with text_next is cut: read on with its \
extent, its source.revision and from = text_next. complete means that every part has an item, and an item can be an \
error: check each. To edit, call read_page first.",
        example: || json!({ "parts": [{ "page": "Projects/Plan.md" }] }),
        effect: Effect::Read,
        reply: output::retrieval,
        cli_table: None,
        call: |door, args| read_result(door.retrieve(call::READ_PARTS, args)),
    },
    ToolSpec {
        signature: Signature {
            name: "workspace_map",
            positional: Some("page"),
            args: &[
                arg("page", Kind::Page, false, "Where to look: a page's id or its path ending in .md. Without it, the top of the workspace."),
                arg("part", Kind::Choice(&["children", "databases", "meetings", "tasks", "recent", "links", "backlinks"]), false, "children: the pages directly below. databases, meetings, tasks (pages with open tasks) and recent: at any depth below. links and backlinks: of page.").with_default(DefaultValue::Text("children")),
                arg("totals", Kind::Bool, false, "With children, also count what is below each.").with_default(DefaultValue::Bool(false)),
                ITEMS, CURSOR, MAX_TOKENS, MAX_BYTES,
            ],
        },
        command: ("page", "map"),
        title: "Show where things are",
        description: "Find where to look before reading: pages, databases, meetings, open tasks, recent changes and links, \
as titles and ids without their text. A database also shows its columns.",
        example: || json!({ "part": "databases" }),
        effect: Effect::Read,
        reply: output::retrieval,
        cli_table: None,
        call: |door, args| read_result(door.retrieve(call::WORKSPACE_MAP, args)),
    },
];

pub fn tool_spec(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.signature.name == name)
}

/// The tool behind a command-line `group command` pair.
pub fn tool_for_command(group: &str, command: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.command == (group, command))
}

pub(super) const FILTER_OPS: &[&str] = &[
    "contains",
    "notContains",
    "is",
    "isNot",
    "empty",
    "notEmpty",
    "gt",
    "lt",
    "checked",
    "unchecked",
];

/// Door names paired with the corresponding core table-calculation names.
pub(super) const AGGREGATE_FNS: &[(&str, &str)] = &[
    ("count", "countAll"),
    ("count_values", "countValues"),
    ("sum", "sum"),
    ("min", "min"),
    ("max", "max"),
    ("avg", "average"),
    ("earliest", "earliest"),
    ("latest", "latest"),
];

fn address() -> Value {
    json!({
        "type": "object",
        "description": "Names a block of the base revision. Copy it from read_page with format \"blocks\", or write {block_id} or {heading_path, index?, occurrence?}.",
        "properties": {
            "block_id": {
                "type": "string",
                "pattern": "^[A-Za-z0-9-]{1,64}$",
                "description": "The block's ^id without the ^, for example a1b2. Use alone. assign_id gives a block one."
            },
            "heading_path": {
                "type": "array",
                "items": { "type": "string" },
                "description": "The texts of the headings above the block, outermost first, for example [\"Plan\",\"Week 2\"]; [] for blocks before the first heading."
            },
            "index": {
                "type": "integer",
                "minimum": 0,
                "description": "Zero-based position among the section's own blocks, up to the next heading of any level. Leave out to name the heading itself."
            },
            "occurrence": {
                "type": "integer",
                "minimum": 0,
                "description": "Zero-based choice among sections with the same heading_path; only when more than one matches."
            }
        },
        "additionalProperties": false
    })
}

impl ArrayItems {
    /// The schema of each item of this array argument.
    pub fn schema(self) -> Value {
        match self {
            Self::Property => crate::mcp::schema::object_schema(PROPERTY_ENTRY.args),
            Self::View => crate::mcp::schema::object_schema(VIEW_ENTRY.args),
            Self::BlockOp => json!({
                "type": "object",
                "properties": {
                    "op": {
                        "type": "string",
                        "enum": ["replace", "insert_before", "insert_after", "delete", "append", "assign_id"],
                        "description": "replace and delete act on target; insert_before and insert_after add blocks next to target; append adds at the end of the page, or of the section target names; assign_id writes a ^id on target."
                    },
                    "target": address(),
                    "markdown": {
                        "type": "string",
                        "minLength": 1,
                        "description": "The new Markdown, one or more blocks. Required for replace, insert_before, insert_after and append; not used by delete and assign_id."
                    }
                },
                "required": ["op"],
                "additionalProperties": false
            }),
            Self::Filter => json!({
                "type": "object",
                "properties": {
                    "property": { "type": "string", "description": "A property name of the database." },
                    "op": {
                        "type": "string",
                        "enum": FILTER_OPS
                    },
                    "value": { "description": "What to compare with; not used by empty, notEmpty, checked and unchecked." }
                },
                "required": ["property", "op"],
                "additionalProperties": false
            }),
            Self::Sort => json!({
                "type": "object",
                "properties": {
                    "property": { "type": "string", "description": "A property name of the database." },
                    "dir": { "type": "string", "enum": ["asc", "desc"] }
                },
                "required": ["property", "dir"],
                "additionalProperties": false
            }),
            Self::Aggregate => json!({
                "type": "object",
                "properties": {
                    "property": { "type": "string", "description": "A property name of the database, or title." },
                    "fn": {
                        "type": "string",
                        "description": "The table calculation to run over this property.",
                        "enum": AGGREGATE_FNS.iter().map(|&(name, _)| name).collect::<Vec<_>>()
                    }
                },
                "required": ["property", "fn"],
                "additionalProperties": false
            }),
            Self::NewOption => json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "minLength": 1, "description": "The option's name; the stored value of a row is this name." },
                    "color": { "type": "string", "enum": COLORS, "description": "The option's colour; the next one of the palette when left out." }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
            Self::OptionEdit => json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "minLength": 1, "description": "An option, by name (letter case ignored); added when the property has none of that name." },
                    "color": { "type": "string", "enum": COLORS, "description": "Sets the option's colour." },
                    "rename_to": { "type": "string", "minLength": 1, "description": "Renames the option; the rows that hold it follow." },
                    "remove": { "type": "boolean", "description": "true removes the option; a row that holds it loses that value. Not with color or rename_to." }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
            Self::Class => json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "filter": { "type": "object", "description": "As the filter argument." }
                },
                "required": ["name", "filter"],
                "additionalProperties": false
            }),
            Self::ReadPart => json!({
                "type": "object",
                "properties": {
                    "page": { "type": "string", "description": "A page's id, or its path ending in .md." },
                    "spot": { "type": "object", "description": "A spot copied from a reply; not with extent." },
                    "around": { "type": "integer", "minimum": 0, "description": "Transcript lines to add on both sides of a spot." },
                    "extent": { "type": "string", "description": "The extent of an earlier item." },
                    "revision": { "type": "string", "description": "The source.revision the spot or extent came with." },
                    "from": { "type": "integer", "minimum": 0, "description": "The text_next of a cut item, with its extent and revision." }
                },
                "required": ["page"],
                "additionalProperties": false
            }),
            Self::BatchCall => json!({
                "type": "object",
                "properties": {
                    "tool": {
                        "type": "string",
                        "enum": super::batch::batchable_tools(),
                        "description": "A write tool of this server."
                    },
                    "arguments": {
                        "type": "object",
                        "description": "The arguments of that tool. A value may be {\"$ref\": \"<index>.revision\"} (or .id, .path): the value of that field in the reply of an earlier call of the batch, counted from 0. A call takes no idempotency_key (the batch has one), and its on_conflict is always reject."
                    }
                },
                "required": ["tool"],
                "additionalProperties": false
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_maps_back_to_its_tool() {
        for tool in TOOLS {
            assert_eq!(
                tool_for_command(tool.command.0, tool.command.1)
                    .unwrap()
                    .signature
                    .name,
                tool.signature.name
            );
            if let Some(p) = tool.signature.positional {
                assert!(
                    tool.signature.args.iter().any(|a| a.name == p),
                    "{}",
                    tool.signature.name
                );
            }
        }
    }
}
