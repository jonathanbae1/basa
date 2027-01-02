# Agent API: CLI and MCP

This file is the reference for the agent contract: the two coordinated doors to a workspace, the command line
(`basa page|db|search|graph|tags|import|workspace`) and the MCP server (`basa mcp`). Both doors call the same core
operations and return the same JSON. The hub's HTTP door (`basa serve`) serves the same tools; this file describes
it only where it differs (section 6).

An agent is told how to use the API by the API itself: `basa help <group> <command>` and `--help` explain one
command with a worked example, `basa guide` prints the primer [../docs/agent-guide.md](../docs/agent-guide.md), error and
conflict replies carry a `hint` that names the next step, and the MCP server sends the primer's essentials as
its `instructions` (section 2.4).

The full reply of a write is the core's `WriteOutcome` (`crates/core/src/ops.rs`) in JSON, with its field names, outcome
values and rejection codes unchanged; this file only adds what the core types leave to the doors (section 3.3). The
rules the core applies (merge, conflict copies, the workspace lock, the write journal, history and the base store) are
described where a caller sees their effect, not restated in full. The rules of the workspace format are in
[FORMAT.md](FORMAT.md); this file cites them by rule id (ID, KEY, LIM, ENV, UTF, BID, DAY, ST, SCAN).

## 1. Scope

The API covers block-level page edits, database rows and schemas, a page's tags, version history, batches, and the
reads an agent needs.

| Group | Operations |
|---|---|
| Pages | list, read, create, edit (block operations or whole body), append, set tags, set icon, cover and favorite, trash, untrash, move, rename, duplicate, today's note, backlinks |
| Database | list rows, create, update or upsert a row, describe a database, add or change a property, save a view |
| Templates | list, apply, save a page as one, create an empty one for a database |
| Tasks | list, reschedule and complete page tasks; on a device list, create, change and reschedule My tasks |
| Batches | apply 1 to 100 writes all or nothing, also across a crash; `idempotency_key` on every write (sections 3.8, 4.33) |
| History | list the versions of a page, diff two versions, restore a version; list the changes agents made and undo one |
| Finding and counting | count, group and look up database records; find passages; outline a page; read parts of several pages; map the workspace |
| Index reads | search, tags, graph, changes since a cursor, conflict copies |
| Files | add a text file under `attachments/`; on a device list files and read a text file |
| Sync | pause this device's sync for a job, release the pause, show this device's sync state |
| CLI only | `blocks --schema`, `import notion`, `workspace check`, `skill`, `mcp` (starts the server), `serve`, `sync`, `watch`, `completions`, `doctor`, `help`, `guide` and `version` (print text) |

Not in the API:

- delete forever: the app has it (`page.deleteForever`) and the door has not, so a person deletes a page for
  good. Restoring a page an agent trashed is `untrash_page` (section 4.27);
- calendar events: a connected calendar's events stay with its provider and the app on the device, and are not in the
  workspace. Dates in the workspace are read with `list_tasks` (`due_after`, `due_before`) and `list_rows` (a date property);
- the Inbox's read and cleared marks, which say what the person has seen. The changes themselves are
  `list_agent_changes`, and Revert is `revert_change` (section 4.43, 4.44);
- changing a database's schema or views, except for a writer that was granted it: `add_property`,
  `update_property` and `save_view` (sections 4.30 to 4.32). A schema write is one write of the database page's
  file; the rows a rename or a conversion moves are written after it, one write each, not one transaction;
- canvas pages (`.canvas`), and replacing, renaming or deleting an attachment, or reading one that is not text
  (sections 4.18, 4.41 and 4.42).

## 2. Conventions

### 2.1 Invocation

```
basa <group> <command> [positional] [--flag value ...] --workspace <dir>
```

- A **workspace** is the folder of Markdown files Basa keeps a person's notes in; it was called a vault. The older
  spelling `--vault <dir>` means the same as `--workspace <dir>`, and `basa vault <command>` the same as
  `basa workspace <command>`; both keep working, and no command takes the two spellings at once. Error codes and
  reply keys keep the older word (`detail.argument` and `detail.reason` `vault`, the `vault` key of `workspace check`).
- `--workspace <dir>` is required on commands that use a workspace. The workspace is never taken from an environment variable
  or by searching the working directory (that would be a second source for one fact, and a command could
  act on a workspace the caller did not name). For `import` it names the target workspace folder, which must be empty or
  absent. The one environment variable the binary reads is `BASA_STATE_DIR` (ST-1), which moves
  the local state directory (base store, journal, history, lock, index) and never the workspace.
- `--writer <name>` is accepted on every command that writes and on `mcp`. It sets the `writer` of
  the write request, which matches `[A-Za-z0-9_-]{1,32}`; the default is `cli` for a command and `mcp` for the
  server. It is never an MCP tool argument: the door sets it. It appears in the name of a
  conflict copy, in the journal and in the lock file, so give each agent its own. `app`, `sync` and
  `hub` are Basa's own names (the app, the sync that adopts changes from the hub, and the hub's own writes) and are refused as
  `invalid` with `detail.reason: "bad_writer"`; `basa mcp --writer` and `basa serve token add` refuse them too.
- By default, tool replies are exactly one JSON document followed by a newline. `--format table` and `md`
  change only the presentation of supported list replies, and `text` that of any successful reply (section 5.4). Help, `guide` and `completions` print text,
  and `watch` streams JSON lines. Standard error carries human-readable diagnostics that no caller parses.
- A reply is the object each command shows below. It is the same object the matching MCP tool
  returns (section 6). The exit code classifies it (section 3.7); a caller can use either.

### 2.2 One argument vocabulary

Every command has the same arguments as its MCP tool. A tool argument `base_revision` is the flag
`--base-revision`; `snake_case` becomes `kebab-case`, and that is the only rule. A tool's `page`, `row`,
`database` or `template` argument may be the command's first positional. Value forms:

| Argument type | CLI form |
|---|---|
| string, integer | `--flag value` |
| boolean | `--flag true` or `--flag false`, except `--compact` (a bare flag) |
| array of strings | the flag repeated (`--tag a --tag b` is `tags: ["a","b"]`; `--resolves x --resolves y`) |
| object or array of objects (`ops`, `properties`, `filter`, `sort`) | a JSON value: literal text, `@path` to read a file, or `-` to read standard input |
| Markdown text (`content`) | `--content <text>`, or `--content-file <path>` (`-` is standard input); give one |

For a read, edit, check loop that needs only the Markdown body and the next revision, pass `--compact`
on `page read` and `page edit`, or `"compact": true` on the corresponding MCP calls. The default is
the full reply. This option affects only the reply, not the write, the CLI exit code or MCP `isError`.
Callers must still handle full replies (sections 4.2 and 4.5). The option is not an argument to the
hub's `POST /v1/call/<tool>` or to a call inside `apply_batch`.

Only one flag per invocation may read standard input. JSON never starts with `@`, so the `@path` form
is unambiguous. Names that the on-disk format fixes keep their spelling: property types
(`multiSelect`) and filter operators (`notContains`, `isNot`, `notEmpty`) (FORMAT.md, database
section). Everything else in a reply is
`snake_case`.

### 2.3 Running example

Every example uses one small workspace. Each revision is the SHA-256 of the exact bytes (checked with
`shasum -a 256` when this file was written).

`Projects/Plan.md`, revision **R1**
`722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9` (146 bytes, LF):

```
---
id: k3f9a2
tags:
  - project
---
# Plan

Kickoff is on Monday. ^a1b2

## Week 1

- Draft the spec
- Review the spec

## Week 2

Ship the CLI.
```

Other versions of that file, described as changes to R1:

| Label | Change to R1 | SHA-256 |
|---|---|---|
| R2 | last paragraph becomes `Ship the CLI and the MCP server.` | `95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58` |
| R3 | new paragraph `Budget is approved.` inserted after the `Kickoff` paragraph | `415fb05742e079dbb87fce94986926393795c9c54abbb636fa7d1a6b2c78e27c` |
| R4 | R3 with the R2 change to the last paragraph | `90ff6715c714da4bc51c6608f0731438e78f71e79c5c78b44261fad679412607` |
| R5 | last paragraph becomes `Ship the CLI first.` | `d56e9e5d5a82a127f47524422608b631ca7cc193ee4ab6e1f10034379a7259b7` |
| R6 | blank line, then `## Week 3`, blank line, `Demo.` appended | `d7db262399c50e9a46a71947cc96057ff0e647321cc47be409e585770fd22166` |
| R7 | last paragraph becomes `Ship the CLI. ^q7x2k9mw` | `388ee89e5eb4a072e06689176cfab39aed06d14b12d386332cb1c10a4dae5118` |

`Projects` is a folder-only page with id `Hn2-vP6q_Ld3sTe8`. `Projects/Notes.md` as created in section 4.4
has revision `35d0a5471d9df4c5d8c10acfb11f29aba488f68b0d7a0f341fe497b3a9b71ab1`. The tracker and
daily-note files are in sections 4.9 and 4.8. Ids that Basa generates are 16 characters (ID-2); the
shorter ids in the files of this example are hand-written or imported ones, which ID-1 accepts. A `^id`
that Basa writes is 8 characters of `[a-z0-9]` (BID-4); `^a1b2` is hand-written.

### 2.4 Self-description: help, guide, hints, instructions

What an agent needs to call the API correctly is part of the API, not of a separate manual:

- `basa`, `basa --help` and `basa help` print a quick start with examples. `basa help all` lists every
  command with its usage. `basa help <group>` lists commands in a group such as `page` or `db`, `basa help <group>
  <command>` (and `<group> <command> --help`, `<command> -h`) one command: its usage line, what it does
  and what to do with the reply, each argument with its type, whether it is required and its default, one
  worked example as a shell command, and the exit codes. It is text on standard output with exit 0. The
  descriptions are the MCP tool descriptions of section 6 with the tool names shown as commands, and the
  examples are the same `arguments` object shown as a command (a test parses each back to that object), so
  the two doors explain themselves in one voice. An unknown command is a reply (`invalid`, `bad_argument`
  `command`) whose message lists what the group does take.
- `basa link <page> --workspace <dir>` prints a `basa://page/<id>` link to open the page in Basa. Supply a page
  id or workspace-relative `.md` path. Add `--markdown` to print a Markdown link with the page title as its text.
  These URLs are for opening Basa from another app. Use a wikilink such as `[[Projects/Plan]]` in the
  workspace for backlinks, graph edges and automatic retargeting on rename.
- `basa version` (also `--version` and `-V`) prints `basa <version>` as text.
- `basa guide` prints the agent primer, `docs/agent-guide.md`, compiled into the binary: the read, edit, check
  loop and where `base_revision` comes from, what to do after a conflict, block addresses and the shape of
  `ops`, the Markdown Basa understands (tasks `- [ ]`, due dates `📅 YYYY-MM-DD`, `#tags`, `[[Page Title]]`
  links, callouts, tables), writer names, databases, history, and the errors with their fixes.
- A reply that is an error, a `merged` write or a `conflict` may carry `hint`, one sentence that names the
  next step (section 3.7). It is advice for the caller; `code`, `detail.reason` and `outcome` stay the
  machine-readable answer.
- The MCP `initialize` result carries `instructions` (section 6): the "Essentials" and "Basa in brief" sections of the
  primer.
- `basa skill` (section 5.6a) installs a short skill that points a coding agent at the primer.

## 3. Shared contract

### 3.1 Page references

A page is named by one string, `page` (or `row`, `database`, `parent`, `focus`, where the argument is a
page of that role):

- a string that ends in `.md`, compared without regard to ASCII case, is a **workspace-relative path**:
  `/` separators, no leading `/`, no `..`. It is matched exactly against the indexed path. A path in a
  hidden folder (`.trash/`, the workspace's own folder) names no page. The one exception is `read_page`,
  which also accepts the path of a conflict copy (SCAN-1; section 4.2).
- any other string is a **page id**, of the shape `^[A-Za-z0-9_-]{1,64}$` (ID-1),
  case-sensitive. A path always contains a `.`,
  an id never does, so the two cannot be confused. Ids Basa generates are 16 characters (ID-2).

Except for the two read-only database tools ([4.9](#49-list_rows) and [4.19](#419-describe_database)),
titles are not accepted. Two pages may share a title, so naming a page by title could edit the wrong
one. The door resolves a reference to the `path` of the `WriteRequest`.

Full replies that describe a page carry these fields (flat in read and write replies):

| Field | Meaning |
|---|---|
| `id` | the page id |
| `id_persisted` | `true` when the id is in the file's frontmatter; `false` when it lives only in the local index (ID-1: a page that existed without an `id:` or with an invalid one, a duplicate's copy given a new id, an id carried over from the older layout by an import; IMP-2). Prefer the path when `false`. A page this API creates (`create_page`, `todays_note`, a journal) is always `true`: creating a page is its first write and writes the `id:` |
| `path` | workspace-relative path; `null` for a folder-only page (no file) |
| `title` | display title |
| `kind` | `page`, `journal`, `templates` or `database` (FORMAT.md) |

The first successful write to a page with `id_persisted: false` adds its `id:` (ID-5) as a
double-quoted scalar after the last existing key, or in a new frontmatter block (ID-3, ID-4); a duplicate's
copy has its bad `id:` line replaced by the index's new id, after the core re-checks under the lock that the
file still carries the duplicate, and no other frontmatter byte changes (duplicate-id rule 5; this internal
step is not a caller-supplied id change). The reply then shows `true`. That write changes the frontmatter span as well as the targeted blocks. A page that is
read-only is never written, so it keeps an index-only id (UTF-4). A caller never sends an `id`; changing one
is `invalid`, and `id` and `order` are managed keys (ID-6).

A folder-only page has `path: null` and no file. A write to it passes `base_revision: null`, which
means "create": the core creates its frontmatter-only file.

### 3.2 Revisions and classes

- A **revision** is the lowercase hex SHA-256 of the page file's bytes, 64 characters.
- A revision leaves the core only in the reply of `read_page` or of a write, and each is stored
  in the base store before the reply. A reply that lists pages carries none: `list_pages`,
  `list_rows`, `search_pages`, `list_tags` and `get_graph` have no `revision`. To write a row, read it
  first with `read_page`. The `revision` of a `source` or `database` in sections 4.47 to 4.51 is an evidence name
  (`part-` and 32 hex characters): `read_parts` takes it back, and as the base of a write it is `bad_revision`.
  A later call from a new process can name any revision it was given, until the base store drops it (30 days, 1 GiB).
  A revision no longer stored makes a write a conflict with `base_missing`, never an applied write.
- A revision is a **content capability**: it names bytes, with no record of which page they came from.
  A write may name any stored revision as its base, including one first read from another page, and is
  merged against it like any other base; the outcome depends on how that content relates to the current file,
  and no provenance check is made. Only a revision that is not stored is `base_missing`.
- A read reflects the file's bytes at the time of the call (reads take no lock and see a whole old or
  new file).
- `read_page` with `revision` returns a stored version instead of the current one (section 4.2): a revision this workspace handed out, or a version of that page that `page_history` lists (section 4.13).
- `class` is a field of a full read reply for the current file (it is omitted when `revision` selects a stored
  version). It reports only what the answering process has observed about the revision it returns:

| `class` | Meaning |
|---|---|
| `coordinated` | the journal holds a **committed** record for this path and revision: a Basa write produced these bytes |
| `direct` | this process's own watcher observed the file change to these bytes with no committed journal record; reported as a direct write, never called merged or coordinated |
| `unknown` | neither: the process has no observation, for example a fresh CLI process reading a file that another program overwrote before it started |

  `direct` therefore needs a process that was running when the overwrite happened: the `basa mcp` server
  (or the app) has a live watcher; a one-shot CLI command does not. Write replies use `against_class` for
  the revision a write merged or conflicted against, with the same definition: it is `coordinated` or `direct`,
  and is omitted when the answer is `unknown`. Detection is best effort.

### 3.3 Write requests and replies

A page write goes through `Vault::write(WriteRequest)`. The door builds the request:

| `WriteRequest` field | From |
|---|---|
| `path` | the resolved `page` reference |
| `base` | the `base_revision` argument; `null` creates, so it is accepted only for a folder-only page |
| `change` | `edit_page` with `ops` or `append_to_page`: `BlockOps`; `edit_page` with `content`: `Replace`; `update_row` and `upsert_row` (an existing row): `FrontmatterPatch`; `trash_page`: `Trash`; `create_page`, `create_row`, `upsert_row` (no row matches) and `todays_note`: `Replace` with `base: None`. `move_page`, `rename_page` and `untrash_page` are not page writes: they call `Vault::move_page`, `rename_page` and `restore_page` (sections 4.25 to 4.27) |
| `writer` | `--writer` (section 2.1) |
| `resolves` | the `resolves` argument: file names of conflict copies of this page |
| `snapshot` | `IfDue`. The doors never send `Always`; only a restore does |
| `on_conflict` | the `on_conflict` argument of `edit_page`, `append_to_page`, `trash_page`, `move_page`, `rename_page`, `update_row`, `upsert_row`, `update_page_tags` and `restore_page`: `copy` (default) or `reject`. Every write that names a base takes it; `create_page`, `create_row` and `todays_note` have no base and never conflict. `move_page` and `rename_page` send no `WriteRequest` (section 4.25) |

`edit_page`, `append_to_page` and `update_row` accept `resolves`. A missing or malformed
`base_revision` is `invalid`.

The full reply is the core's `WriteOutcome` as JSON. Section 4.5 describes the optional compact reply.

| Field | Meaning |
|---|---|
| `outcome` | `applied`, `merged`, `conflict` or `rejected` |
| `path` | the page file the call acted on |
| `revision` | the file's revision after the call (new when `applied` or `merged`; the unchanged file's when `conflict` or `rejected`); `null` if the page is absent or the call never read it. Always present |
| `base` | the `base_revision` the caller named; `null` for a create. Always present |
| `against`, `against_class` | `merged` and `conflict` only: the revision found in the file, and its class as section 3.2 defines it (omitted when unknown) |
| `noop` | `true` when an `applied` write changed no byte: nothing was written and `revision` equals `base`. Always present |
| `cleared` | conflict copies **actually deleted** because `resolves` named them; a copy whose deletion failed is not listed (it is in `warnings`). Always present, possibly empty |
| `warnings` | `applied` and `merged` only: failures after the commit point, as strings: `dir_sync` (the directory fsync failed), `cleanup` (a resolved conflict copy was not deleted), `journal` (the journal record was not completed), `history` (the snapshot was not saved). Omitted when empty. The write happened; see the commit-point rule below |
| `conflict` | `conflict` only: `{ "file", "base_missing", "regions" }` |
| `code`, `message` | `rejected` only |
| `hint` | `merged`, `conflict` and `rejected`: one sentence naming the next step (section 3.7). Omitted when there is nothing to add |

`None` values of the other `WriteOutcome` fields are omitted. The core's outcome also carries `results` and `detail`
(`crates/core/src/ops.rs`); the door adds `id`, `id_persisted` and `title` (section 3.1), which the outcome
does not state.

- `results` (`edit_page`, `append_to_page`): one entry per operation, in order, `{ "block_id": "<id> |
  null" }`, the `^id` the operation's block carries (null when none). It is built when the door builds
  the `BlockOps` (the id an `assign_id` generates is known then) and is present only for `applied` and
  `merged`.
- `detail` (`rejected`, `conflict` and read errors): an object with a `reason` string and the fields of
  section 3.7, so an agent need not parse `message`. On a `conflict` it is present when the cause is not a
  region of the merge: `reason` is `ambiguous_alignment` or `merged_result_invalid` (section 3.4, 3.6).

**Outcomes.** Their meaning is the core's:

- `applied`: the file's revision equalled the base; the change is in the file. `noop: true` means the
  bytes were already as requested.
- `merged`: the file had moved on; the core merged base, current and incoming cleanly and wrote the
  result. `against` and `against_class` say what it merged with.
- `conflict`: the page file is **unchanged**; nothing of the request landed. The incoming version is in
  the **conflict copy** `conflict.file` beside the page. `conflict.base_missing` is `true` when the
  base was not stored or the page was deleted since the read; the copy then renders the request, and
  `regions` is empty. The core never applies part of a request. One exception: a stale
  `trash_page` is a `conflict` with `conflict.file: null` and no copy, because there is no incoming version to
  keep (section 4.7).
- `rejected`: nothing was applied or kept, and no copy was written. `code` is one of the core's: `lock_timeout`,
  `read_only`, `over_limit`, `address`, `exists`, `not_found`, `invalid`, `io` (and `internal`), or `conflict`
  when the call passed `on_conflict: "reject"` and the write would have been a `conflict`: `detail.why` is
  `regions` (with `detail.regions`), `ambiguous_alignment`, `merged_result_invalid`, `deleted`, `base_missing` or
  `stale_trash`. A write that merges cleanly is still `merged`; only an overlap is refused.

**Commit point and the rejection invariant.** The commit point of a write is the rename of the page
file into place. Before it, any failure is `rejected` and no workspace file has changed. **A `rejected` reply
never leaves a changed workspace file**: it may leave new entries in the local base store and journal (the core
stores the current bytes before it checks the size of a result, and a read stores what it hands out), and
nothing else. After the rename the outcome is `applied` or `merged` with the new `revision`, never
`rejected`: a failure of the directory fsync, of deleting a resolved conflict copy, of the journal record or of
the history snapshot is listed in `warnings`, and the caller must not retry the write. Retrying a rejection
whose cause is fixed is safe; a `conflict` must be read.

A block operation call is therefore all-or-nothing: a conflict leaves the page untouched, so no part of a request lands alone.

**Conflict.** `conflict.file` is a file **name** in the page's directory, in the form
`<page name> (conflict <writer> <date> <time>).md` (`Plan (conflict cli 2026-11-12 093015).md`), the same form `resolves` and `cleared` use. `regions` are
the merge's regions, in JSON:

| `unit` | Other fields |
|---|---|
| `blocks` | `base`, `ours`, `theirs`: `[start, end)` block indexes |
| `frontmatter` | `key`; `base`, `ours`, `theirs`: `[start, end)` byte offsets of that key's text |
| `bom` | `base`, `ours`, `theirs`: byte ranges |

*Ours* is the file now on disk (the reply's `revision`), *base* is the version the caller named, *theirs*
is the incoming version, which is the content of the copy. Block indexes are the `index` of
`read_page` blocks for each version. To recover both versions: read the page, read the copy
(section 4.2), merge by hand, write with `base_revision` set to the page's current revision and
`resolves` naming the copy. A successful write deletes the copy and reports it in `cleared`; nothing else
clears one. A conflict copy is not a page: it does not appear in `list_pages`, `search_pages`,
graph or tags.

### 3.4 Block addresses

A block is a top-level block of the page body, in the sense of the spans of the page envelope (ENV-5). An address is an object
in one of two forms, always resolved **against the base revision**:

```json
{ "block_id": "a1b2" }
```

```json
{ "heading_path": ["Plan", "Week 2"], "index": 0, "occurrence": 0 }
```

| Field | Meaning |
|---|---|
| `block_id` | the block's `^id`: `[A-Za-z0-9-]{1,64}` without the `^` (BID, no underscore; trailing or marker-line form by block type, BID-1 and BID-2; every block type may carry one, BID-3). Not combinable with the other fields. An id on a list item or in a table cell or nested paragraph is text, not an address (BID-2, BID-8) |
| `heading_path` | the texts of the headings that enclose the target, outermost first. A heading's text is its plain text with inline marks removed and whitespace collapsed; matching is exact and case-sensitive; a heading's own `^id` is not part of its text (BID-2). An empty array means the blocks before the first heading |
| `index` | zero-based position among the section's **own blocks**: the blocks after the last heading of the path, up to the next heading of any level. Absent: the heading block itself. Required when `heading_path` is empty |
| `occurrence` | zero-based choice among sections whose path matches. Required only when more than one matches |

- A section's own blocks stop at the next heading of any level, so a later subsection never shifts
  `index`.
- No match is `address` with `detail.reason: "block_not_found"`. More than one match and no `occurrence`
  is `address` with `reason: "ambiguous"` and `detail.candidates`, a list of `{ "occurrence",
  "block_index" }`. A `block_id` that two blocks of the page carry (BID-7: both stay as written and the scan
  reports `duplicate_block_id`) is `address` with `reason: "ambiguous"` and `candidates` naming both blocks by
  `block_index`.
- `read_page` with `format: "blocks"` returns each block's `address` in the heading form and its
  `block_id`, so an agent copies an address instead of building one.
- Resolved against the base, an address names the same block after another writer inserted blocks above
  it, and the merge carries the edit to the current file. Persistent `^id`s anchor that alignment when
  the block has one. If the current file deleted or edited the block, the outcome is `conflict` (a `blocks`
  region).
- When the block has no `^id` and more than one equal-cost alignment of the base to the current file would
  move the addressed block (for example identical paragraphs repeated, with another writer inserting one more),
  the core does not pick an occurrence: the outcome is `conflict` with `detail.reason:
  "ambiguous_alignment"` and the incoming version in the copy. An agent that edits a page others also
  write, and that has repeated content, should `assign_id` first and address by `block_id`.

### 3.5 Block operations

`edit_page` takes an `ops` array. Each operation is one of:

| `op` | Fields | Effect |
|---|---|---|
| `replace` | `target`, `markdown` | replaces the block with the blocks in `markdown`; a `^id` of the replaced block stays on the first resulting block (below) |
| `insert_before` | `target`, `markdown` | inserts the blocks before the target |
| `insert_after` | `target`, `markdown` | inserts the blocks after the target |
| `delete` | `target` | removes the block, and its `^id` with it |
| `append` | `markdown`; optional `target` | with no target, after the last block of the body; with a heading address (no `index`), after the last own block of that section |
| `assign_id` | `target` | writes a `^id` on the block if it has none and returns it in `results`; does nothing if it has one (BID-4). **The only operation that generates an id** |

- All targets resolve against the same base revision, not against each other's results. Addresses do
  not shift inside one call.
- `assign_id` generates 8 characters of `[a-z0-9]` from the operating system's CSPRNG and checks them against
  every `^id` in the page (BID-4). The core writes it in the form of the block's type: trailing on a
  paragraph or heading, a marker line after a list, table, quote, callout, code block, math block, HTML block,
  columns, details or thematic break (BID-2); the insertion keeps the block's trailing blank lines and a missing
  final newline, and uses the file's line terminator (BID-5). The id moves with its block through later edits
  and goes with it when it is deleted (BID-6). No other operation generates an id; targeting a block by
  `replace`, `insert_*` or `delete` writes none.
- **Ids under `replace`, `delete` and inserts.** `replace` keeps the replaced block's `^id`: the core
  writes it, in the form of the type of the first resulting block (BID-2), on that first block. If the
  supplied `markdown` carries its own `^id` on that block and it equals the old one, nothing is added; if it
  differs, the call is `invalid` with `reason: "block_id_mismatch"`. `delete` removes the block and its id.
  An insertion carries exactly the ids its `markdown` supplies. A supplied id equal to any other block's id
  in the page is `invalid` (`duplicate_block_id`). So "written as supplied" below is subordinate to the
  preservation of an existing id.
- At most one of `replace`, `delete` and `assign_id` may name a block; otherwise `invalid` with
  `reason: "overlapping_ops"`. Any number of inserts may name one block and apply in request order.
- `markdown` must be non-empty. It may hold several blocks.
- Supplied Markdown is written **as supplied**, with line endings converted to the file's, separated from
  its neighbours by a blank line, apart from the id rule above. It is not re-serialized,
  so an agent's `*` bullets or HTML layout survive. The core parses the **whole result** with the page parser
  before it commits (section 3.6), and the block sequence must be the intended one: text that would fuse into
  a neighbouring block (a list inserted directly after a list reads as one list in CommonMark) or that yields
  no separate block is `invalid` with `reason: "block_boundary"`.
- **Source that renders nothing is kept.** A block's span can hold reference definitions (`[d]: /url`) and
  footnote definitions that no block of their own owns (ENV-5), and other blocks may use them. `replace` and
  `delete` keep that source: it is re-attached, in its original order, after the last byte of the new text
  (or of the preceding block, for a deletion). Replacing a paragraph that carries a definition does not break
  the untouched paragraph that links to it.
- A top-level block is `Block` span of its own, and each is addressable (ENV-5). Where one construct
  yields several consecutive blocks, they share a `Group` span, which only the allowlist of ENV-7 permits (a
  bullet list that mixes plain and task items, which becomes a `bulletList` and a `taskList`; a paragraph split
  around media). `read_page` marks such a block `grouped`. Each block of a group is
  addressable by itself, but the span is the unit of merge: an edit re-serializes the span, and two
  writers editing different blocks of one group conflict. A plain list or table is one block and one span.
- `edit_page` with `content` instead of `ops` replaces the whole body (everything after the frontmatter).
  The frontmatter is untouched apart from a lazy `id:`. It names its base like any write and is merged
  block by block. Give `ops` or `content`, not both.
- `append_to_page` is `edit_page` with one `append` operation and no target; there is no second
  mechanism. Two writers who append to one page both survive: the merge orders insertions at the same position,
  ours first then theirs.
- Unchanged blocks keep their bytes. A write may also change the frontmatter span: the lazy `id:`,
  and the keys of `update_row`.

### 3.6 Limits

All limits are in bytes of UTF-8 and come from FORMAT.md (LIM-1 to LIM-6). The ones a caller meets:

| Rule | Limit | Meaning for the API |
|---|---|---|
| LIM-2 | `MAX_INPUT_BYTES` 4,000,000 | the largest Markdown string the mapping reads; a larger one is `Report::InputTooLarge { limit, actual }`, never cut |
| LIM-1 | `MAX_PAGE_BYTES` 4,000,000 | the largest page file, byte-order mark, frontmatter and body together, that is editable |
| LIM-3 | `MAX_SCAN_BYTES` 32 MiB | the largest page file the workspace layer reads at all |
| LIM-4 | depth 64, 200,000 nodes | limits of the block tree |

The core rejects over-limit input before it takes the lock or touches any file, and
checks the **whole result** before it commits, as below:

- Checked before the lock is taken, measured in UTF-8 bytes: `create_page.content`, `edit_page.content`, every
  `ops[].markdown`, `append_to_page.content`, each against LIM-2. Checked before the commit: the page file the merge
  would produce, against LIM-1 (LIM-2 says a body within LIM-2 can still make a file over LIM-1). A page that
  would grow past it would open read-only afterwards.
- **Whole-document invariants.** Before the rename the core parses the complete result with the page
  parser, both for the incoming version built on the base and for the merged one, and checks: LIM-4 depth and
  node counts, LIM-1 size, that no `^id` occurs twice, and that the block sequence is the intended one (each
  merged unit parses back to the same blocks). A violation in the incoming version built on the base is
  `rejected` (`over_limit`, or `invalid` with `block_boundary` or `duplicate_block_id`). A violation that only
  the merge creates (for example two valid insertions that together exceed the node cap, repeat an id, or fuse
  into one list) is a `conflict`, with `detail.reason: "merged_result_invalid"` and `detail.check` one of
  `file_too_large`, `depth_limit`, `node_limit`, `duplicate_block_id`, `block_sequence`; `regions` is empty
  and the copy holds the incoming version.
- Reply: `outcome: "rejected"`, `code: "over_limit"`, `detail: { "reason", "limit_bytes", "actual_bytes",
  "argument" }` where `reason` is `input_too_large` (LIM-2; `argument` names the argument) or
  `file_too_large` (LIM-1; no `argument`). No workspace file changes and no conflict copy is written; the base
  store and the journal may gain entries (the rejection invariant of section 3.3). A read of the page after a
  rejected edit returns the revision it had before.
- Supplied Markdown whose tree exceeds LIM-4 is `over_limit` with `detail.reason` `depth_limit` or
  `node_limit`.
- A target page that is read-only refuses every write: `rejected`, `read_only`, `detail.reason` one of the
  closed set of LIM-6, which `Page.read_only` holds: `over_limit`, `invalid_utf8`, `frontmatter_error`,
  `depth_limit`, `node_limit`, `unknown_type` (a node or mark type the **core mapping** does not know; the editor's own schema does not decide this). The file is
  unchanged (UTF-4). A page whose file exceeds LIM-3 is never read: `read_page` fails with `io` (the size is in
  `detail.os_error`), `list_pages` lists it with `read_only: "over_limit"`, and a write to it is `rejected` with
  `read_only` and `detail.limit_bytes` and `detail.actual_bytes`. A page between
  LIM-1 and LIM-3 is read once, not parsed or indexed: it returns its full decoded `content`, `blocks: null`
  and a `revision`.

### 3.7 Errors, exit codes and MCP flags

A read that fails returns `{ "code", "message", "detail" }` with no `outcome`. A rejected write returns
the outcome of section 3.3. Both use the core's codes, with `detail.reason` for the case:

| `code` | `detail.reason` values and other fields | Used by |
|---|---|---|
| `invalid` | `bad_argument` (unknown, missing or mistyped argument; `argument`), `bad_revision`, `bad_json`, `bad_utf8` (a `--content-file` that is not UTF-8), `content_and_ops`, `empty_markdown`, `bad_title`, `bad_date` (DAY-1: not a real Gregorian date, `0001` to `9999`), `bad_writer`, `overlapping_ops`, `block_boundary`, `duplicate_block_id` (a write that would give two blocks one `^id`), `block_id_mismatch` (a `replace` whose supplied `^id` differs from the replaced block's), `folder_only_page` (`trash_page` on a page with no file), `managed_key` (setting `id` or `order`, ID-6), `not_a_database`, `not_a_row`, `unknown_property` (`name`), `unknown_option` (`name`, `options`), `bad_value` (`name`, `type`, `value`), `computed_property` (`name`, `type`; for a reverse relation also `forward_property` and `forward_database`; section 4.10), `sub_item_cycle` (`name`, `value`; section 4.10), `not_an_export`, `not_supported` (`sync_hold` and `sync_release` on the hub's door), `refused` (`move_page`, `rename_page`: the workspace's rule, which `message` states), `not_in_trash` and `trashed_with_parent` (`untrash_page`), `schema_not_granted` (`writer`; the three schema tools without the schema grant, section 4.30), `property_exists`, `bad_name`, `bad_color`, `option_exists`, `setting_not_for_type`, `unsupported_type`, `convert_value_required`, `row_key_exists` (`rows`), `ambiguous_view` (`candidates`), `view_exists`, `columns_conflict`, `not_a_date_property` (`add_property`, `update_property`, `save_view`; sections 4.30 to 4.32), `not_template` (`apply_template`: the page is not a template of the workspace's Templates page), `template_database` (`apply_template`: a template bound to a database makes only rows of that database) | all |
| `not_found` | `page` (`argument`, `value`; also a page in `.trash/`), `vault` (`path`), `revision` (`read_page.revision` is not stored), `base` (the file is absent and the base is not stored) | all |
| `exists` | `file` (create over an existing file), `target_not_empty` (`import`), `name_taken` (`rename_page`: the folder has that name) | `create_page`, `todays_note`, `edit_page` with `base_revision: null`, `import`, `rename_page` |
| `conflict` | `conflict` (`why`, and `regions` when `why` is `regions`; section 3.3) | the writes that take `on_conflict`, only with `on_conflict: "reject"` |
| `address` | `block_not_found` (`op`, `address`), `ambiguous` (`op`, `candidates`) | `edit_page` |
| `over_limit` | `input_too_large`, `file_too_large`, `depth_limit`, `node_limit` (section 3.6) | `create_page`, `edit_page`, `append_to_page` |
| `read_only` | the reasons of LIM-6: `over_limit`, `invalid_utf8`, `frontmatter_error`, `depth_limit`, `node_limit`, `unknown_type` | all writes |
| `lock_timeout` | none for the workspace lock (the message includes the lock holder's description); `held` (`hold`: another writer's or an expired sync hold), `cycle_running` (a sync cycle kept the cycle lock) for `sync_hold` and `sync_release` | all writes, `sync_hold`, `sync_release` |
| `io` | `path`, `os_error`; includes a snapshot that could not be saved; `page_changed` (`path`; `backlinks` and `list_tasks`: the page changed since it was indexed, query again); `batch_pending` (`batch`) and `batch_io` (`apply_batch`, section 4.33); `writers_config` (the grant file cannot be read, section 4.30) | all |
| `internal` | a defect in the door itself; never produced by `Vault::write`. The call changed nothing it can name. `detail.reason` is `panic` when the MCP server caught a failure inside a tool and kept running | all |

Exit codes and MCP flags, from the reply:

| Reply | Exit | MCP `isError` |
|---|---|---|
| a read that succeeded; `outcome` `applied` or `merged`, with or without `warnings` | 0 | `false` |
| `outcome: "conflict"`, or `rejected` with `code` `conflict` (`on_conflict: "reject"`) | 3 | `true` |
| `rejected` or a read error with `code` `invalid` (also every command-line parse failure) | 2 | `true` |
| `rejected` or a read error with `code` `lock_timeout`, `io` or `internal` | 1 | `true` |
| `rejected` or a read error with `code` `read_only`, `over_limit`, `address`, `exists` or `not_found` | 4 | `true` |

A conflict has `isError: true` because the request did not land: a client that checks only that flag
must not conclude the write succeeded. The agent tells `conflict` from `rejected` by `outcome`: a rejection may be retried once its cause is fixed; a conflict must be read. Success
with `noop: true`, or with `warnings`, is still exit 0 and `isError: false`: the write is committed, and a
caller that sees `warnings` reports them without retrying (section 3.3). The CLI also prints each warning on
standard error.

**Hints.** An error reply (a read error, or a `rejected` write) and a `conflict` or `merged` outcome may carry
`hint`, a string. It says what to do next, never anything that changes the meaning of the reply, and a caller
must not parse it. Examples: a missing `base_revision` says to read the page and pass its `revision`; a
page named by title says to use `search_pages`; an address that matches no block says to read with
`format: "blocks"` and copy the address; a `conflict` names `conflict.file` and its path, says to read the page
again, redo the edit against the new `revision` and pass the copy's name in `resolves`, and not to retry
with the same `base_revision`; a `merged` write says to read the page to see the result. `hint` is absent
from `applied` replies and from reads that succeeded.

### 3.8 `idempotency_key`

Every write tool and `apply_batch`, except the personal task tools and the sync hold, takes `idempotency_key`: text of 1 to 200 characters without a
control character. For filing a conversation it is `<app>:<conversation id>:<turn index>`, so filing the same
conversation twice writes nothing the second time.

- The key is stored with the writer's name and a hash of the tool and its arguments in `<state dir>/idempotency/`. The
  hash leaves out `idempotency_key`, `base_revision` and `resolves`, at any depth of a batch: they name the state a call
  was built on, not what it means to do, and a second filing reads the page again and finds a newer `revision`.
- The same key and the same arguments return the stored reply with `replayed: true`. Nothing is written and no journal line
  is added. `compact` does not affect the key: a repeat returns the full reply even if the first reply was compact.
- The same key with other arguments is `rejected`: `invalid`, `detail.reason` `idempotency_mismatch`.
- A call is remembered when it changed a file, whatever its reply, and when it landed without changing one (`applied` or
  `merged`, a `noop` included). A `conflict` that kept the request as a conflict copy is therefore remembered, with its
  reply: the same call again returns that reply with `replayed: true` and writes no second copy. A call that changed
  nothing and did not land (a refusal, a `conflict` under `on_conflict: reject`) is not, so a retry runs again, usually
  with a new `base_revision` or corrected arguments, under the same key.
- Entries are kept 7 days, at most 10,000, and pruned with the journal's daily maintenance. A key belongs to one
  writer.
- A write that carries a key runs as a batch of one: the key is looked up under the workspace lock, and the batch record
  (written and fsynced before any file changes, and holding the key, the hash and the reply) is the commit point. The
  receipt therefore exists exactly when the effect does: two callers with one key write once, and a process that dies
  after the commit point is finished by the next one, which stores the receipt. The reply is the tool's own. What the
  call changes is journaled with the op `batch:<id>`. `sync_hold` and `sync_release` take no key (`invalid`).

## 4. Commands and tools

Each section gives the command, the MCP `arguments` object, and the reply. Examples use the running
example. Replies are shown pretty-printed; real output is one line.

### 4.1 `list_pages`

`basa page list [--parent <page>] [--show children|meetings|trash|favorites] [--limit N] [--offset N] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `parent` | page reference | workspace root | list the children of this page; with `show: meetings`, only meetings under it; refused (`bad_argument`) with `trash` and `favorites` |
| `show` | `children`, `meetings`, `trash` or `favorites` | `children` | which pages are listed (below) |
| `limit` | integer 1 to 1000 | 200 | |
| `offset` | integer ≥ 0 | 0 | |

Children are in sibling order (KEY-8): keyed pages by `order:` key, then unkeyed pages by title in KEY-8's order (journal notes newest first). Each entry has the page fields of section 3.1 plus `tags`,
`subpage_count`, `daily_date` (null unless a daily note), `read_only` (null or the reason), and `modified_at`
(the file's modification time in Unix milliseconds as of the workspace index snapshot; for a folder-only page,
the folder's modification time). This is not the time Basa indexed the page. It reflects direct edits by other
programs once they have been indexed. There is no `revision` (section 3.2). Conflict copies and temporary files
are not listed (SCAN-1).

```json
{ "parent": "Hn2-vP6q_Ld3sTe8" }
```

```json
{
  "total": 2,
  "pages": [
    { "id": "Qk3_x9Lm-0aBcD2e", "id_persisted": true, "path": "Projects/Notes.md", "title": "Notes", "kind": "page",
      "tags": ["project"], "subpage_count": 0, "daily_date": null, "read_only": null, "modified_at": 1794441600000 },
    { "id": "k3f9a2", "id_persisted": true, "path": "Projects/Plan.md", "title": "Plan", "kind": "page",
      "tags": ["project"], "subpage_count": 0, "daily_date": null, "read_only": null, "modified_at": 1794441600000 }
  ]
}
```

(`Notes` exists once section 4.4 has run; neither page has an `order:` key, so title order puts it before `Plan`.)

An entry also has `folder: true` when the page is a workspace folder and `favorite: true` when it is a favorite.

- `show: meetings` lists every page with a top-level toggle titled `Transcript`, outside the trash, wherever it is
  and whatever it is called, latest recording first. Each has `started` (local `YYYY-MM-DD HH:MM`, from
  `meetingStartedMs`, else the time in the title, else the page's creation), `length` (the clock of the transcript's
  last stretch, or `null`), `actions` and `open_actions` (the tasks of the note). A meeting's note and transcript are
  its body: read it with `read_page`, move it with `move_page`, delete it with `trash_page`.
- `show: trash` lists what `untrash_page` can put back, newest first, each with `trashed_at` (Unix milliseconds).
- `show: favorites` lists the favorites in the person's order.

### 4.2 `read_page`

`basa page read <page> [--format markdown|blocks|tree] [--revision <rev>] [--compact] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference, or the path of a conflict copy | required | |
| `format` | `markdown` or `blocks` | `markdown` | `markdown` returns `content`; `blocks` returns `blocks` |
| `revision` | 64 hex | current | read that stored version of the page (a revision this workspace handed out, or a version `page_history` lists) instead of the current file |
| `compact` | boolean | false | return just `content` and `revision` for an editable current Markdown page with no pending conflict copies |

The CLI-only `tree` format returns `{revision, doc}` with the core's parsed document tree.

**Compact read.** `basa page read k3f9a2 --compact --workspace <dir>` or `{ "page": "k3f9a2", "compact": true }`
returns exactly `{ "content": <body>, "revision": <rev> }` when the condition above holds. Use `revision`
as the next write's `base_revision`. Asking for `blocks`, `tree` or a specific `revision` keeps the usual
reply, even if that revision matches the current file. So do reads of conflict copies, read-only pages
and pages with pending conflicts. Errors are unchanged.

**Full reply:** the page fields of section 3.1, then `revision`, `class` (section 3.2; omitted when `revision` was given),
`current` (`false` when `revision` was given and differs from the file), `read_only`, `parent` (page
fields or null), `tags`, `properties` (a database row's values by property name, `{}` otherwise), `extra`
(frontmatter keys the core gives no meaning to), `daily_date`, `conflict_copies` (the names of this page's
copies), and `content` or `blocks`.

`content` is the body: everything after the frontmatter, in the file's own bytes decoded as UTF-8. For a
page with invalid UTF-8 it is the lossy decoding for display (each bad run becomes U+FFFD, UTF-2), `read_only`
is `invalid_utf8`, and `blocks` still lists every block with `range` in the file's original bytes (UTF-3). A page
that fails `frontmatter_error` shows its body and is read-only. A page over LIM-1 returns its full `content`
and `blocks: null`: the mapping refuses it and the core never returns a partial block list. Section 3.6
gives the case over LIM-3.

Each entry of `blocks`:

| Field | Meaning |
|---|---|
| `index` | zero-based position among the body's top-level blocks (the indexes of `conflict.regions`) |
| `type` | the block's node type (`heading`, `paragraph`, `bulletList`, `table`, `codeBlock`, ...) |
| `block_id` | the `^id` or `null` |
| `address` | the heading-form address of section 3.4 |
| `markdown` | the block's source text without the blank lines around it, including a marker-line `^id` that belongs to it (ENV-5, BID-1) |
| `range` | `[start, end)` byte offsets of the block's span in the file (ENV-5): from the block's start to the next block's start, so it includes the blank lines after the block, and for the first block those before it |
| `grouped` | `true` when the block shares a `Group` span with its neighbours (ENV-7); `range` is then the group's span |
| `summary` | present only on a display block that is valid (section 5.8): a one-line text, at most 120 characters, that says what the block holds. Other blocks, and a display block that does not parse, have no `summary` field |

A `summary` is English text made by the core, so every client shows the same line. By kind:

| Kind | `summary` |
|---|---|
| `stats` | the items joined by ` · `: `Installed size 33.7 MiB · Phase 1 8/13`; an item bound to a database is `Phase 1: percentChecked of Done` (`Open: countAll` without a property) |
| `chart` | `Bar chart: Installed size, 2 points, highest Notion (259.1)` (the title and the highest point are left out when the chart has none); a chart bound with `from` is `Bar chart of a database view` or `Bar chart of a table`, followed by `: <title>` when it has a title |
| `timeline` | `Timeline: 5 items, 2026-12-01 to 2026-12-20`; bound to a database, `Timeline of a database view` |
| `compare` | `Compare: GPUI (picked), Swift on Mac` |
| `status` | `Status at risk: M5 hub sync · Needs you: 1` (the `Needs you` part is left out at 0) |
| `source` | `Source (article): Retrieval beats long context` (the address when the callout has no title) |
| `agent-run` | `omp: partial · Finished W1 to W9` (the `result` alone when there is no `summary`) |

A value that a bound block takes from a database is named, not computed: the summary does not read the database.
Line breaks inside a field become spaces. A longer line is cut after 119 characters and ends with `…`.

```json
{ "page": "k3f9a2", "format": "blocks" }
```

```json
{
  "id": "k3f9a2", "id_persisted": true, "path": "Projects/Plan.md", "title": "Plan", "kind": "page",
  "revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "class": "unknown",
  "current": true,
  "read_only": null,
  "parent": { "id": "Hn2-vP6q_Ld3sTe8", "id_persisted": false, "path": null, "title": "Projects", "kind": "page" },
  "tags": ["project"],
  "properties": {},
  "extra": {},
  "daily_date": null,
  "conflict_copies": [],
  "blocks": [
    { "index": 0, "type": "heading", "block_id": null,
      "address": { "heading_path": ["Plan"] }, "markdown": "# Plan", "range": [37, 45], "grouped": false },
    { "index": 1, "type": "paragraph", "block_id": "a1b2",
      "address": { "heading_path": ["Plan"], "index": 0 }, "markdown": "Kickoff is on Monday. ^a1b2", "range": [45, 74], "grouped": false },
    { "index": 2, "type": "heading", "block_id": null,
      "address": { "heading_path": ["Plan", "Week 1"] }, "markdown": "## Week 1", "range": [74, 85], "grouped": false },
    { "index": 3, "type": "bulletList", "block_id": null,
      "address": { "heading_path": ["Plan", "Week 1"], "index": 0 }, "markdown": "- Draft the spec\n- Review the spec", "range": [85, 121], "grouped": false },
    { "index": 4, "type": "heading", "block_id": null,
      "address": { "heading_path": ["Plan", "Week 2"] }, "markdown": "## Week 2", "range": [121, 132], "grouped": false },
    { "index": 5, "type": "paragraph", "block_id": null,
      "address": { "heading_path": ["Plan", "Week 2"], "index": 0 }, "markdown": "Ship the CLI.", "range": [132, 146], "grouped": false }
  ]
}
```

With `format: "markdown"` the `blocks` field is replaced by
`"content": "# Plan\n\nKickoff is on Monday. ^a1b2\n\n## Week 1\n\n- Draft the spec\n- Review the spec\n\n## Week 2\n\nShip the CLI.\n"`.

**Reading a conflict copy.** After the conflict of section 4.5, the page lists its copy and the copy can
be read by its path. A copy is an ordinary file for this call only; the reply has the page fields of the
copy, `revision` (the incoming version's bytes, here R2), `conflict_of` (the page's path), and `content`
or `blocks` like any read:

```json
{ "page": "Projects/Plan (conflict cli 2026-11-12 093015).md", "format": "markdown" }
```

returns `"path": "Projects/Plan (conflict cli 2026-11-12 093015).md"`, `"conflict_of": "Projects/Plan.md"`,
`"revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58"` and the body of R2.

**Reading a stored version** (`revision` given; the version is read from the base store) returns the same
shape with `current: false` and no `class`. `properties`, `tags` and `extra` come from the stored version's
frontmatter (row values are converted as for a current read); computed property values (formulas, rollups,
created and edited), `parent`, `daily_date`, `conflict_copies` and the page fields stay as of the current page
and workspace. A revision the base store does not hold is `{ "code": "not_found", "message": "...", "detail":
{ "reason": "revision" } }`.

A read after another program overwrote the file reports it when the answering process observed the change,
for example the `basa mcp` server with its watcher running (two fields shown):

```json
{ "revision": "f9363ff313aab3863e5033dd48696331f017bb482b7c72130de53a4baa9c60ac", "class": "direct" }
```

### 4.3 `search_pages`

`basa search <query> [--tag <tag>] [--parent <page>] [--database <page>] [--modified-after YYYY-MM-DD] [--modified-before YYYY-MM-DD] [--meetings true] [--limit N] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `query` | string | required | all words must match, `"phrases"`, `-word` excludes, `#tag` filters; accents and case are folded; titles also match by Korean initial consonants and by word-boundary fuzzy matching (below) |
| `tag` | tag string | none | a frontmatter or inline tag, optionally prefixed with `#`, case-insensitive; `project` also matches `project/notes` |
| `parent` | page reference | none | the named page itself and all its descendants |
| `database` | page reference | none | the named database's rows (direct children), not the database page or descendants of its rows |
| `modified_after` | DAY-1 date | none | on or after midnight UTC on the day **after** the given date |
| `modified_before` | DAY-1 date | none | strictly before midnight UTC on the given date |
| `limit` | integer 1 to 50 | 20 | maximum hits after all filters |
| `meetings` | boolean | `false` | meetings only (section 4.1); their notes and transcripts are searched like any body |

Results are in the core's search order. `snippets` are structured objects (`before`, `match`, `after`). Conflict copies are not searched.

All supplied filters must match. Page references are IDs or workspace-relative Markdown paths, not titles
(section 3.1). The date filters use the same `modified_at` as `list_pages` (section 4.1), also returned
on each hit. Unlike `todays_note`, both bounds use UTC rather than the machine's local date.
For example, `modified_after: "2026-11-11"` and `modified_before: "2026-11-13"` include a page modified
exactly at `2026-11-12T00:00:00Z`, but exclude one at `2026-11-13T00:00:00Z`.

**Matching and ranking.** The native search palette calls the same function, `search_workspace`
(`crates/core/src/search.rs`), so an agent and the palette see one ranking. Each word of the query
must match the page. A word matches when it is a substring of the folded title or of the folded body, and, when it is no substring of either, when it matches the title by one of two
rules (`crates/core/src/title_match.rs`; they never look into the body and never apply to a `"phrase"`,
a `-word` exclusion or a `#tag`):

- **Initial consonants.** A word made only of Hangul compatibility consonants (U+3131 to U+314E) matches a title
  whose adjacent Hangul syllables begin with those consonants, in order: `ㅎㄷ` and `ㅎㄷㅈ` match `현대자동차`
  and `24.4月 현대자동차 경력직`; `ㄷㅎ` does not match `현대`; `ㅎㅈ` does not match `현대자동차` (the syllables
  must be adjacent, and a space ends a run). A consonant cluster (`ㄳ`, `ㄵ`, `ㅄ` and the like) is never an
  initial, so a word that holds one matches no title.
- **Word-boundary fuzzy.** The word's characters, in order, are cut into chunks; each chunk is a run of
  consecutive title characters that begins at a word start, and the chunks do not overlap and keep the title's
  order. A word start is the first character of the title, a letter or digit that follows a different kind of
  character (space, punctuation, a digit after a letter, a letter after a digit, a letter after Hangul or CJK),
  every Han or kana character, and the first jamo of every Hangul syllable. `jobapp` and `ja` match
  `Job Applications`, `25job` matches `25H2 Job Apps`, `현차` matches `현대자동차`; `jbs` and `obapp` do not match
  `Job Applications` (their letters lie inside a word).

A word that matches by substring keeps its usual score. A word that matches only by one of the two title rules adds
7.5 (`TITLE_FUZZY_SCORE`): below every title substring (8, or 12 at the start of the title) and above a page with one
body hit (1 hit plus the 6 phrase bonus). Pages with two or more body hits tie or pass a title substring that is not
at the start of the title. The recency term (0 to 2) breaks near ties. A fuzzy-only word yields no snippet. `title_match` is true when every word matches the
title by substring or by a title rule.

**Snippets in display blocks.** A hit inside a valid display block (section 5.8) does not show the block's raw
YAML or callout text. The block gives one snippet, whatever the number of hits in it, and that snippet is the block's
`summary` (section 4.2) in `before`, with `match` and `after` empty: `{ "before": "Bar chart: Installed size, 2 points,
highest Notion (259.1)", "match": "", "after": "" }`. The hit still counts toward `score` and ranking, and it
still takes one of the three snippets of the hit. A hit inside a display block that does not parse has the usual snippet.

`best_block` is `null` when there is no matching body block (for example, a title-only or tag-only hit).
Otherwise it identifies the top-level block containing the first hit's matched text (folded as for search).
If that text cannot be located, it uses the first block that contains the most folded query terms.
It contains the block's `address` as in `read_page` with `format: "blocks"`, its `block_id` if the block has
a parsed `^id`, and a plain-text `snippet` from the block (the `summary` when the block is a valid display
block). A list or table is one block; an item or cell
is not itself an edit target. To edit, first use `read_page` for the current revision, then use the address
as `edit_page.ops[].target` (sections 3.4–3.5).

```json
{ "query": "spec", "tag": "project", "parent": "Projects.md", "modified_after": "2026-11-11", "modified_before": "2026-11-13", "limit": 5 }
```

```json
{
  "results": [
    { "id": "k3f9a2", "path": "Projects/Plan.md", "title": "Plan", "score": 11, "title_match": false,
      "modified_at": 1794441600000,
      "snippets": [ { "before": "Draft the ", "match": "spec", "after": "" } ],
      "best_block": { "address": { "heading_path": ["Plan", "Week 1"], "index": 0 }, "snippet": "Draft the spec" } }
  ]
}
```

### 4.4 `create_page`

`basa page create --title <t> [--content <md> | --content-file <path|->] [--parent <page>] [--tag <t>]... [--properties <json>] [--kind page|database] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `title` | string, non-empty after trimming, at most 500 characters | required | the file name comes from it; a name already taken gets a numeric suffix. The page's title stays the one given: when the file name differs from it (a suffix, or characters a file name drops), the file gets a `title:` key (FORMAT: a `title:` key, else the file base), so a second database row for one company is still titled by the company |
| `content` | Markdown string | empty | the body, written as supplied |
| `parent` | page reference | workspace root | the page's folder; a folder-only parent needs no file |
| `tags` | array of strings | none | written to the frontmatter |
| `properties` | object | none | only when `parent` is a database; values by property name, as in `update_row` (a computed property is `invalid`, `computed_property`) |
| `kind` | `page` or `database` | `page` | `database` makes a database with no properties and one table view. It needs the writer's schema grant (`schema_not_granted`, section 4.30), and cannot be a row of a database (`invalid`, `database_row`) |

No `base_revision`: the write has `base: None` and never replaces a file. A name taken by a concurrent
create is retried with the next numeric suffix by the door; the reply's `path` is where the page landed.
`exists` is returned only if no free name could be found. The new file gets a fresh 16-character `id:` as a
double-quoted scalar after the other keys (ID-2 to ID-4); an agent that creates a page can therefore address it
by id at once. In a sibling set where some page already has an effective order key, the new page gets
`between(greatest key in the set, open)` on **itself only**; a set is never rebalanced and provisional keys are never
promoted, so `create_page` is always a one-page write. In an
unkeyed set the new page gets no key.

```json
{ "title": "Notes", "content": "First note.", "parent": "Hn2-vP6q_Ld3sTe8", "tags": ["project"] }
```

```json
{
  "outcome": "applied",
  "path": "Projects/Notes.md",
  "revision": "35d0a5471d9df4c5d8c10acfb11f29aba488f68b0d7a0f341fe497b3a9b71ab1",
  "base": null,
  "noop": false,
  "cleared": [],
  "id": "Qk3_x9Lm-0aBcD2e", "id_persisted": true, "title": "Notes",
  "results": []
}
```

The file written is

```
---
tags:
  - project
id: "Qk3_x9Lm-0aBcD2e"
---
First note.
```

**Over-limit content (the same reply comes from `edit_page` and `append_to_page`).** The limit is LIM-2;
the size of the content in the example is illustrative:

```json
{ "title": "Big", "content": "<5,000,001 bytes of Markdown>" }
```

```json
{
  "outcome": "rejected",
  "path": "Big.md",
  "revision": null,
  "base": null,
  "noop": false,
  "cleared": [],
  "code": "over_limit",
  "message": "content is 5000001 bytes; the mapping reads at most 4000000 bytes",
  "detail": { "reason": "input_too_large", "argument": "content", "limit_bytes": 4000000, "actual_bytes": 5000001 },
  "hint": "Markdown is limited to 4,000,000 bytes per argument and per page file; split the content over more pages or blocks."
}
```

CLI exit 4. No file `Big.md` exists afterwards.

### 4.5 `edit_page`

`basa page edit <page> --base-revision <rev> (--ops <json> | --content <md> | --content-file <path|->) [--compact] [--resolves <name>]... [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Meaning |
|---|---|---|
| `page` | page reference, required | |
| `base_revision` | 64 hex, or `null` for a folder-only page; required | the `revision` of the version the caller read |
| `ops` | array of operations (section 3.5) | block operations |
| `content` | Markdown string | whole-body replacement; give `ops` or `content`, not both |
| `compact` | boolean, default false | shorten a successful whole-body replacement as described below |
| `resolves` | array of conflict copy names | copies of this page deleted if the write ends `applied` or `merged` |
| `on_conflict` | `copy` (default) or `reject` | what an overlap with a newer edit does: `copy` keeps the request as a conflict copy and replies `conflict`; `reject` writes nothing and replies `rejected` with code `conflict` (section 3.3). Unattended writers (a scheduled job, a bulk script, an agent nobody reviews) pass `reject`, read again and decide again |

**Compact edit.** With `--compact` or `"compact": true`, an `applied` whole-body replacement with no
warnings and no pending or cleared conflict copies returns exactly
`{ "outcome": "applied", "revision": <rev>, "noop": <boolean> }`. This includes `noop: true`, when
the body was already as requested. Block operations (`ops`) keep their `results`. Merges, conflicts,
rejections, errors, warnings, conflict resolution and replayed writes keep their full replies.

**Applied** (base equals the file's revision):

```json
{
  "page": "k3f9a2",
  "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "ops": [
    { "op": "replace",
      "target": { "heading_path": ["Plan", "Week 2"], "index": 0 },
      "markdown": "Ship the CLI and the MCP server." }
  ]
}
```

```json
{
  "outcome": "applied",
  "path": "Projects/Plan.md",
  "revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "noop": false,
  "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "results": [ { "block_id": null } ]
}
```

Only bytes `[132, 146)` of R1 changed.

**Merged.** The same request after another writer inserted `Budget is approved.` above the target (the
file is R3). The heading address is resolved against R1, the two hunks do not interact, and the edit
lands on the intended block:

```json
{
  "outcome": "merged",
  "path": "Projects/Plan.md",
  "revision": "90ff6715c714da4bc51c6608f0731438e78f71e79c5c78b44261fad679412607",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "against": "415fb05742e079dbb87fce94986926393795c9c54abbb636fa7d1a6b2c78e27c",
  "against_class": "coordinated",
  "noop": false,
  "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "results": [ { "block_id": null } ]
}
```

If R3 had been produced by another program overwriting the file and the writing process had observed it
(a running `basa mcp` server), `against_class` would be `"direct"`; a one-shot CLI process that did not
see the overwrite omits `against_class`. `outcome` is still `merged`: the merge is between the caller's change and the bytes now in the file, and says
nothing about how those bytes arrived.

**Conflict.** The same request after another writer changed the same paragraph to `Ship the CLI first.`
(the file is R5). The page is untouched. The incoming version, which is R2, is the copy:

```json
{
  "outcome": "conflict",
  "path": "Projects/Plan.md",
  "revision": "d56e9e5d5a82a127f47524422608b631ca7cc193ee4ab6e1f10034379a7259b7",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "against": "d56e9e5d5a82a127f47524422608b631ca7cc193ee4ab6e1f10034379a7259b7",
  "against_class": "coordinated",
  "noop": false,
  "cleared": [],
  "conflict": {
    "file": "Plan (conflict cli 2026-11-12 093015).md",
    "base_missing": false,
    "regions": [ { "unit": "blocks", "base": [5, 6], "ours": [5, 6], "theirs": [5, 6] } ]
  },
  "id": "k3f9a2", "id_persisted": true, "title": "Plan"
}
```

CLI exit 3. `against` equals `revision` here because the file was not changed. The caller reads
`Projects/Plan (conflict cli 2026-11-12 093015).md` (section 4.2), resolves, and writes again with
`base_revision` set to the page's `revision` and `"resolves": ["Plan (conflict cli 2026-11-12 093015).md"]`;
that write's reply then lists the name in `cleared`.

**Base not stored.** A write naming a revision the store does not hold (never handed out, or expired) is not
applied blind. (A stored revision that was first read from another page is not "not stored": it is
merged against like any base, section 3.2.) The reply is `conflict` with `against` and
`against_class` as above, `"base_missing": true`, `"regions": []`, and a copy that renders the request as
section 3.3 describes. Example: `"base_revision": "0000000000000000000000000000000000000000000000000000000000000000"`.

**`assign_id`** (`^id` targeting): the block is named by heading path, receives an id,
and later calls name it by id.

```json
{
  "page": "k3f9a2",
  "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "ops": [ { "op": "assign_id", "target": { "heading_path": ["Plan", "Week 2"], "index": 0 } } ]
}
```

```json
{
  "outcome": "applied",
  "path": "Projects/Plan.md",
  "revision": "388ee89e5eb4a072e06689176cfab39aed06d14b12d386332cb1c10a4dae5118",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "noop": false,
  "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "results": [ { "block_id": "q7x2k9mw" } ]
}
```

**Whole body.** `{ "page": "k3f9a2", "base_revision": "<R1>", "content": "# Plan\n\nRewritten.\n" }` replaces
every block. Against a concurrent edit to any block the replacement removes or changes it is a
`conflict`.

**A write that changes nothing.** The same `replace` sent with the text the block already has returns
`applied` with `"noop": true`, nothing written, and `revision` equal to `base`.

**Ambiguous alignment** (section 3.4). The same `replace` by heading path on a page whose section holds the
same sentence three times, after another writer inserted a fourth copy: the reply is `conflict` with
`conflict.regions: []`, `conflict.base_missing: false` and `"detail": { "reason": "ambiguous_alignment" }`; the
page is unchanged and the copy holds the incoming version.

**A write with a warning** (section 3.3). A write that resolves a conflict copy and commits, but whose copy
could not be deleted afterwards:

```json
{
  "outcome": "applied",
  "path": "Projects/Plan.md",
  "revision": "9b3e0c1f5d0a7e22c6a4d8b1f0e3a9c75d2b8e4f6a1c0d3e5b7f9a2c4d6e8f10",
  "base": "d56e9e5d5a82a127f47524422608b631ca7cc193ee4ab6e1f10034379a7259b7",
  "noop": false,
  "cleared": [],
  "warnings": ["cleanup"],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "results": [ { "block_id": null } ]
}
```

(The revision shown is illustrative.) The page is replaced; `Plan (conflict cli 2026-11-12 093015).md` is still
on disk and absent from `cleared`. Exit 0.

**Read-only page:**

```json
{
  "outcome": "rejected",
  "path": "Archive/Huge.md",
  "revision": "db45f9c71afae59439d85df1c52ecfa6edb038e0fcf0fb2a2a672c415ce448ef",
  "base": "db45f9c71afae59439d85df1c52ecfa6edb038e0fcf0fb2a2a672c415ce448ef",
  "noop": false,
  "cleared": [],
  "code": "read_only",
  "message": "the page is read-only (over_limit)",
  "detail": { "reason": "over_limit" },
  "id": "p8w3n6", "id_persisted": true, "title": "Huge",
  "hint": "Basa cannot safely edit this page (detail.reason says why). Tell the person; do not work around it."
}
```

Every other rejection has this shape; `code` and `detail` are in section 3.7.

### 4.6 `append_to_page`

`basa page append <page> --base-revision <rev> (--content <md> | --content-file <path|->) [--resolves <name>]... [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

Arguments: `page`, `base_revision`, `content` (non-empty Markdown), `resolves`, `on_conflict` (as in `edit_page`). It is `edit_page` with
`ops: [{ "op": "append", "markdown": <content> }]` and returns the same reply. A base behind the file
merges, so two appenders both succeed.

```json
{
  "page": "k3f9a2",
  "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "content": "## Week 3\n\nDemo."
}
```

```json
{
  "outcome": "applied",
  "path": "Projects/Plan.md",
  "revision": "d7db262399c50e9a46a71947cc96057ff0e647321cc47be409e585770fd22166",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "noop": false,
  "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "results": [ { "block_id": null } ]
}
```

(`results` has one entry, for the one `append` operation.) The page is not re-serialized: unchanged blocks keep their bytes.

### 4.7 `trash_page`

`basa page trash <page> --base-revision <rev> [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

Arguments: `page`, `base_revision`, `on_conflict` (with `reject`, a stale trash is `rejected` with code `conflict` and
`detail.why: "stale_trash"` instead of a `conflict` without a file). The door sends `Change::Trash`. Under the lock the core requires
`base` to equal the current file's revision, then moves the page's file and its subpage folder under
`.trash/`. The file's bytes, including its `id:`, are unchanged; no other file is modified.
Links to the page stay as written and no longer resolve. Its conflict copies move with the page, and they and the subpage folder take the name the page gets in `.trash/` (`A 2.md` has `A 2/`).
`untrash_page` (section 4.27) puts the page back, or a person restores it in the app or moves the file back. Subpages travel with the page
whatever their own revisions are; a write to one afterwards is `not_found`, and its content is in
`.trash/`.

Outcomes, all from the core contract:

| Case | Reply |
|---|---|
| `base` equals the current revision | `applied`; `path` is the new path in `.trash/`; `trashed_from` is the old one |
| the file's revision is not `base` | `conflict` with `conflict: { "file": null, "base_missing": false, "regions": [] }`, `against` and `against_class`; nothing moves. This is the one conflict without a copy: there is no incoming version to keep. A trash never merges |
| the file is absent (the page was deleted or moved since the read) | `rejected`, `not_found` (`detail.reason: "page"`); there is nothing to move and no copy to write |
| the page is a folder-only page (`path: null`, no file, hence no revision to name) | `rejected`, `invalid` (`detail.reason: "folder_only_page"`); trash its subpages one at a time. The app's `page.trash` does move a folder page, as a folder; the door does not |
| the page is read-only | `rejected`, `read_only`: the move is refused so that a page the core cannot read in full is never relocated by an agent |

Trash is a file move under the workspace lock, journaled as `deleted` at the old path and
`created` at the new one. It moves the file to a place the core chooses (`move_page` and `rename_page`, sections
4.25 and 4.26, move a page where the caller says). A failure after the move, such as the
directory fsync, is `applied` with `warnings` like any write (section 3.3).

```json
{ "page": "k3f9a2", "base_revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58" }
```

```json
{
  "outcome": "applied",
  "path": ".trash/Plan.md",
  "revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "base": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "noop": false,
  "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "trashed_from": "Projects/Plan.md"
}
```

The path inside `.trash/` follows FORMAT.md ("Files and layout"): the file name directly under `.trash/`, a numeric suffix on
a name collision, descendants inside the moved directory. Pages in `.trash/` are in no sibling set (IMP-3) and are
not addressable (section 3.1).

### 4.8 `todays_note`

`basa page today [--date YYYY-MM-DD] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `date` | `YYYY-MM-DD` | today in the machine's local time zone | the day to open or create (lets a caller name the day without controlling the clock) |

Opens the daily note for the day, creating the journal page and the note if they do not exist. The rules are
FORMAT.md's DAY-1 to DAY-8:

- the date is `date`, or the device's local calendar date; it must be a real Gregorian date, else `invalid`
  (`bad_date`) (DAY-1);
- the journal is the root page with `kind: journal`; the note is `<journal folder>/<YYYY-MM-DD>.md` (DAY-2, DAY-3). Its
  `title` is the long form of the date (`Thursday, November 12, 2026`); `daily_date` carries the date itself. Creating a
  page is its first write, so the note's file is the `id:` line alone between the frontmatter fences, the body is empty,
  and the reply has `id_persisted: true`;
- a missing journal is created first as `Journal.md` holding `kind: journal` and an `id:` (ID-4: the `id:` line
  after the last key), or under `Journal 2.md` and so on with `title: Journal` when the name is taken (DAY-7);
- a call for a day that has a note returns it and writes nothing, so two calls, or two concurrent callers, make
  one file (DAY-8). The journal and the note are each created under the lock after re-checking that they
  do not exist: a concurrent caller finds the journal and the note the first one made, so there is never a
  second journal or a second note for one day. Creation is a write with `base: None`; a loser of a race gets
  `exists` from the core and the door returns the note that won.
- a daily note needs no order key: dated siblings sort by date, so `todays_note` never writes a key and is
  always a one-page write (plus the journal's creation, which is its own write, parent first).

The reply is the `read_page` reply (`format: "markdown"`) plus `created`. 

```json
{ "date": "2026-11-12" }
```

```json
{
  "id": "Zr8_hT2k-QpL4wXa", "id_persisted": true, "path": "Journal/2026-11-12.md", "title": "Thursday, November 12, 2026",
  "kind": "page",
  "created": true,
  "revision": "3d12833bcae63d8bb1d6b777cbbeca23eefb2bb4efb3cda7e2400736e0a8b0cc",
  "class": "coordinated",
  "current": true,
  "read_only": null,
  "parent": { "id": "Bw5-nM1c_Ye7uJ0s", "id_persisted": true, "path": "Journal.md", "title": "Journal", "kind": "journal" },
  "tags": [], "properties": {}, "extra": {}, "daily_date": "2026-11-12", "conflict_copies": [],
  "content": ""
}
```

The note's file is exactly `---`, `id: "Zr8_hT2k-QpL4wXa"` and `---`;
`Journal.md` is `---`, `kind: journal`, `id: "Bw5-nM1c_Ye7uJ0s"`, `---`. A second call returns `created:
false` and the same revision.

### 4.9 `list_rows`

`basa db rows <database> [--view <v>] [--filter <json>] [--sort <json>] [--group-by <property>] [--aggregate <json>] [--limit N] [--offset N] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `database` | database reference | required | a page of kind `database`, else `invalid` (`not_a_database`); accepts a page reference or a unique exact database title as in 4.19 |
| `view` | view id or name | none | apply that saved view's filters and sorts first |
| `filter` | array of `{ "property", "op", "value" }` | none | all must match; `property` is a property name or `title`; `op` is `contains`, `notContains`, `is`, `isNot`, `empty`, `notEmpty`, `gt`, `lt`, `checked`, `unchecked` |
| `sort` | array of `{ "property", "dir": "asc" or "desc" }` | the view's, else sibling order | |
| `group_by` | property name | none | group by a select, multi-select, checkbox, or formula that declares a checkbox result |
| `aggregate` | array of `{ "property", "fn" }` | none | calculations over the filtered rows before paging, and within each group if grouped |
| `limit` | integer 1 to 200 | 50 | |
| `offset` | integer ≥ 0 | 0 | |

Reply: `database` (page fields), `properties` (the schema, below), `total` (rows after filtering) and
`rows`: each has the page fields and `values`. **A row carries no
`revision`** (a reply that lists pages carries none, section 3.2). To change a row, `read_page` it, then
`update_row` with that revision.

**Grouping and calculations.** Resolve a property name exactly, then ignoring ASCII case, as for
filters. `aggregate` also accepts `title`. An unknown name is `invalid` (`detail.reason:
"unknown_property"`); `detail.allowed_properties` lists the names available to that argument.
An existing property that cannot be grouped is `invalid` (`not_groupable`).

`aggregate` accepts `count` (all rows), `count_values` (each non-empty value, counting each item
of a list), `sum`, `min`, `max`, `avg`, `earliest` and `latest`. The core applies the table
footer's type rules: for example, `sum` on text is `invalid` (`bad_argument`) and numeric functions
work on numeric formula and rollup results. Date calculations use the earliest start and latest end
(or start if there is no end). Values are numbers, date strings (UTC date and minute for created
or edited times), or `null` when empty. Over no rows, counts are `0` and the other results are
`null`; `sum` over numeric cells with rows but no numeric values is `0`.

With `group_by`, the reply adds `groups: [{ "key", "label", "color", "hidden", "count", "rows",
"aggregates" }]`. `key` is a stored option id, `"true"` or `"false"` for a checkbox, or `null` for
unassigned rows. The core emits empty groups and can put a multi-select row in several groups.
A saved view's group order and hidden flags apply when it groups on the requested property;
hidden groups remain in the reply. `limit` and `offset` apply to the flat `rows` array after
filtering and sorting, not to each group. Each group's `rows` contains only the ids on that page
that belong to the group. `total`, group `count`, and all calculations are over the entire
filtered set (or the entire group), regardless of paging. The overall and per-group `aggregates`
arrays contain `{ "property", "fn", "value" }` in request order, with canonical property names;
they are empty when grouping without calculations. With `aggregate` alone, only the overall
`aggregates` key is added. With neither argument, neither key appears.

`values` is keyed by property **name**, the key used in the row's frontmatter (FORMAT.md). Forms: `text`
and `url` strings; `number` numbers; `checkbox` booleans (false when the key is absent: a false value is not written); `select` the option name; `multiSelect` an array of option names; `date`
`YYYY-MM-DD`; `relation` an array of link targets. An empty value is `null`.

**Computed properties.** A property the database computes is filled in each row
when the door reads it, as the editor shows it, over the whole workspace (one evaluation context, DB-9) and for
the machine's local day:

- `formula`: its value, or `{ "error": "<message>" }` when it does not evaluate. `created` and `edited`: the
  time as `YYYY-MM-DD HH:MM` in UTC.
- `rollup`: the function's result over the rows its relation leads to (DB-10). A number for the counts, sums
  and percentages (a percentage is 0 to 100); a date as text (`YYYY-MM-DD`) for `earliest` and `latest`, and a number of days for `dateRange`; for
  `showOriginal` an array of the texts. An empty set gives `null`, except that the counts are `0`.
- a reverse relation (the other side of a relation, `relation.reverseOf`): an array of link texts of the rows
  of the source database that link to this row, each resolving to that row by DB-7 (the title when it is
  unique in the database, else the path without `.md`). A forward relation is an array of the link texts the row
  holds. A rollup that goes through a reverse relation reads these rows in the same way.
- a `button`: always `null`. A button has no value and runs only when someone clicks it in the app.

`page read` of a row gives its `properties` with the same cells.

A schema entry in `properties` has `id`, `name`, `type` (the types of section 4.10, which are `text`,
`number`, `select`, `multiSelect`, `date`, `checkbox`, `url`, `relation`, `formula`, `created`, `edited`,
`rollup`, `button`), `options` (option names), `option_details` (the same options as `{ "id", "name",
"color" }` in schema order), `computed` (`true` for a formula, created, edited, rollup, button or
reverse relation: the door refuses to write it) and, when the property has them:

| Key | When | Content |
|---|---|---|
| `formula`, `result` | a formula is defined | the expression as written and its declared result type |
| `number_format`, `currency`, `decimals` | a number format is set (DB-11) | `number`, `commas`, `percent` or `currency`; the ISO 4217 code; digits after the point. Display only: `values` carries the stored number, so a value of `0.25` with `percent` is shown by the app as `25%` |
| `date_format`, `description` | one is set | the date property's display pattern; the property's description text. Set with `add_property` and `update_property` (section 4.30) |
| `button` | a button property | the button's `{ "label", "actions" }` as stored (FORMAT "Button block") |
| `relation` | a relation | `database` (title) and `database_id` of the target; `partner_id` and `partner` (name) of the other side when paired; `reverse_of` also gives the name on the reverse side; `limit` |
| `rollup` | a rollup | `relation` (the relation property's name), `property` (a property name of the other database, or `title`) and `function` |

The tracker used in the example: `Job Tracker.md` (id `t2b8e5`, kind `database`) with properties Status
(select: Applied, Interview, Offer, Rejected), Company (text) and Applied (date), and a row
`Job Tracker/Acme Platform Engineer.md` with revision
`46b64a9ea6fbac9bfce7dcd6e80a842853220b8d37f3cb6cd1ff6385cbb57258`:

```
---
id: r7c4d1
Status: Applied
Company: Acme
Applied: 2026-10-30
---
# Acme Platform Engineer
```

```json
{ "database": "t2b8e5", "filter": [ { "property": "Status", "op": "is", "value": "Applied" } ], "limit": 10 }
```

```json
{
  "database": { "id": "t2b8e5", "id_persisted": true, "path": "Job Tracker.md", "title": "Job Tracker", "kind": "database" },
  "properties": [
    { "id": "status", "name": "Status", "type": "select", "computed": false,
      "options": ["Applied", "Interview", "Offer", "Rejected"], "option_details": [
        { "id": "applied", "name": "Applied", "color": "blue" },
        { "id": "interview", "name": "Interview", "color": "yellow" },
        { "id": "offer", "name": "Offer", "color": "green" },
        { "id": "rejected", "name": "Rejected", "color": "red" }
      ] },
    { "id": "company", "name": "Company", "type": "text", "computed": false, "options": [], "option_details": [] },
    { "id": "applied-date", "name": "Applied", "type": "date", "computed": false, "options": [], "option_details": [] }
  ],
  "total": 1,
  "rows": [
    { "id": "r7c4d1", "id_persisted": true, "path": "Job Tracker/Acme Platform Engineer.md",
      "title": "Acme Platform Engineer", "kind": "page",
      "values": { "Status": "Applied", "Company": "Acme", "Applied": "2026-10-30" } }
  ]
}
```

### 4.10 `update_row`

`basa db update-row <row> --base-revision <rev> --properties <json> [--resolves <name>]... [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Meaning |
|---|---|---|
| `row` | page reference, required | a direct child of a database, else `invalid` (`not_a_row`) |
| `base_revision` | 64 hex, required | the revision `read_page` returned for the row |
| `properties` | object, non-empty | property name to new value; `null` clears; names not given are untouched |
| `resolves` | array of names | as in `edit_page` |
| `on_conflict` | `copy` or `reject` | as in `edit_page` |

Rules:

- Names match the schema exactly, then case-insensitively (FORMAT.md). A name that matches none is `invalid`
  (`unknown_property`); `id` and `order` are `invalid` (`managed_key`). The call never adds, renames or
  retypes a property: those live in the database page. Two names that resolve to one property (`Company` and
  `company`) are `invalid` (`duplicate_property`, with `detail.property`) and nothing is written, so the value
  written never depends on key order. The same holds for `create_row` and `upsert_row`.
- A `select` value must equal an option name, matched case-insensitively and written with the option's
  spelling; otherwise `invalid` (`unknown_option`) with `detail.name`, `detail.type`, `detail.value` (the name
  given) and `detail.options` (every allowed name); `message` names the property, the value and the options.
  A `multiSelect` value is an array of option names. Adding an option means editing the database page, which `update_property` does for a writer with the schema grant
  (section 4.31).
- Value forms are those of section 4.9; `checkbox` `false` removes the key (the on-disk convention). A wrong
  type is `invalid` (`bad_value`).
- A property the database computes is never written: a formula, created, edited, rollup, button or reverse
  relation (`computed: true` in the schema of `list_rows`) is `invalid` with `detail.reason`
  `computed_property`, `detail.name` and `detail.type`, whatever the value (also `null`), and nothing is
  written. `hint` says what to do instead: for a reverse relation it names the forward property and its
  database (`detail.forward_property`, `detail.forward_database`: "set Project on rows of Tasks instead"),
  because links live only on the forward side (DB-8). The same refusal applies to `create_page` with
  `properties`. `edit_page` and `append_to_page` take no properties and never touch the frontmatter.
- A database with sub-items (`subItems`, DB-15) refuses a parent that would make a cycle: setting the parent
  property of a row to the row itself or to one of its sub-items, at any depth, is `invalid` with
  `detail.reason` `sub_item_cycle`, `detail.name` (the parent property) and `detail.value` (the link). Each
  link is resolved by DB-7 first; a link that resolves to nothing is written as it is.
- The change is a `FrontmatterPatch`: only the row's frontmatter changes, in place, so other keys,
  comments and order stay. The body is untouched.
- The merge unit is the top-level key. Two writers who change different keys merge; the same key
  changed on both sides is a `conflict` with a `frontmatter` region naming it. Nothing merges inside a
  value.
- A patch that asks for the value its `base_revision` already holds, while the page has since changed that
  key to another value, is a `conflict` too (region `frontmatter:<key>`, `ours` the same range as `base`),
  never an `applied` or `merged` reply with `noop: true`: the request would otherwise vanish without a trace,
  as when a second edit of one property, built on the revision of the first, sets it back. It applies to every
  frontmatter patch: `update_row` and `update_page_tags`. Asking for the value the page has now is a `noop`.

```json
{
  "row": "r7c4d1",
  "base_revision": "46b64a9ea6fbac9bfce7dcd6e80a842853220b8d37f3cb6cd1ff6385cbb57258",
  "properties": { "Status": "Interview" }
}
```

```json
{
  "outcome": "applied",
  "path": "Job Tracker/Acme Platform Engineer.md",
  "revision": "9c0c54e352b63ad26951d6336b834ad83216adcac134a82a1b13c522db8c9924",
  "base": "46b64a9ea6fbac9bfce7dcd6e80a842853220b8d37f3cb6cd1ff6385cbb57258",
  "noop": false,
  "cleared": [],
  "id": "r7c4d1", "id_persisted": true, "title": "Acme Platform Engineer",
  "properties": { "Status": "Interview", "Company": "Acme", "Applied": "2026-10-30" }
}
```

`properties` in the reply is the row's values after the write, present only for `applied` and `merged`.

### 4.10a `update_page_tags`

`basa page tags <page> --base-revision <rev> --mode add|remove|set [--tag <tag>]... [--resolves <name>]... [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Meaning |
|---|---|---|
| `page` | page reference, required | any page that has a file; a folder-only page is `invalid` (`folder_only_page`) |
| `base_revision` | 64 hex, required | the revision `read_page` returned, or the page's last write returned |
| `mode` | `add`, `remove` or `set`, required | `add` puts the tags in; `remove` takes them out; `set` makes the list exactly `tags` |
| `tags` | array of strings (`--tag` repeated) | tags as `create_page` takes them: letters, digits, `_`, `-` and `/`, not all digits, at most 100 characters, a leading `#` accepted. A tag that does not read as one is `invalid` (`bad_argument`). `add` and `remove` need at least one; `set` with none clears the list |
| `resolves` | array of names | as in `edit_page` |
| `on_conflict` | `copy` or `reject` | as in `edit_page` |

Rules:

- Only the page's frontmatter `tags:` changes, as a `FrontmatterPatch`: other keys, comments, order and the body
  keep their bytes. The tags written as `#tag` in the text are not the frontmatter's and are never touched, so a page can
  still carry a tag it was asked to lose; `tags` in the reply says what the frontmatter holds.
- The new list is worked out from the tags of **`base_revision`**, not from the file as it is now, so the merge sees what
  the caller changed and nothing else. A `base_revision` that is not stored is `not_found`
  (`detail.reason: "revision"`): read the page again.
- `add` appends the tags that are absent, after the existing ones, in the given order. `remove` drops the given tags.
  Tags match ignoring case, and the spelling of the first occurrence stays. A list that ends up empty removes the key.
  A `tag:` key (read only while `tags:` is absent) is removed in the same write when the list changes, so it
  cannot bring a removed tag back. A list that comes out as it went in changes no byte: the reply is `applied` with
  `noop: true`.
- The merge unit is the key (as `update_row`): a writer who changed another key merges; two writers who both changed
  `tags` conflict, with a `frontmatter` region whose `key` is `tags`.

```json
{
  "page": "Projects/Plan.md",
  "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "mode": "add",
  "tags": ["project", "q4"]
}
```

The reply is the outcome of section 3.3 plus `tags`, the frontmatter tags after the write, present only for `applied`
and `merged`.

### 4.11 `list_tags`

`basa tags --workspace <dir>`. No arguments. Tags come from frontmatter and inline `#tags`, counted over pages that are not
trashed or archived, in tag order. The reply gives `count` only, because a workspace with a common tag would otherwise
return thousands of page ids. The pages of a tag are `search_pages` with `#tag` (a page tagged `a/b` also matches
`a`).

```json
{ "tags": [ { "tag": "project", "count": 2 }, { "tag": "project/garden", "count": 1 } ] }
```

### 4.12 `get_graph`

`basa graph [--tags bool] [--hierarchy bool] [--orphans bool] [--focus <page>] [--depth N] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `tags` | boolean | false | add tag nodes and links |
| `hierarchy` | boolean | false | add parent to child links |
| `orphans` | boolean | true | with `false`, drop **nodes** of degree 0; links stay when both ends remain |
| `focus` | page reference | none | keep only nodes within `depth` links of this page |
| `depth` | integer 1 to 5 | 1 | applies only with `focus` |

`depth` takes effect only when `focus` is set, so the two go together. Node and link fields are in `snake_case`: page
nodes have `id` equal to the page id and `page_id` set; tag nodes have `id` `#<lowercase tag>` and `page_id: null`;
`group` is the top-level page the node sits under; `degree` counts links before filtering; link `kind` is `link`,
`child` or `tag`.

```json
{ "tags": false, "hierarchy": false, "orphans": false }
```

```json
{
  "nodes": [
    { "id": "k3f9a2", "label": "Plan", "kind": "page", "page_id": "k3f9a2", "degree": 1, "group": "k3f9a2" },
    { "id": "Qk3_x9Lm-0aBcD2e", "label": "Notes", "kind": "page", "page_id": "Qk3_x9Lm-0aBcD2e", "degree": 1, "group": "Qk3_x9Lm-0aBcD2e" }
  ],
  "links": [ { "source": "k3f9a2", "target": "Qk3_x9Lm-0aBcD2e", "kind": "link" } ]
}
```

### 4.13 `page_history`

`basa page history <page> --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | |

Lists the versions of a page whose bytes can still be read, newest first, the current file first. Reply: the page fields of section 3.1, then `versions`, each:

| Field | Meaning |
|---|---|
| `revision` | the version's revision; valid for `read_page.revision`, `page_diff` and `restore_page` |
| `t_ms`, `time` | Unix milliseconds and the same instant as UTC `YYYY-MM-DDTHH:MM:SSZ`: when the journal recorded the write, or for a snapshot when the version was replaced |
| `writer` | the writer of the journal record; empty for a snapshot and for a file written directly |
| `source` | `current` (the file now), `change` (a revision the journal records a coordinated write produced) or `snapshot` (history snapshot of bytes a later write replaced) |
| `kind` | the journal's `applied`, `merged` or `created`; `snapshot`; or `direct` for a current file no journal record accounts for |

A folder-only page has `versions: []`. A page that is not found is `not_found`. The history keeps a snapshot about every 10 minutes, 50 per page, and the base store keeps revisions 30 days, so an
old version can be gone; only readable versions are listed.

```json
{
  "id": "k3f9a2", "id_persisted": true, "path": "Projects/Plan.md", "title": "Plan", "kind": "page",
  "versions": [
    { "revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58", "t_ms": 1794638141520,
      "time": "2026-11-14T06:35:41Z", "writer": "claude", "source": "current", "kind": "applied" },
    { "revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9", "t_ms": 1794638141501,
      "time": "2026-11-14T06:35:41Z", "writer": "", "source": "snapshot", "kind": "snapshot" }
  ]
}
```

### 4.14 `page_diff`

`basa page diff <page> --from <rev> [--to <rev>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | |
| `from` | 64 hex | required | the older revision, from `page_history` or one a read or write handed out |
| `to` | 64 hex | the current file | the newer revision |

Compares the bytes of two versions of one page with the core's `diff_pages`. Reply: the page fields, `from`,
`to` (the current file's revision when `to` was omitted), and:

| Field | Meaning |
|---|---|
| `identical` | `true` when the two versions are the same bytes |
| `frontmatter` | the changed keys: `{ "key", "old", "new" }`, the YAML value text, `null` when the key is absent on that side |
| `hunks` | the body as a line diff with 3 lines of context: `{ "old_start", "new_start", "lines" }`, line numbers 1-based within the body |

Each of `lines` is `{ "kind": "context" | "added" | "removed", "text", "changed" }`, where `changed` lists the
`[start, end)` UTF-16 offsets inside `text` of the words that differ (empty for context lines and for a line
with no counterpart). A revision that is not a version of the page is `not_found` with `detail.reason:
"revision"` and `detail.argument` `from` or `to`.

```json
{
  "id": "k3f9a2", "id_persisted": true, "path": "Projects/Plan.md", "title": "Plan", "kind": "page",
  "from": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "to": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "identical": false,
  "frontmatter": [],
  "hunks": [ { "old_start": 9, "new_start": 9, "lines": [
    { "kind": "context", "text": "", "changed": [] },
    { "kind": "context", "text": "## Week 2", "changed": [] },
    { "kind": "context", "text": "", "changed": [] },
    { "kind": "removed", "text": "Ship the CLI.", "changed": [] },
    { "kind": "added", "text": "Ship the CLI and the MCP server.", "changed": [[12, 31]] }
  ] } ]
}
```

### 4.15 `restore_page`

`basa page restore <page> --revision <rev> [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | |
| `revision` | 64 hex | required | the version to put back, from `page_history` |
| `on_conflict` | `copy` or `reject` | `copy` | as in `edit_page`, for a write that lands between the restore's read of the current file and its locked write and overlaps it |

A whole-page write: the version's bytes replace the file, as `Change::Replace` based on the revision the
file has now, by the process's writer, with `snapshot: Always` so the version it replaces stays in the history
and the restore can itself be undone. There is no `base_revision`: the call names the version it wants and
replaces whatever is current, so read `page_diff` first. The reply is the outcome of section 3.3 without
`results`; restoring the bytes the file already has is `applied` with `noop: true`. A revision that is not
a stored version of the page is `rejected` with `code: "not_found"`; a read-only page is `read_only`; a folder-only
page is `invalid` (`folder_only_page`). The restore reads the current file and then writes under the workspace lock: a
write of another process in between merges as any write does, and one that overlaps is a `conflict` with a copy,
or with `on_conflict: "reject"` a `rejected` with code `conflict` and no copy. A version whose properties or views differ
from the database's current ones, or that would turn a page into a database or back, needs the grant of section 4.30.

```json
{
  "outcome": "applied", "path": "Projects/Plan.md",
  "revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "base": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "noop": false, "cleared": [], "id": "k3f9a2", "id_persisted": true, "title": "Plan"
}
```

### 4.16 `sync_hold`

`basa sync hold --reason <text> [--minutes <n>] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `reason` | text, not blank | required | what the job is; the person sees it while sync is paused |
| `minutes` | integer 1 to 60 | 15 | when the hold expires |

Pauses this device's sync for a job: `<state>/sync/hold.json` is written under the
cycle lock, so when the call returns no cycle is running, and none runs in either direction until the hold is
released. The pages keep the revisions the agent read, and the job reaches the hub in one push. The holder is the
process's writer. Taking it again extends the holder's own hold: new `reason` and expiry, the same `taken_ms`.
When an agent should take one (a job of more than about 20 writes, or one to be reviewed first) is `docs/agent-guide.md`
section 13, rule 4.

```json
{ "hold": { "holder": "claude", "reason": "Import 40 rows", "taken_ms": 1796025600000,
            "expires_ms": 1796026500000, "expired": false } }
```

Another writer's hold, or an expired one, is `lock_timeout` with `detail.reason: "held"` and `detail.hold`; an
expired hold keeps sync paused and only the person releases it (`basa sync --release true`). A cycle that kept the
lock for 10 s is `lock_timeout` with `detail.reason: "cycle_running"`. The hub's door answers `invalid` with
`detail.reason: "not_supported"`.

### 4.17 `sync_release`

`basa sync release [--writer <w>] --workspace <dir>`

No arguments. Releases the writer's own hold before it expires and returns it as `released`, or
`{ "released": null }` when nothing was held. Another writer's hold and an expired hold are refused as in 4.16.

### 4.18 `add_attachment`

`basa file add <name> (--content <text> | --content-file <path|->) [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `name` | text | required | the file name with its extension and no folder, for example `dashboard-2026-11-30.html` |
| `content` | text | required | the file's UTF-8 text, 1 to 4,000,000 bytes (the `over_limit` of section 3.6) |

Stores the text as a new file under `attachments/` (for example an agent's HTML dashboard) through
`Vault::store_attachment`, the app's own attachment write: under the workspace lock, atomically, journaled under the
writer. It never replaces a file: a taken name gets a number before the extension (`dashboard 2.html`), as the
app's attachments do. On the hub the writer is the token's name, so the manifest's `by` and the git commit name it.

```json
{ "path": "attachments/dashboard-2026-11-30.html", "name": "dashboard-2026-11-30.html", "size": 243460,
  "revision": "<sha-256 of the content>" }
```

Link the file from a page with a relative Markdown link to `path`, with `edit_page` or `append_to_page`: from
`Work/Job Applications.md` that is `[Dashboard](../attachments/dashboard-2026-11-30.html)`. The app's Inbox lists
pages only (`agent_changes`), so that page edit, not the file, is what the person sees there and can revert; a
revert removes the link and leaves the file.

Errors: `invalid` with `bad_argument` (`argument: name`) for an empty name, a folder (`/` or `\`), a leading dot,
or a name the workspace would store as a page: `.md` or `.canvas`, judged on the stored name after its extension is
cleaned (`x.m-d` would be stored as `x.md`); this holds for every caller of `Vault::store_attachment`, the app
included. Also (`argument: content`) for empty content; `over_limit` for content over
4,000,000 bytes; `lock_timeout` with `detail.reason: "vault_lock"` when the workspace's lock was not taken. Nothing is
stored on any error.

### 4.19 `describe_database`

`basa db describe <database> --workspace <dir>`

| Argument | Type | Meaning |
|---|---|---|
| `database` | database reference, required | a database page's id, workspace-relative `.md` path, or unique exact title |

Id and path references take precedence over titles; inputs ending in `.md` are always paths.
A title shared by multiple databases is `invalid` (`ambiguous_database`); use the id or path.
A reference to a non-database page is `invalid` (`not_a_database`).

The reply contains `database` (page fields), `properties` (the same ordered schema as `list_rows`)
and `views` (all saved views in order). No rows, revisions or writes are involved. Each view has
`id`, `name`, `type`, `filters`, `sorts`, `groupBy`, and `hidden`. The reply preserves stored
property and option ids in the view, including `title` for the title column. When set, `filterMode`
combines the filters, `subGroupBy` names a board's lanes, `properties` names the shown columns in
order (excluding the title and overriding `hidden`), and `widths` maps property ids to stored
widths. Group order, hidden groups, and other view settings are returned under their stored names.

For example, `{"database":"Projects.md"}` could return:

```json
{
  "database": {"id":"projdb","id_persisted":true,"path":"Projects.md","title":"Projects","kind":"database"},
  "properties": [
    {"id":"budget","name":"Budget","type":"number","options":[],"option_details":[],
     "computed":false,"number_format":"currency","currency":"KRW"}
  ],
  "views": [
    {"id":"table","name":"Projects","type":"table","filters":[],"sorts":[],"groupBy":null,
     "dateProp":null,"hidden":[],"properties":["budget"],"widths":{"budget":120}}
  ]
}
```

### 4.20 `create_row`

`basa db create-row <database> --properties <json> [--title <t>] [--content <md> | --content-file <path|->] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `database` | page reference, required | | a page of kind `database`, else `invalid` (`not_a_database`) |
| `properties` | object, required | | property name to value, as in `update_row` (section 4.10); `{}` makes a row with no values; `null` entries write nothing on a new row |
| `title` | string, 1 to 500 characters after trimming | `Untitled` | the row's title and, as in `create_page`, its file name (a taken name gets a number and the file a `title:` key) |
| `content` | Markdown string | empty | the row's body, written as supplied |

The row is created by the path `create_page` takes with a database as `parent`: the same file layout, fresh
`id:`, order key, numbering of a taken name, `over_limit` for oversize `content` and `base: None`, so
the call never replaces a file and never conflicts. It takes no `base_revision`, `on_conflict` or `resolves`.

Every value is converted by the rules of `update_row` before any file is written; a property the database
computes is `invalid` (`computed_property`), as in `update_row`. A refusal names what was wrong, and nothing is
written:

- `unknown_option` (a `select` or `multiSelect` value that is no option name): `message` is
  `Status has no option "Offr"; the options are Applied, Interview, Offer, Rejected`; `detail` has `name` (the
  property), `type`, `value` (the name given) and `options` (all names allowed, in schema order).
- `bad_value`: `message` is `Fit Score takes a number, not "high"`; `detail` has `name`, `type`, `value` (as
  given) and `expected` (`a number`, `a date YYYY-MM-DD`, `an array of option names`, and so on).
- `unknown_property`: `message` lists the database's property names, and `detail.properties` holds them.

These details, `detail.value`, `detail.type`, `detail.expected` and `detail.properties`, are present in the
refusals of `update_row`, `create_page` with `properties`, and `upsert_row` too.

Reply: the outcome of `create_page` (section 4.4, `results` included) and, when the row landed, `properties`:
the row's values by property name as the file holds them, the same key and cells as `update_row`'s reply. A
refusal is `rejected` with `code` `invalid`, CLI exit 2.

```json
{
  "database": "t2b8e5",
  "title": "Globex Platform Engineer",
  "properties": { "Company": "Globex", "Status": "applied", "Applied": "2026-12-01" },
  "content": "Referred by Kim."
}
```

```json
{
  "outcome": "applied",
  "path": "Job Tracker/Globex Platform Engineer.md",
  "revision": "0d6c1b47f2e5a8d39c4b7a6e1f08d25b93a4c6e7f1b2d3a49586c7d8e9f0a1b2",
  "base": null,
  "noop": false,
  "cleared": [],
  "id": "Wq4_x2Nm-9aBcD7e", "id_persisted": true, "title": "Globex Platform Engineer",
  "results": [],
  "properties": { "Status": "Applied", "Company": "Globex", "Applied": "2026-12-01" }
}
```

A refusal, with no file written:

```json
{
  "outcome": "rejected",
  "path": "Untitled.md",
  "revision": null,
  "base": null,
  "noop": false,
  "cleared": [],
  "code": "invalid",
  "message": "Status has no option \"Offr\"; the options are Applied, Interview, Offer, Rejected",
  "detail": { "reason": "unknown_option", "name": "Status", "type": "select", "value": "Offr", "options": ["Applied", "Interview", "Offer", "Rejected"] },
  "hint": "Choose one of detail.options. A row call never adds an option; update_property does, for a writer the person granted schema changes."
}
```

### 4.21 `upsert_row`

`basa db upsert-row <database> --match <json> --properties <json> [--title <t>] [--content <md> | --content-file <path|->] [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `database` | page reference, required | | a page of kind `database`, else `invalid` (`not_a_database`) |
| `match` | `{ "property", "value" }`, required | | `property` is a property name (exactly, then ignoring case) or `title`; a computed property is `invalid` (`computed_property`). `value` is a non-empty string or a number; anything else is `invalid` (`bad_argument`, `argument: match`) |
| `properties` | object, required | | as in `create_row`; `null` clears a value; `{}` is allowed |
| `title` | string, 1 to 500 characters after trimming | see below | |
| `content` | Markdown string | none | see below |
| `on_conflict` | `copy` or `reject` | `copy` | as in `edit_page`, for the update of an existing row |

**Finding the row.** A row matches when it passes the `list_rows` filter `{ "property": <match.property>, "op": "is",
"value": <match.value> }`, evaluated by the same code with the same value comparison (a `select` and a date
compare ignoring case, a `text` value compares as a whole, ignoring case, a number compares as a number, `title`
compares the row's title ignoring case). The two calls therefore agree, and `list_rows` with that filter shows
the rows `upsert_row` sees. Trashed pages are not rows.

**No row matches: create.** The row is made as `create_row` makes it, with the match property set to the match
value (spelled as the schema spells the property) unless `properties` names that property itself. `title` is the
row's title; left out, it is the match value when the match is on `title`, else `Untitled`. `content` is the body.
The reply is `create_row`'s with `created: true`.

**One row matches: update.** The values of `properties`, converted as in `create_row`, are compared with the
row's file:

- a value counts as equal when its frontmatter form equals what the file stores: a cleared value and an absent
  key are equal, and `1` and `1.0` are; a select value in other letters than the option's is not equal, so
  the write fixes the spelling;
- `title` counts as equal when it is the row's title; otherwise it is written as the row's `title:` key;
- `content` counts as equal when it is the row's body, ignoring line endings and trailing newlines. A body is
  never rewritten by `upsert_row`: different `content` is `rejected`, `code` `invalid`, `detail.reason`
  `content_on_update`, and nothing is written, not even the properties. To change a body, use `edit_page`. This
  keeps a repeated call that sends the same `content` a `noop`, and never overwrites notes a person wrote.

When any value differs, only the differing keys are written, as one `FrontmatterPatch` whose `base` is the
row's revision read in the same call, so the write is `applied` (or `merged` when another writer changed a
different key between that read and the write), never stale; `on_conflict` decides only a race on one key. The
reply is `update_row`'s (`properties` included) and `created: false`.

When no value differs, nothing is written: the reply is `applied`, `noop: true`, `base` and `revision` both the
row's current revision, `properties` the row's values, `created: false`. The workspace's files and the write journal are
as before, so a replayed call, or a job that runs twice, leaves no trace.

**Two or more rows match: refuse.** `rejected`, `code` `invalid`, `detail.reason` `ambiguous_match`,
`detail.property`, `detail.value` and `detail.candidates`: `[{ "id", "path", "title" }]` for each matching row in
sibling order. `path` of the reply is the database page's. Nothing is written; the caller picks a row and calls
`update_row`, or matches on a property that separates them. CLI exit 2.

**A call that changes its own match value: refuse.** When `properties` sets the match property, or `title` is given
for a match on the title, to a value other than `match.value`, the reply is `rejected`, `code` `invalid`,
`detail.reason` `match_conflict`, with `detail.property`, `detail.value` (the match value) and `detail.given`.
Nothing is written. Without this rule a repeated call would find no row with the old value and create a new row
each time. A value the match still finds is allowed: a string equal to `match.value` ignoring letter case (the `is`
filter ignores case), so a call may correct the case, or the same number. Anything else is refused, an array or
`null` included, even where the `is` filter on a multiSelect would still find the row. CLI exit 2.

The match is decided on the workspace's index and the update on the row's file read in the same call. A row another
process created a moment earlier may not be seen by a long-running `basa mcp` until its watcher reports it, as
for `list_rows`.

```json
{
  "database": "t2b8e5",
  "match": { "property": "Company", "value": "Acme" },
  "properties": { "Status": "Interview" }
}
```

```json
{
  "outcome": "applied",
  "path": "Job Tracker/Acme Platform Engineer.md",
  "revision": "9c0c54e352b63ad26951d6336b834ad83216adcac134a82a1b13c522db8c9924",
  "base": "46b64a9ea6fbac9bfce7dcd6e80a842853220b8d37f3cb6cd1ff6385cbb57258",
  "noop": false,
  "cleared": [],
  "id": "r7c4d1", "id_persisted": true, "title": "Acme Platform Engineer",
  "properties": { "Status": "Interview", "Company": "Acme", "Applied": "2026-10-30" },
  "created": false
}
```

The same call again:

```json
{
  "outcome": "applied",
  "path": "Job Tracker/Acme Platform Engineer.md",
  "revision": "9c0c54e352b63ad26951d6336b834ad83216adcac134a82a1b13c522db8c9924",
  "base": "9c0c54e352b63ad26951d6336b834ad83216adcac134a82a1b13c522db8c9924",
  "noop": true,
  "cleared": [],
  "id": "r7c4d1", "id_persisted": true, "title": "Acme Platform Engineer",
  "properties": { "Status": "Interview", "Company": "Acme", "Applied": "2026-10-30" },
  "created": false
}
```

Two rows with `Company` Acme:

```json
{
  "outcome": "rejected",
  "path": "Job Tracker.md",
  "revision": null,
  "base": null,
  "noop": false,
  "cleared": [],
  "code": "invalid",
  "message": "2 rows have Company equal to Acme; nothing was written",
  "detail": {
    "reason": "ambiguous_match", "property": "Company", "value": "Acme",
    "candidates": [
      { "id": "r7c4d1", "path": "Job Tracker/Acme Platform Engineer.md", "title": "Acme Platform Engineer" },
      { "id": "k2m9x4", "path": "Job Tracker/Acme Data Engineer.md", "title": "Acme Data Engineer" }
    ]
  },
  "hint": "More than one row matches. detail.candidates lists them: pick one, read it with read_page and change it with update_row, or match on a property that tells the rows apart."
}
```

### 4.22 `changes_since`

`basa workspace changes [--cursor <token>] [--by-writer <name>] [--folder <path>] [--limit <n>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `cursor` | text | oldest retained change | opaque `next_cursor` from an earlier call on the same workspace and state directory; resume strictly after it |
| `writer` | text | all writers | exact writer name, including Basa's own writers; `--by-writer` on the CLI, not the global `--writer` |
| `folder` | text | whole workspace | workspace-relative folder, including its subfolders, matched case-sensitively at a `/` boundary; a trailing slash is optional |
| `limit` | integer, 1–1000 | 200 | most matching changes to return |

Lists only the journal's `commit` records, in journal append order (oldest first, including when times are equal).
Direct file writes and incomplete or uncommitted journal records are not listed. `outcome` inside an entry
is the journal's kind: `applied`, `merged`, `created`, `deleted` or `conflict_copy`; `revision` is the
resulting revision, `null` for a deletion. `page_id` comes from the retained revision's frontmatter (the
prior revision for a deletion), and is `null` for a non-page or when no stored page id can be recovered.
`time_ms` is the commit time in Unix milliseconds.

```json
{
  "changes": [{
    "path": "Projects/Plan.md", "page_id": "Qk3_x9Lm-0aBcD2e", "writer": "nightly-import", "outcome": "applied",
    "revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9", "time_ms": 1796644800000
  }],
  "next_cursor": "v1:20794:3"
}
```

Pass `next_cursor` back unchanged with the same filters to page or poll. It marks the last commit scanned
(including nonmatches), or the start of a UTC day when there are no commits to mark. The token identifies a
UTC journal segment and its append position, not a global row number or a timestamp; a new segment or pruning
older segments does not move it. When the cursor's segment falls outside the journal's seven-day retention
(measured from the segment's UTC day end), the reply is `outcome: "rejected"`, `code: "invalid"`,
`detail.reason: "cursor_expired"` and a hint to list again without a cursor. A malformed cursor is
`invalid` with `detail.reason: "bad_argument"`.

### 4.23 `backlinks`

`basa page backlinks <page> --workspace <dir>`

`page` is required (a page id or workspace-relative `.md` path, section 3.1). Returns `backlinks`, one entry per
linking passage as counted by the app's Backlinks view. The target page itself is excluded. Entries follow
the app's source-page order, then document order. Each names the linking page and the top-level block that
contains the link, even when the passage is nested in a list, callout or other block. `address` is the
same object as in `read_page` with `format: "blocks"`; `block_id` is included only if that block has one.

```json
{
  "backlinks": [{
    "id": "foxtrot", "path": "Foxtrot.md", "title": "Foxtrot",
    "address": { "heading_path": [], "index": 0 }, "block_id": "foxtrot-link",
    "snippet": "Harbor has details."
  }]
}
```

### 4.24 `list_tasks`

`basa tasks [--status open|done|all] [--due-before <date>] [--due-after <date>] [--overdue true|false] [--date <date>] [--tag <tag>] [--parent <page>] [--limit <n>] [--offset <n>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `status` | `open`, `done` or `all` | `open` | unchecked, checked, or both |
| `due_before`, `due_after` | DAY-1 date | no bound | strictly before or after the given date; excludes undated tasks |
| `overdue` | boolean | `false` | when true, restrict to unchecked tasks due strictly before `date` |
| `date` | DAY-1 date | local calendar date | comparison date for `overdue`; has no effect otherwise |
| `tag` | text | all tags | match a task or page frontmatter tag, ignoring case and an optional leading `#` |
| `parent` | page | whole workspace | include the named page and all its descendants |
| `limit`, `offset` | integers | 200, 0 | limit 1–1000; offset 0–2147483647, applied after filtering |

Filters combine. Invalid dates are `invalid` with `detail.reason: "bad_date"` and the argument name.
`total` counts filtered tasks before pagination; results follow workspace path, then task order in the page.
This indexes **Page tasks**, not the separate My tasks collection. Templates and pages that hide their tasks are excluded.
`address` and optional `block_id` name the containing top-level block as in `read_page` with `format: "blocks"`.
`item_index` is the zero-based position in the checkbox's own list; `item_path` gives the zero-based child
positions from the addressed block to the item, so nested lists are unambiguous. Tasks themselves are not
individually addressable blocks. `due` is included only when a valid `📅` date was found and removed from
`text` (FORMAT TASK-1 to TASK-3); `remind_at`, `HH:MM` in local time, is included only when that marker has a
time, which is removed from `text` as well. Items of a checklist (a `+` list, FORMAT TASK-7) are not tasks and are
not listed; `item_index` and `item_path` still count them. `tags` follows FORMAT TASK-5.

```json
{
  "total": 1,
  "tasks": [{
    "page_id": "Qk3_x9Lm-0aBcD2e", "path": "Projects/Plan.md", "title": "Plan",
    "address": { "heading_path": ["Week 2"], "index": 0 }, "block_id": "checklist",
    "item_index": 0, "item_path": [0], "text": "Review the budget #finance", "done": false,
    "due": "2026-12-01", "tags": ["finance"]
  }]
}
```

#### `reschedule_task`

`basa task reschedule <page> --base-revision <revision> --index <index> --due <YYYY-MM-DD|clear> [--remind-at <HH:MM|clear>] --workspace <dir>`

Use the page `revision` and the task's page-wide `index` returned by `list_tasks`, not `item_index`.
The tool takes `page`, `base_revision`, `index`, `due` and optional `remind_at`. A new day keeps the
existing local reminder time unless `remind_at` changes or clears it. Clearing the date also clears
the time. The write edits the selected checkbox line under the normal revision guard. After a concurrent
change, read the tasks again before choosing the index. Checklist items are not scheduling targets.

#### Personal tasks (local workspace only)

`list_personal_tasks` (`basa personal-tasks`) returns `total`, `tasks` including completed items, in manual order, and
`lists`, the names of the person's lists. It accepts `limit` and `offset`. Each record supplies `id`, `title`, `done`,
`due`, `time` and a file `revision`, and `list`, `priority`, `tags`, `remind` and `repeat` when the task has them
(section 4.39).
`reschedule_personal_task` (`basa personal-task reschedule <id> --base-revision <revision> --due <YYYY-MM-DD|clear> [--time HH:MM]`)
takes `id`, `base_revision`, `due` and optional `time`. It reopens the task, moving a reminder by the local calendar
difference. Omitting `time` preserves it. `clear` removes the date, time, reminder and repeat. Stale revisions return
`conflict`. These records are not page edits and do not create Inbox entries. Neither operation accepts a hub caller.

### 4.25 `move_page`

`basa page move <page> --base-revision <rev> --parent <page|null> [--position <n>] [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | the page to move |
| `base_revision` | 64 hex | required | the revision the caller read; `null` is `invalid` (`bad_revision`) |
| `parent` | page reference or `null` | required | the new parent; `null` is the top level (on the command line the word `null`, so a page whose id is `null` is named by its path) |
| `position` | integer, 0 or more | last | the zero-based place among the new siblings |
| `on_conflict` | `copy` or `reject` | `copy` | for a stale `base_revision`, as in `trash_page` (section 4.7): `copy` replies `conflict` without a copy, `reject` replies `rejected` with code `conflict` |

The door runs the workspace entry point the app runs for `page.move` (`Vault::move_page`; spec/BRIDGE.md), with its
writer, so a move does here what it does in the sidebar: the page, its subpages and its conflict copies move under
`parent` as one operation under the workspace lock; the page keeps its `id` and its title (a name the new folder has gets
a numeric suffix); the `order:` keys are written only when the new set is keyed or `position` is given (FORMAT KEY-10,
KEY-11); and the links that no longer resolve as they did are rewritten, in the page, its subpages and every page that
linked to them (FORMAT LINK-1, LINK-2). The page's own parent without a `position` changes nothing and is `applied` with
`noop: true`; with a `position` it is a reorder.

**Stale base.** Before it calls the workspace, the door reads the page file and compares its revision with
`base_revision`, and the workspace compares it again under the workspace lock (`Vault::move_page_expecting`), so a write that
lands between the two is a stale base too. There is nothing to merge, so a stale base is decided as
`trash_page` decides it, and nothing moves:

| Case | Reply |
|---|---|
| the file is at `base_revision` | `applied`: `path` is the new path, `revision` the file's revision now (the next `base_revision`), `moved_from` the old path |
| the file is at another revision | `conflict` with `conflict: { "file": null, "base_missing": false, "regions": [] }`, `against`, `against_class` and `detail.reason: "stale_move"`; no copy. With `on_conflict: "reject"`: `rejected`, code `conflict`, `detail.why: "stale_move"`; `revision` is the file's in both |
| the page is absent or in the trash, or `parent` names no page | `rejected`, `not_found` (`detail.reason: "page"`; `detail.argument` says which) |
| the page is a folder-only page (`path: null`, no revision to name) | `rejected`, `invalid` (`detail.reason: "folder_only_page"`), as `trash_page` |
| the workspace refuses | `rejected`, `detail.reason` by `code`: `invalid` is `refused` (`message` says why: a daily note, the journal, a database row out of its database, a page into a database, into the page itself or its own subpages, a `position` outside the new siblings), `read_only` (the page or the new parent), `lock_timeout`, `io`, `internal`. Nothing changed, and `revision` is the file's |

The reply is the outcome of section 3.3 (without `results`) and adds:

| Field | Meaning |
|---|---|
| `moved_from` | the page's path before the call |
| `retargeted` | the other pages whose links the move rewrote, each `{ "id", "path", "revision" }` (the revision their file has now), by path; always present, possibly empty |
| `reordered` | the siblings whose `order:` key the move wrote, each `{ "id", "path", "revision" }`; omitted when none |
| `not_retargeted` | pages whose rewrite failed, each `{ "path", "code", "message" }`; the move stands and `warnings` has `retarget`; omitted when none |

`id_persisted` says whether the page file has its `id:` now. `warnings` are those of section 3.3 and `index`, `title`
and `retarget`.

```json
{ "page": "Projects/Plan.md", "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9", "parent": "Archive.md", "position": 0 }
```

```json
{
  "outcome": "applied",
  "path": "Archive/Plan.md",
  "revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "noop": false, "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "moved_from": "Projects/Plan.md",
  "retargeted": [{ "id": "n7q1x0", "path": "Notes.md", "revision": "0cecbe46d14e57ae07837a4402c6e5bf8137f7c8868c282a94e3ac86e3e568cc" }],
  "reordered": [{ "id": "m2b8c4", "path": "Archive/Other.md", "revision": "3ac1d5b2e0f94d7a8c16b9e7f2a04d35c8e1b7a96f20d4c3e5a8b1f7d9c20e46" }]
}
```

### 4.26 `rename_page`

`basa page rename <page> --base-revision <rev> --title <title> [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | the page to rename |
| `base_revision` | 64 hex | required | the revision the caller read |
| `title` | text | required | the new title, 1 to 500 characters after trimming (`invalid`, `bad_title` otherwise, as `create_page`) |
| `on_conflict` | `copy` or `reject` | `copy` | as in `move_page` |

The door runs the workspace entry point of the app's `page.rename` (`Vault::rename_page`), with
its writer: the page file and the folder of its subpages move to the name the title gives (the page stores `title:`
only when the title is not the file name), and the links that stop resolving are rewritten in the pages that had them,
as the app rewrites them (FORMAT LINK-1, LINK-2): a `[[Old Title]]` or a path link in another page then names the
renamed page, and the relation values of rows do too. A link that still resolves keeps its text. Everything about the
stale base, the `reason` of a refusal and the reply of section 4.25 holds, with `detail.reason: "stale_rename"` and
`renamed_from` in place of `moved_from`; a rename has no `reordered`. A title the page already has, or one that only
changes whitespace, is `applied` with `noop: true`. A name another page or folder of the folder has is `rejected`,
`exists` (`detail.reason: "name_taken"`), and nothing changes.

```json
{ "page": "k3f9a2", "base_revision": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9", "title": "Plan 2027" }
```

```json
{
  "outcome": "applied",
  "path": "Projects/Plan 2027.md",
  "revision": "4be1f0a39c6d58e27b0f1a63d9c4e8257a1b30f6d9e2c47a85b1d03f6e9a2c18",
  "base": "722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9",
  "noop": false, "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan 2027",
  "renamed_from": "Projects/Plan.md",
  "retargeted": [{ "id": "n7q1x0", "path": "Notes.md", "revision": "0cecbe46d14e57ae07837a4402c6e5bf8137f7c8868c282a94e3ac86e3e568cc" }]
}
```

### 4.27 `untrash_page`

`basa page untrash <page> [--writer <w>] --workspace <dir>`

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `page` | page reference | required | a page at the top of the trash: its id (the `id` of `trash_page`'s reply), or its path in `.trash/` |

The door runs the workspace entry point of the app's `page.restore` (`Vault::restore_page`), with its writer: the page
comes back with its subpages and conflict copies, from the journal's record of where it was, under the folder it came
from when a page outside the trash still has that folder, else at the top level; a name that is taken gets a numeric
suffix; the bytes and the `id` are unchanged; among keyed siblings the page is put last (its `order:` key is written).
There is no `base_revision`: the trash holds exactly the version that was trashed, and no write is built on it. No tool
lists the trash: the id comes from the reply of `trash_page`, and a page that went to the trash by another way is named
by its path in `.trash/`.

| Case | Reply |
|---|---|
| the page is at the top of the trash | `applied`: `path` is where it is now, `revision` its file's (`null` for a folder-only page), `base` `null`, `restored_from` its path in `.trash/`, `subpages` the pages that came back with it, each `{ "id", "path" }`, by path |
| the page is not in the trash | `rejected`, `invalid` (`detail.reason: "not_in_trash"`) |
| the page went to the trash with its parent page | `rejected`, `invalid` (`detail.reason: "trashed_with_parent"`); untrash the parent |
| no page has the id or path | `rejected`, `not_found` (`detail.reason: "page"`) |
| the workspace cannot do it | `rejected`, `detail.reason` as the workspace says (`io`, `lock_timeout`, `restore`, ...); a restore that failed before its commit point is undone |

`id_persisted` says whether the page file has its `id:`. `warnings` are those of section 3.3 and `index`, `order`.

```json
{ "page": "k3f9a2" }
```

```json
{
  "outcome": "applied",
  "path": "Projects/Plan.md",
  "revision": "95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58",
  "base": null,
  "noop": false, "cleared": [],
  "id": "k3f9a2", "id_persisted": true, "title": "Plan",
  "restored_from": ".trash/Plan.md",
  "subpages": [{ "id": "p4d7e1", "path": "Projects/Plan/Week 1.md" }]
}
```

### 4.28 `list_templates`

`basa template list --workspace <dir>` takes no arguments. It lists the direct children of the
workspace's top-level `kind: templates` page, in page order. Built-in app starters are not stored
in the workspace and are not listed. A workspace with no Templates page returns `{"templates":[]}`.

```json
{"templates":[{"id":"meeting","id_persisted":true,"path":"Templates/Meeting.md","title":"Meeting","kind":"page","template_for":null}]}
```

`template_for` is the bound database's id or `null`. `path` is `null` for a folder-only template; use its id.

### 4.29 `apply_template`

`basa template apply <template> [--title <title>] [--parent <page>] [--tz-offset-minutes <n>] --workspace <dir>`

| Tool argument | Meaning |
|---|---|
| `template` | Required id or workspace-relative Markdown path from `list_templates`. |
| `title` | Title of the new page; otherwise uses the template's title, expanding its date and time placeholders. |
| `parent` | Parent id or workspace-relative Markdown path. Omit for a top-level page, or to use the bound database of a database template. A bound template cannot make rows in another database. |
| `tz_offset_minutes` | Minutes east of UTC for the date and time placeholders, from -1439 to 1439. Default: 0 (UTC). |

Creates a **new** page or database row using the app's template copy operation. The copy inherits the template's
body and properties and gets its own subpages and ids. Internal links to other pages in the copied subtree
point to the copies; external links keep their targets. `{{title}}`, `{{date}}` and `{{time}}` are filled,
including in quoted frontmatter values. An occupied path gets a suffix; no existing page is overwritten.
To change an existing page through the door, use `edit_page` with the page's `base_revision`; applying a
template directly to an existing empty page is available only in the app.

An applied reply gives the root's `id`, `path` and `revision`, and `revisions` maps the ids of all written
pages to their revisions. For example:

```json
{"outcome":"applied","id":"Qk3_x9Lm-0aBcD2e","path":"Projects/Review.md","revision":"722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9","revisions":{"Qk3_x9Lm-0aBcD2e":"722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9"}}
```

### 4.30 `add_property`

`basa db add-property <database> --base-revision <rev> --name <name> --type <type> [--options <json>] [--number-format <f>] [--currency <code>] [--decimals <n>] [--date-format <pattern>] [--description <text>] [--on-conflict copy|reject] [--resolves <copy>]... [--writer <w>] --workspace <dir>`

**The grant.** The three schema tools, `add_property`, `update_property` and `save_view`, change what every other
writer may put in a database, so a writer has them only when the person granted them. The grant is the person's
configuration and never an argument of a call (the tools' input schemas are closed and have no such field):

| Door | The grant is made by |
|---|---|
| the command line and `basa mcp` | the writer's entry in `<state root>/writers.json` on this device (the state root of ST-1, beside `vaults/`; `BASA_STATE_DIR` moves it): `{"writers": {"builder": {"schema": true}}}`. The person edits the file; no command writes it and neither command line has a grant flag, so a writer cannot opt itself in by the way it calls Basa. A missing file grants nothing; a file that cannot be read or parsed (unknown keys included) is an error naming it: the command line answers `rejected`, code `io`, reason `writers_config`; `basa mcp` exits 1 at start with the message. An agent with a shell can edit any file the person can, the workspace included, so the grant bounds what the doors let a writer do, not what a shell can |
| the hub's door (`/v1/call`, `/mcp`) | the `schema` flag of the token, set with `basa serve token add <name> --agent --schema`; `token list` shows it. A `tokens.json` written before the flag has no `schema` key and grants nothing; adding another token does not write the key into the others' entries |

No writer has the grant until the person gives it. Without it each tool is `rejected`, code
`invalid`, `detail.reason: "schema_not_granted"` (with `detail.writer`), before the database is read, and nothing is
written. The grant is checked in the door's tool handlers, so every transport answers alike. `restore_page` and
`revert_change` need it too when the write would change a page's schema, and answer the same without it.

| Tool argument | Meaning |
|---|---|
| `database` | the database page: its id or its path ending in `.md` |
| `base_revision` | required: the database page's revision, from `read_page` or from your last write to it. The schema is the page's `database:` key and is written as that page's frontmatter, so a stale base merges when the schema has not changed since and conflicts when it has (section 3.3) |
| `name` | the new property's name, 1 to 200 characters without control characters; not another property's name (letter case ignored: `invalid`, `property_exists`) and not a key Basa manages (`invalid`, `managed_key`) |
| `type` | `text`, `number`, `select`, `multiSelect`, `date`, `checkbox`, `url`, `id`, `relation`, `subItems` or `dependencies`. Formula, rollup, button, created and edited properties are made in the app |
| `prefix` | `id` only: what comes before each row's number, up to 32 characters (`BUG` gives `BUG-1`); left out or `""`, rows are numbered `1`, `2`. Rows without a value are numbered when the property is added (`rows_rewritten`); a row's ID is then assigned on creation and no tool sets it (`invalid`, `computed_property`) |
| `target`, `limit` | `relation` only: the database the rows link to (this one when left out), and the most links a row holds |
| `reverse` | `relation`: the property added to `target` that shows the links back (one-way when left out). `subItems`, `dependencies`: the other side's name (`Sub-items`, `Blocking`), while `name` is the link a row holds. The reply carries `reverse`; when another database cannot be written after the first, `reverse_failed` says why |
| `options` | `select` and `multiSelect` only: `[{"name":"High","color":"red"},{"name":"Low"}]`. A colour is one of `gray`, `brown`, `orange`, `yellow`, `green`, `blue`, `purple`, `pink`, `red` (`invalid`, `bad_color`); one left out is the palette's colour at the option's position |
| `number_format`, `currency`, `decimals` | `number` only: `number`, `commas`, `percent` or `currency`; an ISO 4217 code; 0 to 6. Display only |
| `date_format` | `date` only: the app's display pattern; `""` clears it |
| `description` | any type: the tooltip on the column header, up to 2000 characters; `""` clears it |
| `on_conflict`, `resolves` | as in `edit_page` (section 4.5) |

A setting that does not fit the type is `invalid`, `setting_not_for_type` (`argument`, `type`). The door plans the
change as the core's `database.set` command, the command the app sends for the same edit (`spec/BRIDGE.md`), and
runs it with `Vault::write` (`FrontmatterPatch` of `database`) with the caller's `base_revision`, writer and
`on_conflict`. The property gets a stable `id` made from its name (`fit-score`; `-2`, `-3` for a taken one); views,
formulas and relations name properties by that id. A view that lists its columns (`properties`) shows the new one. Rows
keep their values; a row whose frontmatter already has a key of the property's name now holds that value in it,
as in the app. The reply is a write outcome (section 3.3) plus `property`, the property as `describe_database` shows it.

```json
{ "database": "Opportunities.md", "base_revision": "45841b38670458a5ae85900977722c88c69a8f895cef9a0023c7fb1b1f6c5c53", "name": "Stage", "type": "select", "options": [{ "name": "A", "color": "red" }] }
```

```json
{"outcome":"applied","path":"Opportunities.md","revision":"a5c99f96996c84a38b9c2f6e9a7e147e37cef8af1f284d6b5182b567fe847bb2","base":"45841b38670458a5ae85900977722c88c69a8f895cef9a0023c7fb1b1f6c5c53","noop":false,"cleared":[],"id":"-rHt5P9rporNZY6G","id_persisted":true,"title":"Opportunities","property":{"id":"stage","name":"Stage","type":"select","options":["A"],"option_details":[{"id":"a","name":"A","color":"red"}],"computed":false}}
```

Without the grant:

```json
{"outcome":"rejected","path":"Opportunities.md","revision":null,"base":"372ec9a11d441f80641776b592eb8439b2e3e1eaf6d56911810d4dbda21e2f83","noop":false,"cleared":[],"code":"invalid","message":"this writer may not change a database's schema: the person grants that to a writer (its entry in writers.json in Basa's state directory, or a hub token made with --schema)","detail":{"reason":"schema_not_granted","writer":"t"},"hint":"Changing a database's schema is the person's to grant, per writer: nothing was written. Ask the person to give this writer \"schema\": true in writers.json in Basa's state directory (or to give the hub token the schema flag). Values of rows are changed with update_row."}
```

### 4.31 `update_property`

`basa db update-property <database> --base-revision <rev> --property <name|id> [--name <new name>] [--type <type> --convert-value true|false] [--options <json>] [--number-format <f>] [--currency <code>] [--decimals <n>] [--date-format <pattern>] [--description <text>] [--on-conflict copy|reject] [--resolves <copy>]... [--writer <w>] --workspace <dir>`

The grant, `database`, `base_revision`, the settings, `on_conflict` and `resolves` are as in section 4.30. `property` names the
property by its name (letter case ignored) or its id (`invalid`, `unknown_property`, with `name` and `properties`). The rest:

| Tool argument | Meaning |
|---|---|
| `name` | rename the property; the same rules as `add_property`'s |
| `prefix` | `id` only: a new prefix rewrites each row's ID and keeps its number |
| `type` | change the type to another of section 4.30's. Only a text, number, select, multiSelect, date, checkbox or url property can change (`invalid`, `unsupported_type`). What only the old type reads (a number format) is dropped, as in the app |
| `convert_value` | required with a `type` that differs from the current one (`invalid`, `convert_value_required`), refused without a `type` (`bad_argument`). `true` converts each row's value as the app does (`database::convert_value`: an option becomes its name, text with a number becomes that first number, a checkbox is true for yes, true, x or 1, a date keeps its first ten characters when they are a day; a value that does not fit is cleared) and, to a select or multiSelect from another type, makes the options of the distinct values. `false` changes the type and leaves every row's value as the file holds it |
| `options` | `select` and `multiSelect` only, applied after the type change: `{"name":"Applied","color":"green"}` adds the option or recolours it, `{"name":"Applied","rename_to":"Submitted"}` renames it, `{"name":"Old","remove":true}` removes it (`remove` is not combined with the others; `invalid`, `unknown_option` for a name it does not have, `option_exists`) |

A row holds its values in frontmatter under the property's **name** (a select under the option's name), so after the
database page has landed the door rewrites the rows, each as a `FrontmatterPatch` of its own against the row's current
revision with `on_conflict: reject` and the caller's writer:

- a rename moves the value of every row that has the key to the new key and removes the old one; a row that already
  has another key of the new name makes the whole call `invalid`, `row_key_exists` (`detail.rows`) before anything is written;
- `convert_value: true` rewrites each row that has a value from its converted value;
- a renamed option rewrites the rows that hold it; a removed option clears them.

The door removes the old key from the rows, so `list_rows` and the files agree. The reply is a write outcome plus `property`,
`rows_rewritten` (the rows whose file changed) and, when a row could not be written because it changed meanwhile,
`rows_failed` (`id`, `path`, `error`): the database already has the change, and that row's value stays under the old name.
The rows are written one after another and are not one transaction with the database page. A formula that names the
property by its old name is not rewritten. A call that changes nothing is `applied` with `noop: true`.

```json
{ "database": "Opportunities.md", "base_revision": "a5c99f96996c84a38b9c2f6e9a7e147e37cef8af1f284d6b5182b567fe847bb2", "property": "Status", "name": "Stage2" }
```

```json
{"outcome":"applied","path":"Opportunities.md","revision":"372ec9a11d441f80641776b592eb8439b2e3e1eaf6d56911810d4dbda21e2f83","base":"a5c99f96996c84a38b9c2f6e9a7e147e37cef8af1f284d6b5182b567fe847bb2","noop":false,"cleared":[],"id":"-rHt5P9rporNZY6G","id_persisted":true,"title":"Opportunities","property":{"id":"status","name":"Stage2","type":"select","options":["Researching","Applied","Interview","Offer","Closed"],"option_details":[{"id":"status-researching","name":"Researching","color":"gray"},{"id":"status-applied","name":"Applied","color":"gray"},{"id":"status-interview","name":"Interview","color":"gray"},{"id":"status-offer","name":"Offer","color":"gray"},{"id":"status-closed","name":"Closed","color":"gray"}],"computed":false},"rows_rewritten":12}
```

### 4.32 `save_view`

`basa db save-view <database> --base-revision <rev> --view <name|id> [--name <name>] [--type <type>] [--filter <json>] [--sort <json>] [--group-by <property>] [--date-property <property>] [--filter-mode and|or] [--visible <property>]... [--hidden <property>]... [--on-conflict copy|reject] [--resolves <copy>]... [--writer <w>] --workspace <dir>`

The grant, `database`, `base_revision`, `on_conflict` and `resolves` are as in section 4.30.

| Tool argument | Meaning |
|---|---|
| `view` | required: the view to replace, by its id, else its name (exact, then ignoring letter case; `invalid`, `ambiguous_view` with `candidates` when several share the name). A view that does not exist is created, named `name` or else `view` |
| `name` | the view's name, 1 to 200 characters, not another view's (`invalid`, `view_exists`) |
| `type` | `table`, `board`, `calendar`, `list`, `gallery`, `chart` or `timeline`. A replaced view keeps its type when it is left out; a new view is a table |
| `filter`, `sort` | as in `list_rows` (section 4.9); property names become ids, and a select value an option id |
| `group_by` | a select, multiSelect or checkbox property (`invalid`, `not_groupable`) |
| `sub_group` | a select, multiSelect or checkbox property that splits the groups into lanes; needs `group_by` (`invalid`, `sub_group_without_group`). `""` removes it; left out, a replaced view keeps its own while it is still grouped |
| `date_property` | a date property (`invalid`, `not_a_date_property`) |
| `filter_mode` | `and` or `or`; `and` when left out |
| `visible` | the shown properties in order (the view's `properties`; the title is always shown) |
| `hidden` | the properties to hide; `visible` and `hidden` together are `invalid`, `columns_conflict` |

A replace sets the view's `type`, `filters`, `sorts`, `groupBy`, `dateProp`, `filterMode` and columns to what the call
gives, and **what it leaves out is cleared**; the view's `id` and its settings the door has no argument for (`widths`,
`wrap`, `frozen`, `calcs`, `chart`, ...) stay. A new view starts from the app's new view of its type, so a board without
`group_by` groups by the first select property and a calendar or timeline without `date_property` uses the first date
property. The other views are not touched. The reply is a write outcome plus `view`, the view as `describe_database`
shows it, and `created`.

```json
{ "database": "Opportunities.md", "base_revision": "372ec9a11d441f80641776b592eb8439b2e3e1eaf6d56911810d4dbda21e2f83", "view": "Open by fit", "filter": [{ "property": "Stage2", "op": "isNot", "value": "Closed" }], "sort": [{ "property": "Fit Score", "dir": "desc" }], "hidden": ["Notes"] }
```

```json
{"outcome":"applied","path":"Opportunities.md","revision":"b9be349c6fcc7dd9121403f530558782af2ad28e9aca8f69c37efcd71474698c","base":"372ec9a11d441f80641776b592eb8439b2e3e1eaf6d56911810d4dbda21e2f83","noop":false,"cleared":[],"id":"-rHt5P9rporNZY6G","id_persisted":true,"title":"Opportunities","view":{"id":"open-by-fit","name":"Open by fit","type":"table","filters":[{"id":"f0","prop":"status","op":"isNot","value":"status-closed"}],"sorts":[{"prop":"fit-score","dir":"desc"}],"groupBy":null,"dateProp":null,"hidden":["notes"]},"created":true}
```

#### `create_database`

`basa db create [--title <title>] [--parent <page>] [--properties <json>] [--views <json>] [--writer <w>] --workspace <dir>`

Makes a database page in one write, under the grant of section 4.30. `title` is `Untitled` when left out; `parent` is
a page that is not a database. Each entry of `properties` takes `add_property`'s `name`, `type` and settings, and each
entry of `views` takes `save_view`'s `name`, `type`, `filter`, `sort`, `group_by`, `sub_group`, `date_property`,
`filter_mode`, `visible` and `hidden`; an error names the entry (`properties[1]: ...`). Without `views` the database has
one table view. The reply is `create_page`'s write outcome plus `properties` and `views` as `describe_database` shows
them, and `reverse_failed` for a relation whose other side could not be written.

### 4.33 `apply_batch`

`basa batch apply --calls <json|@file|-> [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Makes 1 to 100 writes as one: every file lands or none does, also when the process dies half way.

| Tool argument | Meaning |
|---|---|
| `calls` | required: 1 to 100 objects `{ "tool": <name>, "arguments": { ... } }`, run in order. `tool` is a write tool; `add_attachment`, the personal task tools, `sync_hold`, `sync_release` and `apply_batch` are not (`invalid`, `not_batchable`). `arguments` are the tool's own, `base_revision` included. A call carries no `idempotency_key` (the batch has one), and its `on_conflict` is `reject` (`copy` is `invalid`, `bad_argument`). A value may be `{"$ref": "<index>.<field>"}`: the `revision`, `id` or `path` of the reply of the call at `index` (from 0, an earlier one), so a page the batch creates can be edited by a later call (`invalid`, `bad_ref` otherwise) |
| `idempotency_key` | section 3.8; the key is remembered in the batch's own record, so it holds across a crash |

**Plan, without writing.** The workspace lock is taken and held until the batch is done. The calls run in order on a scratch
copy of the workspace (hard links of its files, in the state directory), each against the pages as the earlier calls
left them, through the same steps as a single write. A call that does not
land, whatever the reason (a refusal, a conflict, a stale base), rejects the whole batch: the reply is `rejected`
with the `code` of that call (`conflict` for a conflict), `detail.reason` `call_failed`, `detail.failed_call` (its index)
and `detail.call_reply` (its own reply), and no workspace file and no journal line has changed. A malformed batch is
`invalid` with `detail.failed_call`. A batch whose calls change nothing writes nothing and is `applied` with `noop: true`.

**Commit and apply.** The files the scratch copy differs in are the batch's effects: pages created, replaced or removed,
and folders made or removed (a trash or a move is a page written at its new place, then removed from the old one). Their
bytes go into the base store, then one record, `<state dir>/batches/<id>.pending.json`, holds the writer, the key, the
effects (path, the revision the file must have before, the revision after) and the reply. It is written to a temp file,
`fsync`ed, renamed, and its folder is `fsync`ed. **That is the batch's commit point**: before it a failure is `rejected`
and nothing has changed; after it the batch will be completed. Each effect is then applied in order (temp file, `fsync`,
rename) with its journal `intent` and `commit` lines tagged `batch:<id>`, the key's entry is stored, and the record
is renamed to `<id>.done.json`; a failure from here on is `io`, `batch_pending`, never a half answer.

**Recovery, before anything reads the workspace.** A record that is still `.pending.json` while the workspace lock is free has
lost its owner. `Vault::open` finishes it **before it scans the workspace**, in the command line, `basa mcp`, `basa serve`
and the apps through `basa-ffi`; a process that already has the workspace open finishes it before each call, sync cycle,
hub manifest rebuild and editor page load, and before it handles a change batch of its watcher (the check is a listing of
`batches/`; the lock is taken only when a record is pending). Each effect is checked against the disk: the file already
has the revision after, or the journal holds the effect's `commit` line: it landed; the file still has the revision
before: it is applied again from the base store; anything else means a program outside Basa wrote the file after the
crash: the effect is kept as a conflict copy beside it, the direct write survives, and the reply of the batch, as a
repeat with its key returns it, has `settled_with_conflict`: `[{"path", "copy"}]`. If settling fails (a full disk, a
state directory that cannot be written) every door refuses the workspace with `io`, `detail.reason` `batch_pending` and
`detail.batch`, until a retry settles it.

**Sync.** On a device the batch waits for a running sync cycle to end (up to 10 s: `lock_timeout`, `cycle_running`) and
holds the cycle lock until it is done, so no cycle sees part of it; the kernel releases that lock if the process dies, so
a killed batch leaves no sync hold behind. The hub rebuilds its manifest once after the batch, not after each file, so a
device pull sees all of it or none of it.

The reply is `{"outcome": "applied", "batch": <id>, "noop": <bool>, "results": [<the reply of each call>], ...}`, with
`replayed: true` for a repeat of the key and `settled_with_conflict` as above. Its cost is a hard link per file of the workspace.

```json
{ "calls": [
  { "tool": "create_page", "arguments": { "title": "Meeting notes", "parent": "Projects/Plan.md" } },
  { "tool": "append_to_page", "arguments": { "page": { "$ref": "0.path" }, "base_revision": { "$ref": "0.revision" }, "content": "- [ ] Send the notes" } }
], "idempotency_key": "claude:conv-42:7" }
```
### 4.34 `duplicate_page`

`basa page duplicate <page> [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Copies the page and its subpages beside it through the app's `page.duplicate`. The copy is titled `<title> (copy)`, every
copied page gets a new id, and links in the copies name what the originals named. Attachments are not copied. It takes
no `base_revision`: the original is read under the workspace lock and not changed. The reply is that of `apply_template`
(section 4.29).

### 4.35 `update_page_settings`

`basa page settings <page> --base-revision <rev> [--icon <text>] [--cover <text>] [--favorite true|false] [--hide-tasks true|false] [--folder true|false] [--on-conflict copy|reject] [--writer <w>] --workspace <dir>`

| Argument | Frontmatter key | Meaning |
|---|---|---|
| `icon` | `icon` | an emoji, up to 16 characters; `""` removes it |
| `cover` | `cover` | the workspace-relative path of an image, or `gradient-1` to `gradient-12`; `""` removes it |
| `favorite` | `favorite` | `true` adds the page after the other favorites, `false` takes it out |
| `hide_tasks` | `hideTasks` | `true` leaves the page's tasks out of the Tasks view and `list_tasks` |
| `folder` | `basaFolder` | `true` makes the page a workspace folder (its body stays), `false` an ordinary page |

At least one is required (`invalid`, `bad_argument`), and one that is left out is not changed. Together they are one
`FrontmatterPatch` against `base_revision`, so the body and other keys are untouched and a change to another key merges.
A value the app would refuse is `invalid` (`invalid_icon`, `invalid_cover`). When favorites without usable order
keys have to be renumbered, `reordered` lists each with its new `revision`, and `not_reordered` (`path`, `code`,
`message`) any that could not be written.

### 4.36 `save_template`

`basa template save <page> [--database <page>] [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Copies the page and its subpages under the Templates page, which is made when the workspace has none. The page is not
changed. With `database`, or when the page is a row, the copy is a template for that database's rows. A page under
Templates is `invalid` (`already_template`). The reply is that of `apply_template`; `revisions` includes a Templates page
the call made.

### 4.37 `create_template`

`basa template create <database> [--title <title>] [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Makes an empty template for a database's rows under the Templates page. The reply is that of `apply_template`; its
`revision` is the base for `edit_page` and `update_page_tags` on the template.

### 4.38 `complete_task`

`basa task complete <page> --base-revision <revision> --index <index> [--done true|false] [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Checks a task of a page, or opens it again with `done: false`. `base_revision` and `index` come from the same `list_tasks`
entry, as for `reschedule_task`, and only the bytes inside the checkbox change. A page at another revision is `rejected`
with code `conflict`, `stale_revision`. An index with no task is `invalid`, `invalid_index`. A task that is that way
already is `applied` with `noop: true`. A new task is `append_to_page` with `- [ ] text`, and a new wording is `edit_page`.

### 4.39 `create_personal_task`

`basa personal-task create --title <title> [--due <YYYY-MM-DD>] [--time <HH:MM>] [--list <name>] [--priority none|low|medium|high] [--tag <tag>]... [--remind "<YYYY-MM-DD HH:MM>"] [--repeat none|daily|weekly|monthly|yearly] [--writer <w>] --workspace <dir>`

Adds a task at the end of My tasks. `time` needs `due`. The settings are those of the app:

| Argument | Meaning |
|---|---|
| `list` | a list by name, letter case ignored; a name that is not yet a list is added to the lists; `""` is no list. At most 200 characters (`invalid`, `bad_list`) |
| `priority` | `none`, `low`, `medium` or `high` |
| `tags` | the task's tags, without `#`; they replace the ones it has. At most 50, each at most 100 characters with no space or comma, which the apps would split (`invalid`, `bad_tag`) |
| `remind` | when the reminder fires, local `YYYY-MM-DD HH:MM`; a time the clock skips or repeats is `invalid`, `invalid_time`; `""` is no reminder |
| `repeat` | `none`, `daily`, `weekly`, `monthly` or `yearly` |

A write that would make a task or list file too large to be read back (32 MiB) is refused and writes nothing.
A reminder is set only when `remind` is given. A task's notes, subtasks and linked pages are the person's: no tool
reads or writes them, and no tool deletes a personal task. The reply has `outcome`, `id`, `title`, `done`, `due`,
`time`, `revision` and `noop`, and `list`, `priority`, `tags`, `remind` and `repeat` when set. It takes no
`idempotency_key` and is not a call of a batch, so list the tasks before a retry. The hub answers `invalid`,
`local_only`.

### 4.40 `update_personal_task`

`basa personal-task update <id> --base-revision <revision> [--title <title>] [--done true|false] [--list <name>] [--priority none|low|medium|high] [--tag <tag>]... [--remind "<YYYY-MM-DD HH:MM>"] [--repeat none|daily|weekly|monthly|yearly] [--writer <w>] --workspace <dir>`

Changes a task of My tasks against its own `revision` from `list_personal_tasks`: at least one of `title`, `done` and
the settings of section 4.39 (`invalid`, `bad_argument`). What is left out is kept. Completing a task that repeats moves
it to its next date and leaves `done` false, as the app does. The reply is that of `create_personal_task` plus `base`. A changed task is `rejected`, `conflict` (`stale_revision`), an unknown id
`not_found` (`missing_task`), and the hub answers `invalid`, `local_only`.

### 4.41 `list_files`

`basa file list [--limit <n>] [--offset <n>] --workspace <dir>`

Lists the files that are not pages, sorted by path, as the app's Files screen does: `total`, and `files` with `path`,
`size`, `modified_ms` and `linked_from` (`id`, `path`, `title` of each page that links the file). Hidden files, the trash
and the files of My tasks are left out.

### 4.42 `read_file`

`basa file read <path> --workspace <dir>`

Returns `path`, `name`, `size`, `revision`, `binary` and `content`: the text of a UTF-8 file, or `null` with `binary: true`.
A file over 4,000,000 bytes is `over_limit` (`file_too_large`), a missing one `not_found` (`file`), and a path
`list_files` would not show `invalid` (`bad_argument`).

`list_files` and `read_file` answer on a device only. The hub answers `invalid`, `local_only`: an agent's token reaches
pages, and the hub's file routes take device tokens.

### 4.43 `list_agent_changes`

`basa change list [--by-writer <name>] [--limit <n>] [--offset <n>] --workspace <dir>`

The page changes that writers other than Basa itself committed, newest first, from the retained journal: what the app's
Inbox lists. The reply has `total` and `changes`, each with `page_id`, `path`, `title`, `t_ms`, `time`, `writer`, `kind`
and the page's revisions around the change, `from` (`null` when the change created the page) and `to`. `page_diff` takes the two
to show the change. What the person has read or cleared is not in the reply, and no tool changes it.
A journal that cannot be read is `io`, never an empty list.
`changes_since` is the feed to poll: it has a cursor and lists every coordinated write.

### 4.44 `revert_change`

`basa change revert <page> --from <rev> --to <rev> [--idempotency-key <key>] [--writer <w>] --workspace <dir>`

Undoes the change `from` to `to` on the page as it is now, by a three-way merge, so edits made since stay; `restore_page`
instead goes back to a whole version. A later edit in the same place refuses it (`revert_conflict`) and nothing is
written. Undoing a change to a database's properties or views needs the grant of section 4.30. A change that created the page is undone with `trash_page`. The version it replaces stays in the history. To
undo several changes together, put the calls in `apply_batch`.

### 4.45 `list_conflicts`

`basa workspace conflicts --workspace <dir>`

`conflicts` lists every conflict copy outside hidden folders: `path`, `of` (the path of the page it copies), and that
page's `page_id` and `title`, or `null` when it is gone. A copy is settled as in section 3: read both, write what should
stay with `edit_page`, and name the copy in `resolves`.

### 4.46 `sync_status`

`basa sync status --workspace <dir>`

The state of this device's sync, from its own files; the hub is not asked.

```json
{ "hold": null, "configured": true, "device": "laptop", "synced": true, "seq": 412, "pending": 0 }
```

`hold` is the hold of section 4.16 or `null`. `configured` says whether a hub is set, `device` is the name used there,
`synced` whether a cycle has run, `seq` the hub's sequence number last taken in, and `pending` the operations that are not
settled. Edits no cycle has looked at are not counted. The hub's address is not in the reply. The hub's door answers
`invalid`, `not_supported`.


### 4.47 `query_database`

`basa db query <database> [--filter <json>] [--classes <json>] [--select <column>]... [--sort <json>] [--group-by <column>] [--aggregate <json>] [--limit N] [--cursor <text>] [--max-tokens N] [--max-bytes N] --workspace <dir>`

Counts, classifies, groups and looks up the records of one database. `database` is an id, a path or a title; `within`
narrows a title to the databases below a page, and a title that several databases share answers `ambiguous_database`
with their ids. `filter` is a rule, `{"all": [filters]}` or `{"any": [filters]}`; a rule is `{"property", "op", "value"}`,
with the `op` names of section 4.9 and `gte`, `lte` and `unreadable`. A date rule can give `relative` (`today`, `weekAgo`,
…) instead of `value`. `classes` counts named filters apart in one call.

```json
{ "database": { "id": "visits", "title": "Visits", "path": "Visits.md", "revision": "part-5173…" },
  "classes": { "counts": [{ "name": "attended", "count": 45 }], "several": 0, "none": 10, "undetermined": 0 },
  "total": 85, "complete": false, "counts_complete": true, "next_cursor": "…",
  "items": [{ "source": { "id": "v1", "title": "First", "path": "Visits/First.md", "revision": "part-2e79…" } }] }
```

- `total` counts every matching record, `items` are one page of them. With `group_by`, `items` are groups (`key`, `count`)
  and `records` counts the records; `date_unit` and `largest_first` belong to it, `select` and `sort` do not.
- `complete` is `false` while `next_cursor` or a gap leaves something out. `counts_complete` is `false` when a count may be
  short; `gaps` says why (`stale`, `unreadable`, `undetermined`, `scope`).
- A value that does not fit its column is never taken for an empty one: it is in the item's `unreadable`, and a record
  whose match depends on it is left out and counted in `gaps`. `list_rows` (section 4.9) treats such a value as before.

The five tools from here to section 4.51 share the rest. `limit` is 50 unless given, 200 at most. `cursor` is the
`next_cursor` of the last reply with the same arguments; when the result has changed since, the answer is `cursor_stale`.
`max_tokens` (an estimate, 25000 at most) and `max_bytes` (exact, 75000 at most) bound the reply as compact JSON; with
neither, it is 4000 tokens. Items that do not fit are left for `next_cursor`. A budget too small for one item answers
`budget_too_small` with `needed_tokens` and `needed_bytes`. A page that is missing or in the trash answers `not_found`.
Over MCP the reply is sent as text and as `structuredContent`, so the message is about twice the bounded size.

### 4.48 `find_passages`

`basa page search-passages <query> [--ranking relevance] [--within <page>]... [--modified-after <date>] [--modified-before <date>] [--per-page N] --workspace <dir>`

Searches as `search_pages` does and quotes the passages that match. Each has a `spot` (a block, a property or a transcript
line) for `read_parts`, and holds for the `revision` of its item's `source`. A page gives its best passage;
`--per-page` asks for up to 20, or 0 for none, and `more_passages` counts those not quoted. `modified_after` and `modified_before` are
UTC days as in section 4.3: neither day itself is in the range.

Omit `ranking` for the matching and ordering of `search_pages`. The only explicit value is `"relevance"`, for example
`{"query":"weekly review","ranking":"relevance","per_page":2}`. This mode normalizes multilingual text and ranks
pages and passages separately. It favors distinctive terms, exact titles and passages covering more of the query.
Relationships to a `within` page can help break ties but cannot add a page that does not match. Only pages in scope
contribute to ranking. Quotes retain the original spelling. Keep `ranking` unchanged when following `next_cursor`;
switching modes gives `cursor_stale`. To change modes, start again without a cursor.

### 4.49 `outline_page`

`basa page outline <page> --workspace <dir>`

`page` has the source, kind and fields; `sections` lists the headings with their spots, without text.

### 4.50 `read_parts`

`basa page parts --parts <json> --workspace <dir>`

Reads 1 to 50 parts. A part is `{"page"}` for the whole body, or also has a `spot` (with `around` for transcript lines
beside it) or an `extent`; a spot that counts blocks or lines, and every extent, needs the `revision` it came with.

- An item names the `reads` it answers, by position; parts that overlap share one.
- An item with `text_next` is cut. Read on with its `extent`, its `source.revision` and `from` set to `text_next`.
- `complete: true` means that every part has an item. An item can be an `error`: check each.

### 4.51 `workspace_map`

`basa page map [<page>] [--part children|databases|meetings|tasks|recent|links|backlinks] [--totals true] --workspace <dir>`

Lists where things are as titles and ids, never text. `entries` holds the list; `page` and, for a database, `schemas`
describe the page asked for.

## 5. CLI-only commands

### 5.1 `import notion`

`basa import notion <source> --workspace <target> [--dry-run true|false] [--notion-meta <dir>] [--writer <w>]`

Imports a Notion "Markdown & CSV" export, as the `.zip` file Notion delivers or as the unpacked folder, into an empty or
absent target folder, through the importer's plan and apply steps. `dry_run` (default `false`) runs
the plan only and writes nothing. An import never writes into an existing workspace. Reply:

| Field | Meaning |
|---|---|
| `dry_run`, `source`, `target` | echo |
| `pages`, `databases`, `rows`, `attachments` | counts planned (dry run) or written |
| `findings` | array; the kinds belong to `core::report`: `over_limit` (a page over the mapping's input limit: not imported, not in part), `large_table` (a table over 1,000 rows: **imported whole**, the count reported), `skipped` (a file not imported, with a reason), `value_kept_as_text` (a value that cannot be read as its property type, kept as text; `path`, `property`, `value`); with `--notion-meta` also the kinds of section 5.1.1 (each has `message`) |
| `notion_meta`, `databases_described` | only with `--notion-meta`: the folder given, and how many captured databases it holds |

Exit 0 even with findings: they are reported, not errors. Errors: `exists` (`target_not_empty`),
`invalid` (`not_an_export`; `bad_notion_meta` with `argument: notion_meta`, when the folder is not one or holds no capture file),
`not_found` (`vault`, when the target's parent is missing). The numbers below
are illustrative.

```json
{
  "dry_run": false,
  "source": "/path/to/export",
  "target": "/path/to/workspace-import",
  "pages": 412, "databases": 3, "rows": 1650, "attachments": 88,
  "findings": [
    { "kind": "large_table", "path": "Job Tracker.csv", "rows": 1001, "imported": true },
    { "kind": "over_limit", "path": "Archive/Dump.md", "size_bytes": 5000001, "limit_bytes": 4000000, "imported": false }
  ]
}
```

#### 5.1.0 A workspace capture as the source

A source folder that holds `pages.json` (`format: "basa-notion-pages/1"`, written by `scripts/notion/capture.js` with
`workspace: true`) is a capture of the whole workspace, used in place of an export: the folder is its own
`--notion-meta` (unless the flag names another), and `core::importer::notion_capture` writes it out as the export
Notion would have made, then plans that as below. A page is `Title <hex>.md` with its body converted from its blocks
(text, headings to level 4, lists, to-dos, toggles, quotes, callouts, dividers, code, pipe tables, images, files,
embeds, bookmarks, page links and mentions, inline databases as links that become embeds) and its subpages in
`Title <hex>/`; a database is `Title <hex>.csv` with its rows' pages beside it; each file the capture fetched (`files[].path`)
goes into its page's folder, so it becomes an attachment. Siblings keep their parent's link order and the top level
the order of `roots`, through `order:` keys. Findings: `database_not_captured`, `page_not_reached`, `file_not_fetched`,
`block_not_converted` (with counts).

#### 5.1.1 `--notion-meta`

The export gives a page's body and its files and loses much of a database.
`--notion-meta <dir>` names a folder of capture files: `scripts/notion/capture.js`, run in a notion.so tab,
downloads one `<collection id>.json` per database from Notion's own web API (README beside it); every `*.json`
of the folder is read. A database CSV of the export is described by the capture whose block or collection id
is the 32 hexadecimal characters in the CSV's name (or its folder's). For such a database:

- **Schema:** the exact property types (`select`, `multiSelect`, `date`, `number`, `checkbox`, `url`, `text`,
  `formula`, and `created` and `edited` for `created_time` and `last_edited_time`), option colours as Notion names
  them (so `default` too), property and database descriptions, and `dateFormat` from Notion's `date_format` (a
  pattern as written; `full`, `month_day_year`, `day_month_year` and `year_month_day` as `MMMM D, YYYY`,
  `MM/DD/YYYY`, `DD/MM/YYYY` and `YYYY/MM/DD`).
- **Formulas:** `formula2.code` as text in Notion's syntax with `prop("Name")` for a property reference (`prop("title")` for the title).
  A formula that `core::formula::check` rejects (a function Basa's formulas lack, a syntax it does not
  read) keeps its text and gets a finding.
- **Views:** every view with its name; `query2` filters as `filters` plus `filterMode` (one AND or OR level;
  `enum_is`, `enum_is_not`, `is_empty`, `is_not_empty`, `date_is_on_or_before` and `date_is_on_or_after`,
  exact or relative, and the other number, string, checkbox and date comparisons); sorts (also by creation or
  edit time); `board_columns_by` as `groupBy`; `board_columns` as `groupOrder` and `groupHidden` (`""` is the
  no-value column); `<kind>_properties` as `properties` (the visible ones, in order, a property the list does not name is
  not shown) and `widths`; `table_wrap` as `wrap`; `table_frozen_column_index + 1` as `frozen` (index 0 freezes the title column; none when below 0).
  A `table` view's `query2.aggregations` become `calcs` (property id or `title` to a function of DB-10):
  `count` is `countAll`, and any other name that is one of Basa's once its snake_case is camelCase
  (`percent_empty` is `percentEmpty`) and that the property's type takes; the names Basa lacks
  (for example `earliest_date`) and a function the property's type does not take are findings. A `timeline`
  view is a `timeline` view: `dateProp` is the date property `query2.timeline_by` names (the first date property
  when the capture names none, or names one that is not imported, which is also a finding) and `zoom` is
  `format.timeline_preference.zoomLevel` when it is `day`, `week`, `month`, `quarter` or `year` (`hours` and
  `bi_week` are findings). `endProp` is not set.
- **Relations, rollups, number formats, sub-items, dependencies** (from a capture made through Notion's menus). A `relation` whose database is in the import is a `relation` property; one whose database is
  not is `property_not_imported`. Notion stores both sides of a two-way relation and their values; Basa stores one.
  The stored side is, in order: the one with `limit: 1`; not the side
  `collection.format.collection_default_arrows_by` names ("Blocking"), so "Blocked by" is stored even when a row has
  several predecessors; the one where no row holds more than one link while a row of the other holds several; else
  the side first by (collection id, key). The other side gets `relation.reverseOf` and no values.
  A row's links are written as DB-7 link texts once every page has its path; a link to a row that is not in the
  import is left out (`relation_link_missing`, a count per property). A `rollup` keeps its relation, its target
  property (or `title`) and its function (`sum` is `sum`, `count` is `countAll`; the other names are mapped from
  Notion's public API); a rollup whose relation, target or function is not imported is
  `property_not_imported`. `number_format` becomes `numberFormat` and `currency` (`number_with_commas` is
  `commas`, `percent` is `percent`, a currency name such as `won` its ISO 4217 code;
  an unknown name is `property_type_approximated`). The
  pair of `collection.format.subitem_property` ("Parent item") is `subItems`, and the pair of
  `collection_default_arrows_by` ("Blocked by") is `dependencies` (DB-15). A database template that sets a relation
  keeps its other values (`template_relation_not_imported`).
- **Rows:** every row of the capture, matched to its page by the 32 hexadecimal characters in the page's file
  name in the export. Values come from the capture, so a date has its year and, when it has an end, both days as
  `start/end` (FORMAT DB-1); a time of day is dropped from a row's date (`date_time_dropped`, once per property);
  the row's `created_time` and `last_edited_time` become the page's creation and edit times (file times:
  they last as long as the files' times do and do not survive a copy, a git checkout or a sync rewrite).
  A row Notion has and the export lacks is created from its properties with an empty body (`row_not_in_export`);
  a row page the export has and Notion no longer does is kept without values (`export_row_not_in_notion`).
- **Inline databases:** a `collection_view` block becomes the database's child page and the link to its CSV in
  the page that held it becomes a live embed (`![[Title]]`); a full-page database (`collection_view_page`) keeps the link.
- **Templates:** each template page of a database in the capture (`templates`, written by `capture.js`) becomes
  a page under the workspace's Templates page (`kind: templates`, made once, or the workspace's own when it has one, and
  always at the top level, never under the import's parent), with `templateFor` set to the imported database's page
  id. Its title is the template's title (`Untitled` when it has none). Its property values are frontmatter keys
  named like the properties, mapped as a row's are (a select as the option's name, a multi-select as names, a
  date as days, a value that cannot be read kept as text). Its body is its blocks as Markdown: text, the three
  header levels (a header with blocks below it as a toggle), bulleted and numbered lists, to-dos with their
  state, toggles (`<details>`), quotes, callouts (`> [!note|icon:…]`), dividers, code with its language, images
  and bookmarks (the address is kept), links and mentions (a mention of a page of the import is a page link,
  any other a link to its Notion address), columns flattened in order, and a child page as a subpage of the template
  (its own blocks converted the same way, its child pages below it; the template links it where it stood); bold, italic,
  underline, strike and code are kept. The template the capture names as the default (`defaultTemplate`) becomes
  the database's `defaultTemplate`.

Findings with `--notion-meta` (kind: meaning): `meta_file_skipped` (a `*.json` that is not a capture),
`database_without_metadata` (a CSV no capture describes: imported from the CSV alone), `metadata_without_export` (a
capture no CSV matches: nothing imported), `property_not_imported` (person, relation, rollup and other types Basa
has no property for: the property and its values are left out), `property_type_approximated` (`email`,
`phone_number` as `text`, `status` as `select`), `formula_not_accepted`, `formula_reference_unresolved`,
`date_format_dropped`, `view_type_approximated` (chart, map and other views as a table; a timeline is imported as a
timeline),
`view_detail_dropped` (a filter, sort or board column on something not imported; a calculation Basa lacks, one on
a property that is not imported, or one under a view that is not a table; a timeline zoom Basa lacks; and
`manual row order`, once for each later unsorted view whose top-level `page_sort` orders live rows differently
from the database's first view: Basa keeps one shared row order, not a separate order per view), `view_filter_not_flattened`
(nested filter groups do not fit one level: all the leaves are kept, combined with the outer operator),
`option_not_in_schema` (a value whose option the schema lacks: the option is added), `row_not_in_export`,
`export_row_not_in_notion`, `inline_database_unlinked` (no page links the CSV: no embed), `file_times_not_set`
(a page file's times could not be set: the page is written), `date_time_dropped` (a date property has values with a
time of day: the days are kept), `template_imported` (a template page was made; its block count, child pages included, and its subpage count),
`template_block_not_converted` (blocks of a type Basa has no block for, or a block the capture could not read: the
plain text they have is kept; one finding per template and type, with the count), `template_not_captured` (Notion
lists a template the capture does not hold, usually a capture made before templates were captured: not imported).

### 5.2 `workspace check`

`basa workspace check --workspace <dir>`

Opens the workspace read-only, builds the index and verifies the page envelope (ENV-10). It creates and
changes nothing under the workspace root: the local state directory is outside it (ST-1, ST-4), so no entry is
excluded from that check. Output is
always JSON, and the directory is `--workspace`, as for every command.

| Field | Meaning |
|---|---|
| `pages` | pages found, with `folder_only_pages` (no file) |
| `read_only` | `[{ "path", "reason" }]` for pages the mapping cannot read in full; `reason` is one of LIM-6's |
| `duplicate_ids` | `[{ "id", "kept": "<path that keeps the id>", "reassigned": [<paths>] }]` (the scan's `duplicate_id`): each reassigned path gets a new id in the index and is not written (FORMAT.md, "Duplicate ids") |
| `invalid_ids`, `invalid_orders` | `[<path>]` of pages whose `id:` fails ID-1 or whose `order:` fails KEY-7; each is ignored and reported |
| `duplicate_block_ids` | `[{ "path", "block_id" }]` for a `^id` carried by two blocks of one page (BID-7) |
| `scan_truncated` | `null`, or `{ "limit", "path" }` when the walk stopped at 200,000 entries or depth 64 (LIM-5) |
| `ranges` | `{ "checked": N, "violations": [{ "path", "kind": "gap" or "overlap" or "group_not_allowed" }] }`: spans must partition each file and only allowlisted groups share a span (ENV-5, ENV-7) |
| `conflict_copies` | `[{ "path", "of" }]`: conflict copies found (SCAN-1), kept out of the other counts |
| `legacy_registry` | `{ "state": "absent" }` or `{ "state": "carried_over", "ids": N }`: whether the workspace holds the registry that the older layout kept in its own folder (page ids and sibling order for pages whose files have no `id:`), and how many pages it lists |

Exit 0 whatever the findings.

```json
{
  "vault": "/path/to/vault",
  "pages": 128, "folder_only_pages": 4,
  "read_only": [ { "path": "Archive/Huge.md", "reason": "over_limit" } ],
  "duplicate_ids": [ { "id": "k3f9a2", "kept": "Projects/Plan.md", "reassigned": ["Projects/Plan copy.md"] } ],
  "invalid_ids": [], "invalid_orders": [], "duplicate_block_ids": [], "scan_truncated": null,
  "ranges": { "checked": 128, "violations": [] },
  "conflict_copies": [],
  "legacy_registry": { "state": "absent" }
}
```

### 5.3 `mcp`

`basa mcp --workspace <dir> [--writer <name>] [--tools <name,...>]` starts the MCP server (section 6). Whether its writer may change a schema
is set by the entry for that writer in `writers.json` (section 4.30). It prints nothing to
standard output except MCP messages. A start-up failure (workspace not found) writes a message to standard
error and exits 1.

For a smaller discovery response, pass `--tools read_page,edit_page` or another comma-separated set of
tool names. Omit the flag for every tool. Empty, unknown or duplicate names are startup argument errors
(exit 2). The selected tools keep their definitions and section 7 order. A direct `tools/call` for an
unlisted name gets the same `-32602` error as an unknown tool. Restart the stdio process with a different
list to change the selection. This is not access control: resources, prompts, operations inside `apply_batch`
and the hub's `/mcp` endpoint are unaffected.

### 5.4 `--format json|table|md|text`

`json` is the default and is identical to omitting the flag. `table` (aligned text) and `md` (Markdown)
display selected columns from `list_pages`, `search_pages`, `list_rows`, `list_tags`, `list_tasks`,
`changes_since`, `backlinks`, `page_history`, `list_templates`, `list_files`, `list_agent_changes` and
`list_conflicts`. Use JSON for the complete reply, including cursors,
groups and aggregates. Errors and all other tool replies stay JSON, and the format does not change exit
codes. `text` is for reading in a terminal: those lists as the same table, the text of a page or file as it is, a diff
as signed lines, and any other successful reply as `name: value` lines without its empty fields. It also applies to
`sync`, `import notion`, `workspace check` and `doctor`. Its layout may change; a program reads JSON. `page read --format blocks|markdown|tree` still selects the read content and is independent of
the global output format. The flag does not change the MCP or HTTP response.

### 5.5 `watch`

`basa watch --workspace <dir>` uses the workspace watcher that also runs in `basa mcp`. It prints and flushes one
JSON line per change batch until interrupted. `changed` and `removed` are sorted lists of entries by
workspace-relative path. `class` is `coordinated` when the journal can attribute the change, `direct` when
the watcher saw a change with no matching commit, or `unknown` when classification could not be made.
Only a matched commit has `writer`. Watcher diagnostics go to standard error.

```json
{"changed":[{"path":"Projects/Plan.md","class":"coordinated","writer":"planner"}],"removed":[]}
```

### 5.6 `completions`

`basa completions zsh|bash|fish` prints the named shell's command completions without opening a workspace.
Store the Zsh output as `_basa` in a directory in `fpath` before `compinit`. Source the Bash or fish
output in the corresponding shell, or save it in that shell's completions directory.

### 5.6a `skill`

`basa skill print` writes the Basa skill (a `SKILL.md` for coding agents) to standard output.
`basa skill install [--to claude|codex|agents|<dir>] [--force]` writes it as `basa/SKILL.md` in a skills folder:
`claude` (the default) is `~/.claude/skills`, or `$CLAUDE_CONFIG_DIR/skills`; `codex` and `agents` are
`~/.agents/skills`; any other value is the folder itself. The reply is `path` and `result`: `installed`, `updated`,
`unchanged`, or `kept` for a copy the person edited, which only `--force` replaces. Neither opens a workspace, and
there is no MCP tool for it.

### 5.7 `doctor` and hub token identity

`basa doctor --workspace <dir> [--hub <url>] [--token <token>] [--search-index status|clear|rebuild] [--format table]`

`search_index` reports the health of the local relevance index. `--search-index clear` drops derived search data;
`--search-index rebuild` regenerates it from the current workspace. Neither command changes notes or permissions.
If the index does not fit the storage budget, search still uses the same ranking over the visible content.

Checks that the workspace opens, its state directory is writable, the workspace lock can be taken and released,
and the journal and base store are readable. If `--hub` is omitted it uses the URL in the sync config
(`<state>/sync/hub.json`), if present. With a hub URL it checks reachability, verifies the supplied token,
and verifies that it is a **device** token suitable for sync. The token is not stored by Basa. It is sent
over HTTPS, except to `http://127.0.0.1` for a local hub. Doctor does not perform a sync.

The JSON report is `{"ok":true|false,"checks":[...]}`. Each check has `check`, `status` (`ok` or `fail`),
`message` and `fix` (`null` on success). `--format table` renders these checks in an aligned table.
Exit 0 when all checks pass, 1 when a check fails (2 for invalid invocation).

Doctor calls the authenticated hub route `GET /v1/whoami`. Both
token kinds receive HTTP 200 with `{"writer":"laptop","kind":"device"}` or `kind: "agent"`. A missing,
unknown or revoked token gets HTTP 401. The route reads only the authenticated identity.

### 5.8 `blocks --schema`

Print the display-block descriptor as JSON without opening a workspace. It contains `maxBytes`, `fenceBody` and a `blocks`
map. Each entry declares its syntax and the schema for its YAML mapping or normalized callout fields. A malformed
known block produces an entry in the landed write's `warnings` list, not a rejected write. See [FORMAT](FORMAT.md#display-blocks).

## 6. MCP binding

- **Transport.** stdio, as the MCP stdio transport specifies
  (<https://modelcontextprotocol.io/specification/2025-11-25/basic/transports/stdio>): one JSON-RPC
  message per line on standard input and output, no embedded newlines, logs on standard error only, exit
  when standard input closes. On the hub, `/mcp` uses
  [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http):
  - Every request needs `Authorization: Bearer <token>`. An `Origin` header, when present, must match an
    explicit `basa serve --allow-origin <origin>` entry, or the hub returns `403`. The default allowlist
    is empty. CLI and other clients that omit `Origin` do not need an entry.
  - `POST` accepts one JSON-RPC message. Without `Accept: text/event-stream`, it returns the same single
    JSON reply as before. If the client accepts SSE, it receives the reply as one `data:` event and the
    stream closes. Accepted JSON-RPC notifications and client responses get `202` with no body.
  - An `initialize` reply includes `MCP-Session-Id`. Sessions belong to the authenticated token, live only
    in hub memory, and expire after 30 minutes without a request carrying the ID. A request carrying an
    unknown or expired ID gets `404`; reinitialize without it. POST does not require a session ID.
  - `GET` with `Accept: text/event-stream` and a session ID opens a stream for server notifications and
    keep-alive comments. Opening another GET stream for the session closes the old one. The hub does
    not currently publish resource updates on this stream. `DELETE` with the session ID ends the
    session and closes the stream, returning `204`. The hub does not replay SSE events.
  - `MCP-Protocol-Version` may be omitted; when supplied it must be `2025-11-25` or the hub returns `400`.
- **Protocol version.** Only **2025-11-25** is implemented: the server answers the `initialize`
  handshake with that `protocolVersion`, then `tools/list` and `tools/call`
  (<https://modelcontextprotocol.io/specification/2025-11-25/server/tools>). A request for another version
  gets the server's own version in the `initialize` result, as that revision specifies. Revision 2026-07-28
  (`server/discover`, per-request `_meta`, `resultType`) is not implemented. No call depends on an earlier one, so a client that restarts the process between a read and a write
  loses nothing: the base store holds what the read handed out.
- **Writer.** On stdio, one name per server process, `--writer` (default `mcp`); the door sets it.
  Run one server per agent with its own name. On the hub, the authenticated token names the writer, and its
  `schema` flag is the schema grant for every call of every session of that token.
- **Capabilities.** `tools: {listChanged: false}`, `resources: {subscribe: true, listChanged: false}`,
  and `prompts: {listChanged: false}` over stdio. The hub's `/mcp`, including its Streamable HTTP sessions,
  supports resource reads and prompts but advertises `resources.subscribe: false`. The stdio process has a
  live file watcher, which also lets `read_page` report `class: "direct"` (section 3.2). No logging capability. `tools/list`
  returns the tools in the order of section 7, with the argument names, types and bounds of
  section 4 as `inputSchema` (`additionalProperties: false`). Every tool also declares an `outputSchema`
  for `structuredContent`, generated from the reply shape attached to its entry in
  `crates/app/src/door/table.rs`. The shapes in `crates/app/src/door/output.rs` cover the tool replies in
  section 4, including write outcomes (section 3.3) and refusals (section 3.7). Reply objects allow
  additional properties so clients can accept additive keys.
- **Instructions.** The `initialize` result carries `instructions`: the "Essentials" section of the primer
  [../docs/agent-guide.md](../docs/agent-guide.md) (the read, edit, check loop, where `base_revision` comes from,
  conflicts, block addresses, the Markdown conventions, writer names) and a pointer to `basa guide` for the rest.
  Every tool's `description` says what it is for, what to pass and what to do with the reply, and ends with
  `Example arguments:` and a complete valid `arguments` object; the properties of `inputSchema` and of an
  operation carry descriptions too (section 2.4).
- **Result.** For every `tools/call`: `structuredContent` is the reply object of section 4, `content` is one
  text item holding the same JSON on one line (the specification's compatibility rule), and `isError` is
  set by the table of section 3.7. A compact reply uses the same two representations.
- **Errors.** An unknown tool, or a request that is not a valid `CallToolRequest`, is a JSON-RPC error
  (`-32602`). Everything else, including `invalid` and `not_found`, is a tool result with `isError: true`
  and the reply shape of section 3.7, as the tools specification directs for validation and business
  errors.
- **Annotations.** `readOnlyHint: true` on `list_pages`, `read_page`, `search_pages`, `list_tags`,
  `get_graph`, `list_rows`, `page_history`, `page_diff`, `describe_database`, `changes_since`, `backlinks`,
  `list_tasks`, `list_personal_tasks`, `list_templates`, `list_files`, `read_file`, `list_agent_changes`,
  `list_conflicts`, `sync_status`; `destructiveHint: false` on `create_page`,
  `create_row`, `append_to_page`, `todays_note`, `sync_hold`, `sync_release`, `add_attachment`, `untrash_page`, `add_property`, `apply_template`, `duplicate_page`, `save_template`,
  `create_template`, `create_personal_task`; `destructiveHint: true` on `edit_page`, `trash_page`,
  `update_row`, `upsert_row`, `update_page_tags`, `restore_page`, `move_page`, `rename_page`, `update_property`, `save_view`, `apply_batch`,
  `reschedule_task`, `reschedule_personal_task`, `update_page_settings`, `complete_task`, `update_personal_task`, `revert_change`; `idempotentHint: false` on every write. Clients treat annotations
  as untrusted hints.
- **Many processes.** Any number of `basa` processes, MCP or CLI, may use one workspace at once; they
  coordinate through the workspace lock and the base store.

### Resources

The [2025-11-25 resources binding](https://modelcontextprotocol.io/specification/2025-11-25/server/resources)
lists `basa://guide`, the embedded [agent guide](../docs/agent-guide.md) as `text/markdown`, and
`basa://blocks/schema`, the same `application/json` descriptor as `basa blocks --schema`.
`resources/templates/list` exposes `basa://page/{id}` (`text/markdown`, the `content`
of `read_page` with `format: "markdown"`) and `basa://db/{id}/schema` (`application/json`, the whole
`describe_database` reply serialized as JSON text). Use a page or database id, not its title or path.
Pass `{"uri":"basa://page/<id>"}` to `resources/read`; its `contents` array holds one `uri`, `mimeType`,
and `text` object. An unknown URI or a missing or trashed resource returns JSON-RPC `-32002`
with the requested URI in `error.data.uri`.

On stdio, `resources/subscribe` and `resources/unsubscribe` take the same URI argument and return
`{}` on success. Subscriptions are scoped to the connection. The live watcher refreshes the workspace
and sends `notifications/resources/updated` with `params.uri` once per batch for each subscribed
page file that changed; a schema URI tracks its database page file, not its rows. A removal or rename
also notifies subscribers. Neither the embedded guide nor the block descriptor changes during a connection.

### Prompts

The [2025-11-25 prompts binding](https://modelcontextprotocol.io/specification/2025-11-25/server/prompts)
lists names, descriptions and argument requirements in `prompts/list`. `prompts/get` accepts `name`
and an optional `arguments` object of strings. It returns user-role text messages to guide the client,
not tool results: retrieving a prompt does not edit the workspace.

| Prompt | Arguments | Workflow |
|---|---|---|
| `weekly_review` | optional `since` (`YYYY-MM-DD`, inclusive, UTC) | Review the retained coordinated changes with `changes_since` and the open tasks with `list_tasks`; summarize without writing. |
| `triage_inbox` | none | Read the top-level `Inbox` notes page, file each item, and remove only items successfully filed. |
| `file_conversation` | required `conversation`, `app` (`chatgpt`, `claude` or `basa`), `model`; optional `url` | Preserve the turns under `Sources`, assign block ids, and link filed statements from `Topics`. The prompt requires `idempotency_key = <app>:<conversation id>:<turn index>` on every write (section 3.8): one `apply_batch` under a turn's key for that turn's writes, and `source` and `ids` in place of the turn index for the two writes that file no single turn. |

An unknown prompt name, missing required argument or invalid argument returns JSON-RPC `-32602`.

### Tool wire example

Wire example (2025-11-25, after the `initialize` handshake), for the applied edit of section 4.5:

```json
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"edit_page","arguments":{"page":"k3f9a2","base_revision":"722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9","ops":[{"op":"replace","target":{"heading_path":["Plan","Week 2"],"index":0},"markdown":"Ship the CLI and the MCP server."}]}}}
```

```json
{"jsonrpc":"2.0","id":7,"result":{"content":[{"type":"text","text":"{\"outcome\":\"applied\",\"path\":\"Projects/Plan.md\",\"revision\":\"95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58\",\"base\":\"722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9\",\"noop\":false,\"cleared\":[],\"id\":\"k3f9a2\",\"id_persisted\":true,\"title\":\"Plan\",\"results\":[{\"block_id\":null}]}"}],"structuredContent":{"outcome":"applied","path":"Projects/Plan.md","revision":"95b2b0380ab5be1db6f19808b474a6cb207dcfededc0f9cd59fc04aa225fcc58","base":"722d8895ec9b3c45e4913f3d08cfb2a69e38ef0e6b6836eea320d1309315c0f9","noop":false,"cleared":[],"id":"k3f9a2","id_persisted":true,"title":"Plan","results":[{"block_id":null}]},"isError":false}}
```

## 7. Command to tool mapping

The tools in the order `tools/list` returns them.

| MCP tool | CLI command | Kind | Core `change` | Notes |
|---|---|---|---|---|
| `list_pages` | `page list` | read | | the children of a page, the meetings, the trash or the favorites, paged; a page is named by id or path, never by title |
| `read_page` | `page read` | read | | `revision`, `class` (`coordinated`, `direct`, `unknown`), blocks, `conflict_copies`; a stored `revision` can be read; `content` is the body only |
| `search_pages` | `search` | read | | structured snippets and `best_block` |
| `create_page` | `page create` | write | `Replace`, `base: None` | `properties` for database parents; no `base_revision`; over-limit content is rejected |
| `edit_page` | `page edit` | write | `BlockOps` or `Replace` | block operations or whole-body replace, each naming `base_revision` |
| `append_to_page` | `page append` | write | `BlockOps` | names `base_revision`; no whole-page re-serialization |
| `trash_page` | `page trash` | write | `Trash` | names `base_revision`; conflicts instead of trashing a changed page |
| `todays_note` | `page today` | read, creates | `Replace`, `base: None` | `date`, `created`, `revision` |
| `list_tags` | `tags` | read | | `count` only |
| `get_graph` | `graph` | read | | `focus` and `depth` go together |
| `list_rows` | `db rows` | read | | filters, sorts, groups and calculations over a database's rows |
| `update_row` | `db update-row` | write | `FrontmatterPatch` | only the row's frontmatter changes |
| `update_page_tags` | `page tags` | write | `FrontmatterPatch` | the page's `tags:` |
| `page_history` | `page history` | read | | the journal, history snapshots and the base store |
| `page_diff` | `page diff` | read | | the core's `diff_pages` over two versions |
| `restore_page` | `page restore` | write | `Replace`, base: the current revision, `snapshot: Always` | puts a version back; the replaced version stays in the history |
| `sync_hold` | `sync hold` | device state | | the hub answers `not_supported` |
| `sync_release` | `sync release` | device state | | releases the writer's own hold |
| `add_attachment` | `file add` | write | `Vault::store_attachment` (no page) | stores a new text file under `attachments/` |
| `describe_database` | `db describe` | read | | properties and saved views without their rows |
| `create_row` | `db create-row` | write | `Replace`, `base: None` (through `create_page`) | values checked against the schema |
| `upsert_row` | `db upsert-row` | write, or none | `FrontmatterPatch` against the row's current revision, or `Replace`, `base: None`; no write when nothing differs | creates, updates or refuses by `match` |
| `changes_since` | `workspace changes` | read | | coordinated journal commits after a cursor |
| `backlinks` | `page backlinks` | read | | passages that link to a page, with block addresses |
| `list_tasks` | `tasks` | read | | tasks across the workspace, filtered |
| `reschedule_task` | `task reschedule` | write | page revision and checkbox index | set or clear a page task's due date and optional reminder |
| `move_page` | `page move` | write | none: `Vault::move_page` (the app's `page.move`) after a check of the file's revision | rewrites links that stop resolving |
| `rename_page` | `page rename` | write | none: `Vault::rename_page` (the app's `page.rename`) after a check of the file's revision | rewrites links that stop resolving |
| `untrash_page` | `page untrash` | write | none: `Vault::restore_page` (the app's `page.restore`) | the trash's restore, not `restore_page` |
| `add_property` | `db add-property` | write | `FrontmatterPatch` of `database`, planned by the core's `database.set`; only for a writer holding the schema grant | |
| `update_property` | `db update-property` | write | as `add_property`, then one `FrontmatterPatch` per row that a rename, a conversion, an option edit or a new ID prefix moves | |
| `create_database` | `db create` | write | `create_page` with a `database:` schema; only for a writer holding the schema grant | |
| `save_view` | `db save-view` | write | as `add_property` | |
| `list_templates` | `template list` | read | | the workspace's templates |
| `apply_template` | `template apply` | write | `Replace`, `base: None` | creates a new page or row from a template |
| `apply_batch` | `batch apply` | write | one record of file effects (`batches/<id>.pending.json`, section 4.33) whose fsync is the commit point; each effect then lands as a write of the workspace with its journal lines tagged `batch:<id>` | planned on a scratch copy of the workspace, so every write tool but `add_attachment` and the personal task tools is a call of it |
| `duplicate_page` | `page duplicate` | write | none: `Vault::duplicate_page` (the app's `page.duplicate`) | the page and its subpages, beside it |
| `update_page_settings` | `page settings` | write | `FrontmatterPatch` | icon, cover, favorite and hidden tasks |
| `save_template` | `template save` | write | none: `Vault::copy_page` (the app's `page.saveAsTemplate`) | a copy under Templates |
| `create_template` | `template create` | write | none: `Vault::create_template` (the app's `page.createTemplate`) | an empty template for a database |
| `complete_task` | `task complete` | write | page revision and checkbox index | check or uncheck a page task |
| `create_personal_task` | `personal-task create` | write | none: the task's own file | the hub answers `local_only` |
| `update_personal_task` | `personal-task update` | write | none: the task's own file, against its revision | the hub answers `local_only` |
| `list_files` | `file list` | read | | files that are not pages; the hub answers `local_only` |
| `read_file` | `file read` | read | | the text of one; the hub answers `local_only` |
| `list_agent_changes` | `change list` | read | | what the app's Inbox lists |
| `revert_change` | `change revert` | write | `Replace`, base: the current revision, `snapshot: Always` | undoes one change by a three-way merge |
| `list_conflicts` | `workspace conflicts` | read | | conflict copies and the pages they copy |
| `sync_status` | `sync status` | read | | this device's sync files; the hub answers `not_supported` |
| none | `sync` | sync | | CLI only: one cycle with a hub |
| none | `serve` | server | | CLI only: the hub for sync and the HTTP door |
| none | `import notion` | write | | CLI only (section 5.1) |
| none | `workspace check` | read | | CLI only (section 5.2) |
| none | `mcp` | server | | the MCP server itself |
| none | `help`, `guide` | text | | CLI only: per-command help and the agent primer (section 2.4) |
| none | `watch` | stream | | CLI only: JSON lines for watcher batches (section 5.5) |
| none | `completions` | text | | CLI only: shell command completions (section 5.6) |
| none | `doctor` | diagnostic | | CLI only: workspace and sync health (section 5.7) |

## 8. Checks that exercise the contract

Each row names a behaviour of this contract, the commands that exercise it through the real binary, and what the
replies show.

| Behaviour | Exercised with | Observed in the reply |
|---|---|---|
| Two processes write the same page concurrently | in a loop: `page read <p>`, then `page edit <p> --base-revision <rev> --ops ...` or `page append`, from two processes with different `--writer` | every call is `applied` or `merged`; a same-block collision is `conflict` with `conflict.file` on disk beside the page, whose bytes are the incoming version; every marker is in the final page or in a copy |
| Two MCP clients read one revision then both write; repeat with a restart | `read_page`, then `edit_page` from two `basa mcp` processes; kill and respawn the second between its read and write | the second reply is `merged` or `conflict`, never `applied`; a never-handed-out `base_revision` is `conflict` with `base_missing: true` |
| A direct overwrite is reported as direct | with a `basa mcp` server running (its watcher observes the change), overwrite the file with a raw write during the run, then `read_page` and a stale `edit_page` through that server. A one-shot `page read` from a fresh process cannot observe it and answers `unknown` | `class: "direct"` on the read and `against_class: "direct"` on the write; the overwrite is never reported `merged` or `coordinated` |
| A one-block edit changes only that block's bytes, in CRLF, BOM and no-final-newline variants | `page read --format blocks` for the ranges, `page edit` with one `replace` | the file differs from the base only inside the block's `range`; a page that already carries an `id:` gets no lazy `id:` (ID-5), so the frontmatter stays as it was; a block edited in a lossy case keeps its features |
| An edit by heading path lands after another writer inserted a block above | writer A `page read`; writer B `page edit` with `insert_before`; A `page edit` with a heading-path `target` and A's base | `merged`, with the replaced text in the intended block. `assign_id`, then `replace` by `block_id`, on a paragraph, list, table, quote and code block writes the id once (`results[].block_id`), and a later read shows it |
| Over-limit `create_page` and `edit_page`, over MCP and CLI | `page create` and `page edit` with an oversize `--content-file`; the same two tools | `outcome: "rejected"`, `code: "over_limit"`, CLI exit 4; the file hash is unchanged |
| An agent changes one database row through the CLI and through MCP | `db rows`, `page read <row>`, `db update-row`; `list_rows`, `read_page`, `update_row` | `applied` with a new revision; the row's file hash before and after differ |

Further checks: `page edit` on an oversize page returns `read_only`, exit 4; `page edit` on the copy of a duplicate id
writes the new `id:`; `workspace check` reports the duplicate; `page today` twice returns `created: false` and the same
revision the second time.
