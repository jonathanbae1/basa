# Workspace format

This is the reference for the on-disk format of a Basa workspace: which files make a page, how a page file maps to a document, and the rules that code and tests cite by identifier (`LIM-1`, `ENV-3`, and so on). A workspace (called a vault in older versions, and still in code identifiers) is an ordinary folder of Markdown files that other tools, such as Obsidian, can read and edit.

## Files and layout

A page is `Title.md`, with children in sibling directory `Title/`; canvas pages instead use `.canvas`. A folder with child pages or an empty folder can itself represent a page without a note. The top-level `attachments/` does not become a page unless it contains notes.

Names are sanitized; daily notes use their date as filename, duplicate names get numeric suffixes, and case-insensitive collisions with reserved paths are avoided. A name that was valid once stays stable. A parent rename moves its folder and descendants, with moves planned parent first. Relative paths use `/`; attachment references may be resolved relative to the page. Individually trashed pages go under `.trash/`, with descendants under the moved directory.

**Workspace folders.** An ordinary note can opt into the folder overview with `basaFolder: true` in its frontmatter. Its body is the folder's own note. Removing that key restores the document view without moving the note or its children. A directory without a sibling note opens as a folder. A note with subpages is not automatically a folder.
Connecting an external project to a directory-only folder for the first time gives it a sibling Markdown file with its `id`, any existing `order` key, and `basaFolder: true`. This gives the connection the same folder identity on every device. Opening or browsing a directory alone does not create that file.

**Workspace settings and connections.** `Basa Workspace/` holds synced JSON records, not pages. The
apps write the workspace name, icon, color and Home section layout separately (`name.json`,
`icon.json`, `color.json`, `home.json`). A portable connection has its own `connection-<key>.json`,
where `<key>` is the lowercase SHA-256 of the UTF-8 folder page ID, a zero byte and the connection ID.
Version 1 connection records identify `folder`, `id`, `kind` and `name`; only web links carry `url`.
Local checkout and directory paths are device settings, never part of a connection record. A missing
local binding does not delete a connection. Existing device-only links and links with a query or fragment
stay local. A folder's overview layout has its own `folder-<key>.json`, where `<key>` is the lowercase
SHA-256 of the UTF-8 folder page ID. Version 1 folder records contain `version`, `folder` and `sections`;
`sections` uses the same rules as the Home layout: order is kept, a `-` prefix hides a section, unknown
entries are kept, and an entry with `_` carries the options of a section. The sections are `pages`, `tasks`
and `connections`. `-icon` hides the icon above the title, `header_wide` puts the cover across the top, and
`pages_cards` shows pages that hold others as cards. `cover_<scene>_<ink>_<seed>` is a drawn cover, with
eight hexadecimal digits as its seed, and `cover_none` hides the cover; both leave the page's own `cover:`
as it is. Conflict copies are not active settings.

**Personal tasks.** `Basa Tasks/` contains one synced JSON file per personal task and `lists.json` for
the lists. These are distinct from checkboxes stored in Markdown page bodies. Preserve both directories
when moving or backing up a workspace. A monthly or yearly task set for the 29th, 30th or 31st falls on
the last day of a shorter month. While `due` is such a shortened day the task file holds `repeat_day`, the
day it is set for, so the next longer month returns to it; otherwise the key is left out.

**Trash.** A page in `.trash/` keeps its bytes, its `id:` and its subpage folder, and the folder and its conflict copies take the name the page got there (`A 2.md`, `A 2/`, `A 2 (conflict ...).md`). Only a page directly in `.trash/` is a trash entry; what is below it went with it. The index's `trashed_at` of an entry is its file's modification time, which a move keeps; the Trash view shows the journal's time of the move when the journal still has it. There is no registry of where a trashed page was: a restore reads the old path from the journal's `deleted` and `created` lines of the move and puts the page there if a page outside the trash still has that folder, else at the top level, with a numeric suffix on a name that is taken. Deleting a trash entry for good removes the file, the folder, the copies and the local history, never an attachment.

**The workspace's own folder.** `.basa/` at the workspace root holds what Basa stores in a workspace besides pages and attachments, such as the editor's property types (`property-types.json`). It is not synced: the sync walk and the hub leave hidden paths out, so each device keeps its own. Page ids and sibling order are not kept there; they live in the page files (see "Page ids and sibling order"). Workspaces written before 2026-12 use an older folder instead; see "The older layout".

**Reviewed conflict copies.** Marking a saved copy as reviewed leaves both the page and the copy in place. The desktop
writes one ordinary synced file per acknowledgement, `Basa Reviews/<key>.json`. The key is the lowercase SHA-256
hex digest of the UTF-8 sync path key of the copy, a zero byte, and the lowercase SHA-256 hex digest of the exact
bytes displayed. The file contains `{"version":1,"reviewed":true}` followed by one LF. Devices can independently
review different copies without modifying a shared list. A new path or different bytes require another review.
These files carry no page text and do not resolve an active save conflict. Older clients can sync them as ordinary
files without understanding the acknowledgement.

## Page files and frontmatter

Frontmatter opens with a first-line `---`, closes with `---` or `...`, and contains a YAML mapping. Missing or unclosed delimiters make the whole input body; malformed YAML or a non-mapping produces an error and a read-only page. Managed keys are `title`, `icon`, `kind`, `tags`, `tag`, `database`, and `cover`, together with the Basa keys `id`, `order`, `favorite` and `hideTasks` (ID-6, FAV-1, HIDE-1); aliases are also reserved against database-property names, but otherwise kept as extra frontmatter. `title` is written only when different from the filename-implied title; icon, cover and nonempty tags are optional. Tags accept a list, a string or comma-separated strings, with optional `#`.

Unknown keys and their order are kept, and when parsed values have not changed the original head is reused. Otherwise changed keys are updated one by one in the YAML document, keeping unchanged styles and comments where the YAML library permits; if in-place editing is not possible the entire frontmatter is written again (ID-4). The unchanged body is concatenated without normalization; removal of all keys removes frontmatter.

Kinds are `page`, `journal`, `templates`, `database`, and `canvas`; only journal, templates and database are written as Markdown `kind`, while a canvas uses a separate extension. A database is a page whose immediate children are row pages. Its frontmatter `database` contains `properties` with `id`, `name`, `type`, optional `options`, formula and display settings, plus `views` with ids, names, types and optional filters, sorts, grouping, date property, hidden fields and widths. Row values are frontmatter keys named after the database properties; matching prefers exact spelling and then case-insensitive spelling.

| Property | On disk and reading |
|---|---|
| text, url | Scalar text; nonempty scalars are read as text. |
| number | YAML number; numeric strings accepted on read, nonfinite values rejected. |
| checkbox | `true` is written; false is omitted. Read accepts true and strings `true`, `yes`, `x` ignoring case. |
| select | Option name as scalar; match names case-insensitively, creating new options when necessary. |
| multiSelect | List of option names; reading also accepts comma-separated text, deduplicating option ids. |
| date | Date text; read takes a leading `YYYY-MM-DD`. |
| relation | List of quoted wiki-link strings such as `"[[Page]]"`; reading also accepts comma-separated strings and strips aliases, deduplicating up to 500. |
| formula | Definition is stored in the schema; computed row values are not written. |

Empty/null values are omitted, as are empty select lists and false checkboxes.

Conversation source pages use ordinary extra frontmatter keys: `source_app` (`chatgpt`, `claude`,
or `basa`), `source_url` (omitted when the source has no URL), `source_model`, and `captured`
(`YYYY-MM-DD` text). These keys are not managed by Basa and use the same YAML mapping as other extras.

## Markdown mapping

Basa parses CommonMark with HTML, tables and strikethrough enabled. A block that a write changes is serialized afresh, so its syntax is not generally byte-preserved; a block the write does not change keeps its source bytes. Markdown nodes include headings, paragraphs, quotes, lists, code fences, horizontal rules, tables and inline bold, italic, strike, underline, code and links. Basa emits `-` bullets (`+` for a checklist, TASK-7), numbered lists using `.`, fenced code and `---`; empty paragraphs between blocks are `<br>`. Inline line breaks can also use `<br>` so that the next line stays in the same paragraph even when it begins with Markdown syntax such as `1. ` or `> `.
When editing a page, adjacent lists of one kind need distinct markers to keep them separate. Basa uses `*` or `-` for bullets and to-dos and `)` or `.` for numbered lists, taking account of the surrounding source. Two checklists in a row have no other marker, and such a write is refused (`block_sequence`).

| Feature | Read/write representation |
|---|---|
| Wikilinks | `[[target#anchor\|alias]]` and `![[target]]` embeds; resolved links carry a page id in the tree, and serialization uses current target/title callbacks or stored target. Unique names serialize short; ambiguous names use full paths. |
| Callouts | `> [!type\|metadata]+ Title`, optional fold `+`/`-` and `icon:` metadata; Notion `<aside>` is also read. |
| Math and highlighting | `$inline$`, `$$` display blocks, `==highlight==`; colored text and highlights use HTML spans/marks with palette colors. |
| Paragraph ids | A final whitespace-delimited `^id`, 1–64 letters, digits or hyphens, is a paragraph attribute; a nonempty paragraph writes it back. Block ids of other block types are in BID-1 to BID-8. |
| Columns and details | Columns use `<div data-columns>` and nested `<div data-column>` wrappers; toggles use `<details>` with optional `open`, `<summary>` and optional heading tags. LAY-1 gives the exact form of columns. |
| Tables | Pipe tables use the first row as header, and the editor's table controls keep row 0 as the header. `<!-- header-column -->` marks a first header column; lists inside cells use HTML tags, pipes are escaped, line breaks use `<br>`. Serialization emits unaligned `---` separators, or `:---`, `:---:`, `---:` where a column has an alignment. |
| Tasks | Empty `[ ]`, `[]`, nonbreaking-space and checked `[x]`/`[X]` prefixes are recognized; output is `- [ ]` or `- [x]`, and `+ [ ]` or `+ [x]` for a checklist (TASK-7). Mixed ordinary and task items are split. TASK-6 gives the exact box. |
| Images and attachments | Markdown images and wiki embeds resolve files; image sizes in alt text accept `alt\|300`, `alt\|300x200`, or embed numeric size, and serialization writes width as `![alt\|300](path)`. Standalone non-image files become attachment blocks; inline file links remain links. |
| Comments and tags | `<!-- toc -->` becomes a table-of-contents node; `<!-- header-column -->` modifies a table. Other block HTML, including comments, is stored as a raw block; inline `#tag` remains text, with tags also read from frontmatter. |

Cases that many Markdown mappings lose are kept: table column alignment, link and image titles, reference-style links and images (with their definitions), inline HTML, footnote references and definitions, a standalone `<video>` line, and a custom task state such as `[/]`. Their tree form is described in `spec/fixtures/e2/README.md`, and each case is a fixture there. A block the write does not change keeps its original bytes, including the padding of table cells and the dashes of a separator row; an edited block is serialized afresh, and a reference link inside a `<details>` or `<aside>` body is then written as an inline link.

## Encoding and limits

The workspace layer reads page files as bytes. Bytes that are not valid UTF-8 are decoded lossily for display and the page is read-only (UTF-1 to UTF-4). A page file larger than 32 MiB is not read at all (LIM-3). A leading UTF-8 byte-order mark (U+FEFF) is removed even when there is no frontmatter, and frontmatter delimiters accept LF and CRLF. The mapping normalizes CRLF and lone CR to LF internally and the Markdown it generates uses LF, but every reported offset refers to the file as stored (ENV-11). A frontmatter patch keeps the bytes it does not change (ID-4).

Limits count bytes of UTF-8, not characters or UTF-16 code units, and input over a limit is rejected explicitly, never truncated; LIM-1 to LIM-6 give the values and what happens when one is exceeded.

## Page ids and sibling order

Each page carries an immutable `id:` and, once its sibling set has been reordered by hand, an `order:` key in its frontmatter. Both are written only when needed, so scanning a workspace changes no file. The first manual reorder of a sibling set gives every sibling a key; after that a move writes only the moved page. Equal keys are ordered by `id`, and pages without a key sort after keyed ones by title. A copied page with a duplicate id is given a new one, and a folder-only page gets a frontmatter-only `Folder.md` when it first needs an id or key. Because both live in the page, they travel with the file through sync, git and moves, and merge like any other frontmatter key. The exact key alphabet, the length limit and the rebalancing rule are in "Order keys" below.

## Block identity across the bridge

The editor and the app exchange page changes over the bridge (`spec/BRIDGE.md`). Nothing about this section is written to page files.

- Each top-level block of an open page has an ephemeral id that lives for one load of the page:
  `b<generation>-<index>` at load, where `generation` counts page loads in the web view and `index` is
  the block's position. The core computes the same ids from the order of the blocks it sent, so it maps
  an id to the block's source range by position at load and never stores ids.
- While the page is open, an id follows its block through edits: the same node object keeps its id
  (moves included); an edited block keeps it through a split (the half holding the old start) and a
  join (the upper block); an undo that reinserts a removed node restores its id; anything else is new.
- A write carries the blocks that are new or differ from the last acknowledged state, and an `order`
  list of all ids when blocks were inserted, deleted or moved. A block missing from `order` is deleted.
- Persistent `^id` block ids (BID-1 to BID-8) are separate: they are page content, written only when an agent first
  targets a block.

## The older layout

Workspaces written before 2026-12 use an older layout, which `crates/core/src/legacy_layout.rs` names and is the only place that does. It differs from the current one in four things, and a workspace in it opens with its pages, ids and order intact:

- **Own folder.** The workspace's own folder has an older name instead of `.basa/`.
- **Temp marker.** An interrupted write left a temporary file whose name carries an older marker. Such files are never pages (SCAN-1).
- **Registry.** `workspace.json`, in the own folder, records for each page path its id and its numeric sibling order. It is imported once (IMP-1 to IMP-4); Basa only reads it.
- **Conflict copies.** An older sync named a conflict copy `<stem> (conflict from <device>).md`. It is excluded from pages like the current form (SCAN-1) and is attributed to "an older sync".

Opening a writable workspace renames the older folder to `.basa/` once, when `.basa/` does not exist, the older folder is a folder and not a link, and it holds nothing but files Basa reads: the registry, `property-types.json` and the folder view file `.DS_Store`. The rename runs under the workspace lock (ST-5), so two processes that open the workspace together rename it once. Any other content means another app still uses the folder, and a workspace Basa may not write to cannot be renamed; in both cases the older folder stays. Basa then reads each of its files from `.basa/` first and from the older folder when `.basa/` has none (`basa_vault::own_folder::file_to_read`), and writes only into `.basa/` (`file_to_write`): it never writes into the older folder. A rename that fails for another reason leaves the folder in place and is reported as `legacy_folder_kept`. Neither folder is synced, so each device renames its own copy, and a device on an older build keeps reading its older folder.

The scan reads the registry from `.basa/` first and from the older folder when `.basa/` has none, and the one in `.basa/` wins when both exist. The import writes ids and order only into the local path index (IMP-1), as pages' `index` state ids and provisional keys; it never changes a page file. That gives ids and sibling order to the pages that carry no `id:` or `order:` of their own. The index records that the import has run as `legacy_registry_imported`; an index written before 2026-12 stores the flag under an older name, which still loads. A registry that cannot be read as JSON with a `pages` object is reported as `legacy_registry_unreadable`, and the import then waits for a readable file instead of being marked done.

## Rules

Every rule below has an identifier (`LIM-1`, `ENV-3`, …) that code comments and tests quote. "Offset" means a byte offset from the start of the file and a range is half-open.

### Limits, in bytes

Every limit below counts bytes of the file or string as stored in UTF-8, not characters: a Korean page of 4,000,000 characters is about 12,000,000 bytes.

| Rule | Name | Value | Counts | When exceeded |
|---|---|---|---|---|
| LIM-1 | `MAX_PAGE_BYTES` | 4,000,000 | The whole page file: byte-order mark, frontmatter and body | The page opens read-only with reason `over_limit`; the app never writes it |
| LIM-2 | `MAX_INPUT_BYTES` | 4,000,000 | UTF-8 bytes of a Markdown string given to `markdown::parse`, whatever its origin: a file body, paste, CLI or MCP content, an imported page | `Report::InputTooLarge { limit, actual }`; no partial result, no truncation |
| LIM-3 | `MAX_SCAN_BYTES` | 33,554,432 = 32 MiB | The largest page file the workspace layer reads into memory for any purpose | Never read; the page is listed by path, size and modification time and opens read-only with reason `over_limit` |
| LIM-4 | `MAX_DOC_DEPTH`, `MAX_DOC_NODES` | 64 and 200,000 | Depth and node count of the block tree | Reasons `depth_limit` and `node_limit` |
| LIM-5 | scan walk | 200,000 entries, depth 64 | Entries visited and directory depth | `Report::ScanSkipped { path, cause }`. Past 200,000 listed entries the walk stops: `path` is the folder being walked and `cause` is `more than 200000 entries: the rest of the vault is not scanned`. A folder deeper than 64 levels is listed but not entered: `path` is that folder and `cause` is `folder deeper than 64 levels: contents not scanned` |

- LIM-1 is tested at the boundary: a file of exactly 4,000,000 bytes is editable (if nothing else applies), one of
  4,000,001 bytes is read-only with `over_limit`.
- LIM-2 must never exceed LIM-1, so that input the mapping accepts cannot be saved as a page that then opens
  read-only. The two limits count different things (a body or string, and a whole file), so a body within LIM-2 can
  still make a file over LIM-1; a write that would produce such a file is refused with `over_limit` and leaves the
  file unchanged.
- LIM-3 bytes between 4,000,001 and 32 MiB are read only when the page is opened, are not parsed and are not
  indexed (no links, tags or search text). The page shows its decoded text as plain text.
- A Notion page whose Markdown exceeds LIM-2 is reported and not imported, in part or whole.
- Reasons are a closed set of snake_case strings: `over_limit`, `invalid_utf8`, `frontmatter_error`,
  `depth_limit`, `node_limit`, `unknown_type`. `unknown_type` means a node or mark type that `core::model` does not
  define (`KNOWN_NODE_TYPES` and `KNOWN_MARK_TYPES` there). It is judged against the core mapping, never
  against the editor schema that is embedded in the web view: a page that uses a node type the core defines is
  editable through the CLI and MCP whether or not the editor schema has it. An editor view that does not know a node
  shows it as its source text; that is a view concern and sets no reason. Markdown that the
  mapping itself parsed never contains an unknown type, so the reason can arise only for trees that come from
  elsewhere. `Page.read_only` holds one of the reasons. When several apply the first in this list wins (LIM-6); the
  other facts still shape the spans (ENV-9). A new reason needs an amendment of this section.

### Files the scan does not list as pages

- SCAN-1. Not pages: temporary files named `.basa-tmp-<12 hex>` or carrying an older version's temp marker (see
  "The older layout"); conflict copies named `<stem> (conflict <writer> <UTC date> <time>).md`, or in the older
  form `<stem> (conflict from <device>).md`, which stay ordinary
  files for sync and git but are excluded from the page tree, search, backlinks, the graph, link resolution,
  database rows and duplicate-id detection; and every entry the scan never lists: hidden names (except `.trash`
  directly under the root), symbolic links, and anything that is not a file or a folder.
- SCAN-2. The local state directory (ST-1) is outside the workspace, so no scan, watcher or sync sees it.

### Page envelope and spans

`Page { spans, doc, read_only }` is the shape of a page read; this section says how its spans are computed.

- ENV-1 **Partition.** `spans` are sorted, the first starts at 0, each starts where the previous ends, the last
  ends at the file length. The only zero-length span allowed is the one in ENV-8.
- ENV-2 **Byte-order mark.** If the file starts with `EF BB BF`, `Bom` is `[0, 3)`. U+FEFF anywhere else is text.
- ENV-3 **Frontmatter.** Starting at the first byte after the mark (or at 0), the opener is a line `---`
  followed by spaces or tabs and then LF or CRLF. The closer is the first later line that is `---` or `...`
  followed by spaces or tabs and then LF, CRLF or end of file. The `Frontmatter` span runs from the first byte of the
  opener to the end of the closer including its line terminator. An empty block (`---` then `---`) is valid. No closer
  means no frontmatter: the opener line belongs to the body. A lone CR is not a terminator here, so a file with
  CR-only line ends never has frontmatter.
- ENV-4 **Blocks and their starts.** The body is everything after the last of `Bom` and `Frontmatter`. The blocks are
  those the mapping produces from the body, including its passes that lift media out of paragraphs, split task
  lists and handle HTML. The *start* of the first block is the body start, so blank lines before the
  first construct belong to the first block. The start of any other block is the first byte of the line that holds the
  first byte of the first Markdown construct contributing to it, indentation included. One exception: a block that
  is a piece of a split paragraph (ENV-7) and does not begin its line starts at its first non-blank byte.
  Line terminators are LF, CRLF and lone CR; a
  start is therefore the body start, a byte that follows a terminator, or that exception, and never falls between the
  CR and LF of a CRLF.
- ENV-5 **Units and spans.** A *unit* is a `Block` or a `Group`; a group is one unit and its start is the smallest
  start of its blocks. For the units `u_0 … u_{n-1}` in order, `u_k` has the span `[s_k, s_{k+1})`, where `s_0` is the
  body start, `s_k` for `k > 0` is the start of `u_k`, and the last span ends at the end of the file. A group's span
  therefore ends at the start of the next block *outside* the group, never at its second member. Every byte that
  produces no block (blank lines, link reference definitions, a stray closing tag, Notion's icon markup) belongs to
  the preceding unit; the bytes before the first block belong to the first unit
  because `Bom` and `Frontmatter` are bounded by their own delimiters and never absorb blank lines. A missing final
  newline stays inside the last span. No span kind is added for bytes that make no block.

  *Retained source.* The part of a span that produces no block and is a link reference definition or a footnote
  definition, as the mapping detects them, is *retained source*. A write that replaces a block
  keeps the retained source its span holds: the new span is the new block bytes, a blank line unless those bytes
  already end in one, and then each retained run byte for byte in its original order. A write that deletes a block
  removes only the bytes that render, and the retained source stays where it was. Reason: a definition that another
  block uses belongs by position to whichever block precedes it (see example 7).
- ENV-6 **One block from several constructs.** Where the mapping itself builds one block from several Markdown
  constructs, that block has one `Block` span. These are: `<!-- header-column -->` followed by its table;
  `<div data-columns>` … `</div>` with its column wrappers; `<details>` … `</details>`
  and `<aside>` … `</aside>`. A wrapper that is never closed extends to the end of the file.
- ENV-7 **Group allowlist.** `Group(Vec<BlockIdx>)` is allowed only when one Markdown construct yields two or
  more consecutive blocks, and only for the constructs in rows 1 to 3 below. The indices are consecutive and
  ascending. Any other construct that yields several blocks is a defect in the parser, found by the checker in
  ENV-10.

  | # | Construct | Span |
  |---|---|---|
  | 1 | list | The mapping splits one bullet list into alternating `bulletList` and `taskList` runs; the runs form one `Group`. Child spans per run also exist; the `Group` form makes a list one unit for write-back and merge |
  | 2 | table | Allowed, but the mapping yields one block for a table, so no table group occurs; the header-column marker is part of the table's single block (ENV-6) |
  | 3 | paragraph split around media, where the media sits inside a link, emphasis, strong, strike or highlight that also holds other text, e.g. `[see ![a](x.png) here](url)` | One `Group` for the pieces: cutting between them would cut through the wrapper |
  | – | paragraph split around media that is a direct child of the paragraph | Not a group: each piece (text, image, text, …) is its own `Block` with a child span, starting by ENV-4. A paragraph that is only one image or file link is one `Block` |

  Whether a paragraph splits depends on the resolver: every Markdown image splits it, a `![[x]]` embed only when it
  resolves to a file, and a lone file link makes an attachment. Spans are valid
  for one pair of (file bytes, resolver state); write-back and merge use the spans of the read that produced the
  revision they edit. *Write-back guard:* after building the new bytes the writer parses them with the same resolver
  and compares the block sequence (types and list item counts) with the tree it was asked to write. On a mismatch
  the write is refused (`invalid`, `block_boundary`) and the file is unchanged; the writer never rewrites pieces it
  was not asked to edit to make the result fit. Reason: a piece that starts a line after an
  edited image (`- caption`, `# x`, `> x`) changes meaning on its own.

- ENV-8 **No block.** If the body yields no block (empty, blank lines only, definitions only), `doc` holds a
  single empty paragraph, which is `Block(0)`. Its span is the body (every byte after `Bom`
  and `Frontmatter`, possibly none): zero-length exactly when nothing follows. An empty file therefore has one
  span, `Block(0) = [0, 0)`.
- ENV-9 **Shape per fact.** Over `MAX_PAGE_BYTES` or `MAX_SCAN_BYTES`: one `Opaque` span `[0, len)`, no `Bom`
  or `Frontmatter` span, no doc, no bytes read past LIM-3. Otherwise `Bom` and `Frontmatter` follow ENV-2 and ENV-3,
  and the body is `Opaque` to the end of the file when `depth_limit` or `node_limit` is hit, else blocks per
  ENV-4 to ENV-8. `invalid_utf8` (UTF-1) and `frontmatter_error` do not change the shape: the body is still
  segmented, and a `frontmatter_error` page shows its body read-only with the title from its file name.
- LIM-6 **Precedence of the one reason.** `over_limit`, then `invalid_utf8`, then `frontmatter_error`, then
  `depth_limit`, then `node_limit`, then `unknown_type`. Malformed YAML and a non-mapping frontmatter are both
  `frontmatter_error`.
- ENV-10 **Checker.** `envelope::check_spans` asserts ENV-1, that every block of `doc` is covered by exactly one `Block` or
  `Group` span, that every `Group` is on the allowlist of ENV-7 and that the pieces of a split paragraph are
  child `Block` spans except in row 3. It has three negative controls: a span list with a gap, one with an overlap,
  and one with a `Group` for a construct not on the list; each must fail.
- ENV-11 **Offsets are original bytes.** The parser may normalize CRLF and lone CR to LF internally, but every
  reported offset refers to the file as stored.
- ENV-12 **Known parser difference.** After a blockquote, a table row on the very next line is a new table in the
  Rust parser (`markdown-it` 0.6.1) but lazy quote text in the JavaScript `markdown-it` that other Markdown editors
  use. Spans and blocks follow the Rust parser; fixtures on which that JavaScript reader disagrees are exempt from the
  block-sequence comparison against it.

Worked examples (offsets counted byte by byte):

1. LF, no byte-order mark, no final newline. The file is `---\nid: "x"\n---\n\n# T\n\ntext ^t1\n\n- a\n- [ ] b\n\n| h |\n|---|\n| c |`, 62 bytes.

   | Span | Range | Bytes |
   |---|---|---|
   | `Frontmatter` | [0, 16) | `---\nid: "x"\n---\n` |
   | `Block(0)` heading | [16, 22) | `\n# T\n\n` (the leading blank line belongs to the first block) |
   | `Block(1)` paragraph | [22, 32) | `text ^t1\n\n` |
   | `Group([2, 3])` | [32, 45) | `- a\n- [ ] b\n\n` (a `bulletList` then a `taskList`) |
   | `Block(4)` table | [45, 62) | `| h |\n|---|\n| c |` |

2. CRLF and a byte-order mark: `EF BB BF` + `---\r\ntitle: A\r\n---\r\n# H\r\n\r\np\r\n`, 33 bytes. `Bom` [0, 3); `Frontmatter` [3, 23); `Block(0)` [23, 30) = `# H\r\n\r\n`; `Block(1)` [30, 33) = `p\r\n`.
3. Frontmatter only: `---\na: 1\n---\n` (13 bytes): `Frontmatter` [0, 13), `Block(0)` [13, 13).
4. Header-column table: `<!-- header-column -->\n| a | b |\n|---|---|\n| 1 | 2 |\n\nafter\n` (60 bytes): `Block(0)` [0, 54) is the marker and the table with the blank line after it; `Block(1)` [54, 60) is `after\n`.
5. Split paragraph, direct media: `text ![a](x.png) more\n\nnext\n` (28 bytes; the image is a Markdown image, which always
   splits). `Block(0)` [0, 5) = `text `; `Block(1)` [5, 17) = `![a](x.png) ` (the image starts at its first non-blank
   byte because it does not begin its line); `Block(2)` [17, 23) = `more\n\n`; `Block(3)` [23, 28) = `next\n`.
6. Split paragraph, wrapped media: `[see ![a](x.png) here](https://example.org)\n` (44 bytes): one `Group([0, 1, 2])` [0, 44).
7. Retained source: `paragraph A\n\n[d]: /url "title"\n\n[use][d]\n` (41 bytes). `Block(0)` [0, 32) =
   `paragraph A\n\n[d]: /url "title"\n\n` (the definition produces no block and belongs to the preceding block);
   `Block(1)` [32, 41) = `[use][d]\n`. Replacing `Block(0)` with `new A` gives `new A\n\n[d]: /url "title"\n\n[use][d]\n`
   (35 bytes), so `[use][d]` still resolves. A write that dropped the definition would break an untouched block.

### Layout and embeds

ENV-1 through ENV-5 and ENV-11 apply; each construct below is one top-level `Block`, not a `Group`. Blank lines after
a construct belong to it up to the next block's start. Unchanged blocks retain their source bytes.

- LAY-1 **Columns.** The serializer writes `<div data-columns>\n`, then each
  column in order separated by `\n`, then `\n</div>`. A column is
  `<div data-column` plus an optional ` data-width="N"` plus `>\n\n`, its serialized blocks,
  and `\n\n</div>`. For example `N` may be `2` or `1.5`. An absent width means equal shares.
  The parser accepts these wrappers and attribute-free wrappers; it recognizes
  `data-width` on the column opener and stores a valid value as `column.attrs.width`, otherwise
  null. A width is an ASCII decimal positive finite number: digits, optionally followed by `.`
  and one or more digits; its numeric value must be greater than zero. The serializer writes the
  shortest decimal spelling without an exponent. Invalid values are ignored, not repaired on read,
  and their original bytes remain intact while the block is unchanged.
- LAY-2 **Figure.** The serializer writes
  `<figure data-align="A">\n\nIMAGE\n\n<figcaption>\n\nCAPTION\n\n</figcaption>\n\n</figure>`,
  where `IMAGE` is the existing serialized Markdown image and `CAPTION` is inline Markdown, not
  a block sequence. `A` is `left`, `center`, or `right`; omit the entire ` data-align="A"` when
  alignment is null. The parser accepts both forms and preserves inline marks in the caption.
  The tree is `figure {align}` with exactly an `image` and a `figcaption` child; the latter holds
  inline content directly. An absent or invalid alignment yields null; an invalid spelling remains
  in the unchanged source. A figure and its caption are one `Block` even though markdown-it makes
  several constructs. The opening and closing tags and the blank lines shown are structural.
- LAY-3 **Table widths.** A table with widths writes
  `<!-- table-widths: N,N,... -->\n` immediately before the existing serialized table; entries are
  unsigned base-10 positive integers, without leading zeroes, separated by commas without spaces.
  The parser also accepts ASCII spaces or tabs around entries and commas, and leading zeroes, if
  every value is positive and the number of values equals the table's column count. It stores
  the values as `table.attrs.widths`; absent or invalid metadata gives null. Invalid metadata is
  ignored and kept as written, including when the table is edited; it must not be silently dropped.
  Existing `<!-- header-column -->` metadata may also precede the table, in either order on read;
  the serializer writes the widths marker first, then the header-column marker, then the table.
  Both markers and the table share one `Block` span. Table alignment continues to use the separator
  row and `table.attrs.align`.
- EMB-1 **HTML embed.** The serializer writes a backtick fence followed
  immediately by the exact info string `html embed`, LF, the `htmlEmbed.attrs.html` string, LF,
  then the same closing fence. The fence has at least three backticks and is longer than every
  consecutive backtick run in the HTML. The last LF before the closing fence is structural: any
  LF already at the end of the HTML is written in addition to it. The parser accepts such fences
  and the corresponding CommonMark tilde fences, with the exact info string `html embed`, and
  removes only that structural LF from the fence content; it creates `htmlEmbed {html}`. Other
  info strings remain ordinary code blocks. The embed is one `Block`; HTML execution and isolation
  are host concerns, not a grant to execute raw page HTML.
- EMB-2 **YouTube and audio.** A YouTube URL remains an ordinary Markdown
  `image` with `src`, written by the existing image serializer; the view recognizes it. A line
  containing one `<audio>` element remains a `rawBlock {text}` and its existing raw serializer
  writes that text. Each standalone construct has one `Block` span; no new YouTube or audio node
  is introduced.
- EMB-3 **HTML file; the view only.** A link or `![[…]]` embed alone in its paragraph that points at a workspace
  file whose name ends in `.html` or `.htm` (ASCII case-insensitive) is, as for any other file, a
  `fileAttachment {fileId, name}` and is written as `[name](path)`; no node, attribute or Markdown form is
  added, and the bytes of the page and of the file stay as they are. The view shows that file as a page of its
  own below the attachment row, under the isolation of EMB-1 (scripts run; no same-origin, so no reach into the
  editor, the bridge or `basa://files/`). The file's own folder, and only that folder, is the base of its
  relative files: style sheets, scripts, pictures and fonts load from it and below it, never through `..` or a
  symlink that leaves it. A page is shown at the height of its content.

### Display blocks

Basa recognizes two callout kinds and six code fence languages. These are views, not commands; only a `ui` widget
takes input, and its buttons act only when a person presses them.
Reading, rendering and following a chart source never run code or fetch a URL. Links and Inbox navigation require a
user action. The document retains its ordinary `callout` or `codeBlock` node; other readers can display the Markdown
as written. Source-preserving writes keep untouched bytes, including fence length, whitespace and line endings.
If validation fails, show the source as code with a warning. Do not reject the containing write or discard the block.
Every block that was valid before a field below was added is still valid and means the same.

Use **`basa blocks --schema`** or the MCP resource `basa://blocks/schema` for the core descriptor. Fields are closed:
a key that is not listed makes the block invalid. The payload limit is 16 KiB, counting UTF-8 bytes of the body, title
and metadata. Fences hold one YAML mapping (no aliases or tags), optionally with a `title`; a `ui` fence holds one JSON
object. Supply numbers as numbers, not formatted strings. Quote strings that would otherwise parse as booleans or
numbers. A date is a real `YYYY-MM-DD` day. A *wiki link* is `[[Page]]`, `[[Page|alias]]` or `[[Page#heading]]`,
written as a quoted string in YAML.

A fence named `basa-<name>` (`basa-stats`, `basa-chart`, `basa-timeline`, `basa-compare`, `basa-agent-run`,
`basa-ui`) is the same block as the fence `<name>`, for pages where the short name already means something else. The
file keeps the name it has. The callouts have no such name.

- **`status`**: `> [!status|state:on track] Title`. States: `on track`, `at risk`, `blocked`, `paused`, `done`.
  Optional header keys: `owner` (text), `due` and `updated` (dates). The body is Markdown. A `Label: value` line is a
  field (at most 32; only the first colon separates label and value; `Needs you` highlights a request). A
  `- [ ]` task is a request for the reader, collected as a `needs` item (at most 32) and shown as a chip; done tasks,
  other lists, headings and other prose are allowed and are not part of the projection. Separate fields with a
  quoted blank line or a Markdown hard break, not a soft wrap. A field line with an empty label or value is invalid.
- **`source`**: `> [!source|url:https://example.org/report|kind:article] Title`, with an optional plain quote below.
  `kind` describes the source (`sourceKind` in the projection). Only HTTP and HTTPS links are accepted. Optional header
  keys: `read` (the day it was read) and `confidence` (`low`, `medium`, `high`).
- **`stats`**: `items` holds 1–6 mappings `{label, value}`. `value` is a number or text (`33.7 MiB`). Optional: `unit`
  (text), `delta` (a signed number), `good` (`up` or `down`: which direction of `delta` is good), `note` (text). Instead
  of `value`, an item may give `from: {database, view, calc, property?}`: the number is computed from the saved view
  of that database by the aggregate function `calc` of DB-10 (`countAll`, `sum`, `percentChecked` and the others;
  `property` is the property id for the functions that need one). Exactly one of `value` and `from`; no computed
  value is written to the file.
- **`timeline`**: `items` holds 1–128 mappings `{date, label, detail?, state?, link?}`. `date` is a `YYYY-MM-DD` day,
  a month `YYYY-MM`, or a range `YYYY-MM-DD..YYYY-MM-DD` whose end is not before its start. `state` is `done`,
  `planned`, `at risk` or `blocked`. `link` is a wiki link. An item with only a date and a label may be written
  `- 2026-12-14: Text`. Instead of `items`, `from: {database, view, date, label}` draws the rows of a database view
  (property ids for `date` and `label`); give one of the two. Order is the author's; past, today and planned are
  relative to the viewer's local day.
- **`chart`**: `type` is `bar`, `column`, `line`, `area`, `pie`, `donut`, `radar`, `polar`, `scatter`, `bubble`,
  `heatmap`, `calendar` or `cloud`. Prefer `from: {table: ports23, label: Place, value: Count}`
  (the table block ID, without `^`, and two header names on this page) or
  `from: {database: dbId, view: viewId, label: propId, value: numberPropId}` (stable IDs, using the saved view's filters
  and order); `value` may be a list of up to 4 names, one per series. An inline `data` list holds 1–256 rows. If both
  are present, `from` wins. Never silently substitute old inline data for a missing source. Optional: `series` (up to
  4 names), `stacked` (a boolean), `unit` (text), `scheme` (`green`, `blue`, `purple`, `orange`, `red`: the colour
  ramp of a `heatmap` or `calendar`, the accent of the others), `animate: {duration, play}` (`duration` 0–5000 ms,
  0 turns the animation off; `play: true` asks for a play/pause control). Rows by type:

  | Types | Row |
  |---|---|
  | `bar`, `column`, `line`, `area`, `pie`, `donut`, `radar`, `polar`, `cloud` | `{label, value, link?}`; with `series`, `{label, values: [n, …], link?}` with one number for each series name |
  | `scatter` | `{x, y, size?, label?, link?}` (numbers) |
  | `bubble` | `{x, y, size, label?, link?}` (numbers; `size` is required and not negative) |
  | `heatmap` | `{x, y, value}` (`x` and `y` text, `value` a number) |
  | `calendar` | `{date, value}` (a `YYYY-MM-DD` day) |

  `link` is a wiki link that a click on the point opens. A `pie` or `donut` needs nonnegative values with a positive
  total. `series` is not allowed on `scatter`, `bubble`, `heatmap` or `calendar`.
- **`compare`**: `options` holds 2–4 mappings `{name, summary?, pros?, cons?, facts?}` with unique names, and `pick` is
  the `name` of one of them. Optional: `title`, `why` (text). `pros` and `cons` are lists of 1–16 texts; `facts` is a
  mapping of 1–16 names to text or numbers, and a name shared by several options is one row of the comparison.
- **`agent-run`**: `agent` is the writer name and `result` is text; both are required. Optional: `start` and `finish`
  (ISO timestamps with seconds and `Z` or a numeric offset such as `+09:00`; when both are given, finish must not
  precede start), `summary` (text), `steps` (1–64 strings) and `changes` (1–64 wiki links to the pages the run
  changed). The Inbox link filters retained changes by writer and time, not by a new run ID. It cannot restore
  cleared or expired changes and does not imply that Basa executed the steps.
- **`ui`**: a small interactive widget, described in [Widgets](#widgets).

```compare
title: Chart library
pick: ECharts
why: Every chart type with SVG output
options:
  - name: ECharts
    summary: Every kind but the cloud
    pros: [Complete, Maintained]
    facts: {Licence: Apache-2.0, Size: 330 KiB}
  - name: Hand-drawn SVG
    summary: No dependency
    cons: [Every kind written by hand]
```

```chart
type: calendar
title: Writing streak
scheme: green
data:
  - {date: 2026-12-14, value: 3}
  - {date: 2026-12-15, value: 1}
```

```markdown
> [!status|state:at risk|owner:Kim|due:2026-12-24] Launch
> Next step: Sign-off
>
> - [ ] Approve the budget
> - [ ] Book the venue
> - [x] Draft the plan
```

Software that writes a block back may use the **canonical form**: keys in the order the schema lists them, short lists
and mappings in flow style (`[a, b]`, `{label: A, value: 1}`), a two-space indent, an item written `- date: text`
spelled out as `{date, label}`. It reads back as the same block. A page is never rewritten into canonical form on
load, import or agent write; only an explicit user action on a block does it. The editor does it when a person who
edited the source of a fence block switches it back to Preview and the source is a valid block: the block's text is
replaced by its canonical form in one edit, which Undo reverses.

### Widgets

A `ui` fence holds a form, a calculator, a quiz or another small widget as a snapshot: its components and the data
they show, in one JSON object. The shape follows the components of A2UI 1.0 (flat list, JSON Pointer bindings) with a
closed catalog of Basa's own. There is no version word after `ui`; the `catalog` field is the version.

```ui
{"title": "Split the dinner bill",
 "summary": "Split the dinner bill: Each 46000 won · Total 184000 · People 4",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Column", "children": ["total", "people", "each"]},
  {"id": "total", "component": "TextField", "label": "Total", "value": {"@path": "/total"}, "variant": "number"},
  {"id": "people", "component": "Slider", "label": "People", "min": 1, "max": 12, "value": {"@path": "/people"}},
  {"id": "each", "component": "Stat", "label": "Each", "value": {"@call": "divide", "args": {"a": {"@path": "/total"}, "b": {"@path": "/people"}}}, "unit": "won"}],
 "data": {"total": 184000, "people": 4}}
```

- **Top level**: `title` (text), `catalog` (`basa.basic@1`), `components` (1–64) and `data` (an object nested at most 8
  deep, without names that start with `@`) are required. `summary` is one line of plain text for readers that do not
  draw the widget. Basa derives it from the title and the present values each time it writes the block, so a writer
  may leave it out; a summary that no longer fits the data is not an error. A repeated JSON key is an error.
- **Components** are a flat list of `{id, component, …}`. An `id` is an ASCII letter followed by up to 63 letters,
  digits, `_` or `-`. One component has the id `root`; every other one is named by exactly one parent, and they nest
  at most 16 deep. `weight` (0–100) is the share of the space in a `Row` or `Column`.

  | Component | Fields |
  |---|---|
  | `Column`, `Row` | `children` (ids), `justify?` (`start`, `center`, `end`, `spaceBetween`, `spaceAround`, `spaceEvenly`, `stretch`), `align?` (`start`, `center`, `end`, `stretch`) |
  | `List` | `children`, `direction?` (`vertical`, `horizontal`), `align?` |
  | `Card` | `child` (an id) |
  | `Tabs` | `tabs`: 1–12 of `{title, child}`; the open tab is not saved |
  | `Divider` | `axis?` (`horizontal`, `vertical`) |
  | `Text` | `text` (shown as plain text), `variant?` (`caption`, `body`) |
  | `Icon` | `name`, one of the names in the descriptor |
  | `Stat` | `label`, `value`, `unit?`, `delta?`, `good?` (`up`, `down`), `note?` |
  | `Chart` | the fields of the `chart` fence; a number in a `data` row may be a path or a call |
  | `Link` | `page` (a wiki link), `text?` |
  | `Button` | `child` (the id of a `Text` or an `Icon`), `actions` (1–8), `variant?` (`default`, `primary`, `borderless`) |
  | `TextField` | `label`, `value`, `placeholder?`, `variant?` (`shortText`, `longText`, `number`); the data is text, or a number or `null` for `number`. Without a variant, a field over a number is a `number` field |
  | `CheckBox` | `label`, `value`; the data is `true` or `false` |
  | `ChoicePicker` | `options` (1–32 of `{label, value}` with unique values), `value`, `label?`, `variant?` (`mutuallyExclusive`, `multipleSelection`); the data is a list of option values, with at most one unless the variant is `multipleSelection` |
  | `Slider` | `max`, `value`, `label?`, `min?` (0), `steps?` (the number of divisions; without it a slider between whole numbers moves by 1); the data is a number or `null` |
  | `DateTimeInput` | `value`, `enableDate?`, `enableTime?` (at least one `true`), `label?`, `min?`, `max?`; the data is `YYYY-MM-DD`, `HH:MM` or, with both, `YYYY-MM-DDTHH:MM` without a zone; `""` or `null` is empty |

  The catalog has no pictures, video, sound, dialogs or password fields: a widget fetches nothing and its data is
  readable text.
- **Bindings**: `{"@path": "/people"}` is a JSON Pointer (RFC 6901) to a value that `data` must have. The `value` of an
  input is always a path, because what a person enters is saved there. The texts and numbers of the other fields may
  be literals, paths or calls; `unit`, `prompt`, option labels, tab titles and page links are literals.
- **Calls** are arithmetic: `{"@call": name, "args": {…}}` with `add`, `multiply`, `min` or `max` (`values`: 1–16
  numbers), `subtract` or `divide` (`a`, `b`) and `round` (`value`, `digits?` 0–6, halves away from zero). Calls nest.
  `true` counts as 1 and `false` as 0. A call on `null`, a division by zero or a result beyond ±(2^53 − 1) has no
  value; the widget stays valid and shows a dash. Whole results are exact and others keep 15 significant digits. A
  computed value is never written into the file, except into the `summary` or by a `setData` action.
- **Actions** run in order when a person presses the button, and never on load. `{"do": "setData", "values": {"/path":
  value}}` writes `data`. A button whose press would name a missing path, leave an invalid widget or exceed the 16 KiB
  limit is shown as disabled, with a warning, and does nothing; the widget itself stays valid. `add`, `set`, `insert`
  and `open` are those of the [button block](#button-block), with its rules (`set` applies only to a database row);
  their `values` and `markdown` may hold paths and calls. If one of these fails, no `setData` of the same press is
  saved. `{"do": "agent", "prompt": text, "context"?: {name: value}}` asks the assistant in the app, which proposes
  its change for review; it must be the only action. Software without an assistant shows that button as disabled.

A short path can name a large value many times. The components of a widget may take at most 128 KiB from its data (the
UTF-8 bytes of the texts and 16 for each value); beyond that the widget is invalid. All its buttons together have the
same allowance, and a button that goes beyond it is disabled.

What a person enters or presses is an edit of the page by that person: `data` and `summary` change together in one
write, in the canonical form of the block. That form is one component on a line with keys in the order of the schema.
Reading, searching or showing a page never writes a widget. An unknown field, component, function, action or catalog
version makes the block show as source, and its text stays as it is.

### Button block

A CommonMark fence whose info string is exactly `button` contains one JSON object with `label` (a string) and
`actions` (an array). Actions are a closed set: `add` has `into` (a wiki link), optional `template` (a wiki link),
`values` (a property-value object) and `open` (a boolean); `set` has `values`; `insert` has `markdown` (a string);
and `open` has `page` (a wiki link). Each action has a `do` field naming its kind. A `set` value may be a literal,
`"@today"` for a date, or `"@toggle"` for a checkbox. `set` applies only to the row of a property button.
The keys in `add.values` and `set.values` name properties of the destination database or the button's row database.
At execution, an exact property id takes precedence over a case-insensitive property name. An unknown or computed
property, or `@today` and `@toggle` on a property of the wrong type, refuses the action before it sends a command.

Actions run in order only when clicked in an editable page, never on load, import, agent read or preview. A failure
stops the sequence and identifies the failed action; earlier actions remain applied. An invalid definition is shown
as code with a warning. An unchanged fence keeps its original bytes, including its fence style and line
endings. An edited button is written as compact JSON on one line inside a three-backtick `button` fence.

### Invalid UTF-8

- UTF-1 **Test.** After the byte-order mark, the bytes are valid iff `std::str::from_utf8` accepts them (no
  overlong forms, no surrogates, nothing above U+10FFFF). A file that starts with `FF FE` (UTF-16) is therefore
  invalid. Otherwise nothing is decoded or changed.
- UTF-2 **Display text.** An invalid file is decoded like `String::from_utf8_lossy`: each maximal invalid
  subsequence becomes one U+FFFD (3 bytes in UTF-8). The mapping parses this decoded text, so the page shows
  U+FFFD where the bytes were bad.
- UTF-3 **Offset map.** The decoder returns `OffsetMap`, a sorted list of `(decoded_start, original_start,
  original_len)`, one entry per replacement. `to_original(d)` is `d` plus the sum of `original_len - 3` over entries
  that end at or before `d`; a `d` inside a replacement maps to its `original_start`. Spans are computed on the decoded
  text and converted, so `spans` are in original bytes. A block start always converts exactly, because an
  invalid run cannot contain LF or CR (both ASCII, so they end it) and a start follows a terminator (ENV-4).
- UTF-4 **Never written.** A write to the page is refused with `read_only`, so the file is unchanged. This includes
  a lazy `id:` (ID-5) and an `order:` key (KEY-9, KEY-10): such a page keeps an index-only id, and cannot be moved by hand.

Example: the 9 bytes `a\n\n\xFFb\n\nc\n` decode to `a\n\n\u{FFFD}b\n\nc\n` (11 bytes) with the entry
`(3, 3, 1)`. Spans in original bytes: `Block(0)` [0, 3), `Block(1)` [3, 7) (`\xFFb\n\n`), `Block(2)` [7, 9);
in decoded bytes they are [0, 3), [3, 9), [9, 11), and the second and third convert as above. `read_only` is
`invalid_utf8`.

### Page ids

- ID-1 **Read.** `id:` is accepted iff it is a YAML string matching `^[A-Za-z0-9_-]{1,64}$`. Anything else (an
  integer, a null, a longer or other-alphabet string) is ignored and
  reported as `invalid_id`; the page then has an index-only id and the next write replaces the bad value. Ids are
  case-sensitive.
- ID-2 **Generation.** 12 bytes from the operating system's CSPRNG, encoded in base64url (RFC 4648 section 5,
  alphabet `A-Za-z0-9-_`) without padding: always 16 characters, always valid under ID-1. A 32-bit id (8 hex
  characters, as an older layout generated) is too few once several devices create pages
  offline. A new id that equals any id known to the index or any `id:` found by the scan is regenerated.
- ID-3 **Write.** Always as a double-quoted scalar, `id: "Qk3_x9Lm-0aBcD2e"`, so an all-digit id is still a string
  in YAML 1.1 and 1.2. Ids imported from an older registry (8 hex characters, possibly all digits) are written the same way.
- ID-4 **Placement and patching.** Frontmatter is changed with the frontmatter patcher
  (`crates/core/src/frontmatter_patch.rs`, built on `saphyr-parser =0.3.4`). A new `id:` or `order:` entry is appended
  after the last entry's content, `id` before `order` when both are new, with a double-quoted value (ID-3, KEY-6); this
  overrides the patcher's usual rule of keeping an existing scalar style for these two keys. Replacing an existing
  value (a duplicate's repair, an invalid `id:`) replaces only the value token, again double-quoted, and keeps the text
  after it, such as a comment. Where the patcher declines (a flow-style root such as `{a: 1, b: 2}`, duplicate keys,
  anchors, aliases or tags, an explicit `? key`, a replaced block scalar, text other than blank and comment lines above
  the first key or below the last entry), the whole frontmatter block is written again from the parsed values with the
  entry added; the comments and layout of that block are lost, and `id` and `order` are still double-quoted. A file
  without frontmatter gets `---`, the entry, `---` and a terminator at the start of the file after any byte-order mark,
  in the file's first line terminator (LF if it has none). A folder-only page gets `Folder.md` holding only this
  frontmatter. The patcher keeps a BOM, the opener and closer lines and every untouched line byte for byte, and
  writes new lines with the opener line's terminator; its tests cover BOM and CRLF.

  Examples. In place: `---\n# note\ntitle: A # keep\n---\n` becomes
  `---\n# note\ntitle: A # keep\nid: "Qk3_x9Lm-0aBcD2e"\n---\n`. Declined: `---\n{a: 1, b: 2}\n---\nbody\n` becomes
  `---\na: 1\nb: 2\nid: "Qk3_x9Lm-0aBcD2e"\n---\nbody\n`.
- ID-5 **When.** Only when needed: the first time Basa writes the page, or when something links to or
  targets it. Opening a workspace writes nothing, except on a hub: `basa serve` writes the id of every page file
  without one when it starts and after direct changes, and a device's sync adopt writes the hub's bytes as they are,
  never an id of its own. A folder-only page opened in the editor is an empty page, and its first
  write creates `<folder>.md` beside the folder with the body and the page's `id:` (ID-4), plus the `order:` key the
  page already had, if any; no new id and no new key are made, so the index finds the same page in the same place.
- ID-6 **Managed keys.** `id` and `order` join the managed keys of "Page files and frontmatter". A database
  property named exactly `id` or `order` is renamed `id 2`, `order 2` by the rule that renames a property named `title`
  or `tags`, and neither key is ever matched to a property by the
  case-insensitive fallback, so a property `Order` never reads the page's `order:`.

### Duplicate ids

Input: every page the scan lists (SCAN-1 applies), each with its path, modification time and `id:` if ID-1 accepts it,
and the previous index, which may be empty (ST-2). Page ids are compared as exact strings.

1. A page *claims* X if its `id:` is X.
2. For each X claimed by two or more pages, choose one *keeper*:
   1. if the index records X at path *q* in state `file` and *q* is a claimant, *q* is the keeper;
   2. otherwise (no index, or the indexed path is not a claimant, so every path differs): the claimant with the
      earliest modification time; on equal times, the one whose path is first in byte order.
3. Every other claimant gets a new id from ID-2. The index records `path → new id` in state `index` and the file is not
   touched. The scan reports `duplicate_id { id: X, kept: <path>, reassigned: [<path>, …] }`.
4. On later opens a page whose index entry is `index` state with id Y keeps Y while its file still holds the old
   duplicate. If the file has meanwhile been given a different valid unique id Z, the file wins and the entry becomes
   `file` state Z.
5. **Repair (identity step).** The index entry of a reassigned page, or of a page whose `id:` failed ID-1, records the new id
   Y and `replaces`: the raw `id:` value token the file had (none if absent). On the page's next write by Basa (any
   write of the page: an edit, a merge result, a move that writes it, a lazy id), under the workspace lock (ST-5) and after
   reading the current file, an internal identity step runs; callers cannot invoke or influence it, and still may not
   set `id`. (a) If the current file's `id:` token still equals `replaces`, the same atomic write sets `id:` to Y by ID-4
   and changes no other frontmatter byte beyond that token. (b) If the file now holds a different valid id Z, the file
   wins: the entry becomes `file` Z and the step writes nothing; if another page claims Z, the next scan repeats this
   algorithm. A second process that writes the same page afterwards reads `id: Y` and finds case (b) with Z = Y, so two
   writers converge on one id. The keeper is never written for this reason.

Example. `A.md` (modification time 1000) and `A copy.md` (2000) both hold `id: "dup1"`, and there is no index. Both
paths differ from an indexed path (none), so the newer file, `A copy.md`, gets the new id. With equal times the later
path in byte order gets it, and `A copy.md` sorts before `A.md` (0x20 is below 0x2E), so `A.md` is reassigned.
With an index that records `dup1` at `A.md`, `A.md` is the keeper whatever the times. Tests must set the modification
times explicitly (for example `utimensat`), because git does not preserve them.

### Order keys

- KEY-1 **Alphabet.** `0123456789abcdefghijklmnopqrstuvwxyz` (36 characters, lowercase only). Digit value
  `0` to `35`. No character needs escaping in a YAML double-quoted scalar.
- KEY-2 **Valid key.** 1 to 24 characters from KEY-1 (`MAX_KEY_LEN = 24`) whose last character is not `0`.
  The last-character rule makes the representation of each position unique and always leaves room below a key.
- KEY-3 **Comparison.** Byte order of the two strings (so shorter-prefix first, `"i" < "i0i" < "i1"`). This equals
  comparing them as base-36 fractions `0.d1d2d3…`, because digits (0x30 to 0x39) sort below letters (0x61 to 0x7a).
  No locale is involved.
- KEY-4 **`between(a, b)`.** `a` and `b` are valid keys or open ends (`None`). The result is a valid key strictly
  between them, or `None` when it would be longer than 24 characters ("exhausted") or when `a >= b`. In digit terms:

  ```
  both open            -> "i"
  (Some a, None)       -> after(a)
  (None, Some b)       -> before(b)
  (Some a, Some b)     -> a >= b ? None : mid(a, Some b)

  after(a):   a[0] < 35        -> [a[0] + 1]
              len(a) == 1      -> [35, 1]                 ("z" -> "z1")
              else             -> [35] ++ after(a[1..])   ("zz" -> "zz1")
  before(b):  b[0] >= 2        -> [b[0] - 1]
              b[0] == 1        -> len(b) > 1 ? [1] : [0, 35]   ("1" -> "0z")
              else (b[0] == 0) -> [0] ++ before(b[1..])        ("01" -> "00z")
  mid(a, b):  a is padded with zeros past its end; b = None means 1.0 (digit 36)
              if b is Some: n = number of leading positions where pad(a)[i] == b[i]
                            if n > 0: return b[..n] ++ mid(a[n..], Some b[n..])
              da = a[0] or 0;  db = b[0] or 36
              db - da > 1              -> [(da + db) / 2]      (integer division)
              b is Some, len(b) > 1    -> [db]
              else                     -> [da] ++ mid(a[1..], None)
  ```

  Required properties, for all valid `a < b`: `a < between(a, b) < b`; `between(a, None) > a`;
  `between(None, b) < b`; results are valid keys; the function is deterministic. Test vectors:

  | `a` | `b` | result |
  |---|---|---|
  | open | open | `i` |
  | `i` | open | `j` |
  | `z` | open | `z1` |
  | `zz` | open | `zz1` |
  | open | `i` | `h` |
  | open | `1` | `0z` |
  | open | `01` | `00z` |
  | `a` | `b` | `ai` |
  | `i` | `j` | `ii` |
  | `i` | `r` | `m` |
  | `9` | `i` | `d` |
  | `0i` | `1` | `0r` |
  | `i` | `i1` | `i0i` |
  | `zy` | `z` | `None` (not ordered) |
  | `0`×23 + `y` | `0`×23 + `z` | `None` (exhausted: the result would be 25 characters) |
  | `z`×24 | open | `None` (exhausted) |
  | open | `0`×23 + `1` | `None` (exhausted) |
  | open | `0`×22 + `1` | `0`×23 + `z` |

  Repeatedly inserting into the same gap (`i` and `j`, each result becoming the new upper bound)
  is exhausted after 115 insertions; appending to the end after 822 and prepending to the start after 822.
- KEY-5 **`spread(n)`.** Gives `n` increasing keys for a first assignment. Let `L` be the smallest integer with
  `36^L >= 36 * (n + 1)` and `step = floor(36^L / (n + 1))`. Key *i* (1 to *n*) is `i * step` written as `L`
  base-36 digits with trailing `0` digits removed. Use 128-bit integers (`L <= 24` for any realistic `n`).
  Vectors: `spread(1) = [i]`, `spread(2) = [c, o]`, `spread(3) = [9, i, r]`, `spread(35) = [1, 2, …, z]`,
  `spread(36)` starts `0z, 1y, 2x` and ends `x2, y1, z`, `spread(100)` starts `0ct, 0pm, 12f`.
- KEY-6 **Writing and quoting.** The value is written as `order: "<key>"`, always double-quoted. Unquoted, some
  valid keys would not be strings: `9` and `0x1f` are integers in YAML 1.1 and 1.2, `0b1` is an integer in 1.1 only,
  `0o7` in 1.2 only, `n`, `no`, `on`, `off`, `yes` booleans in 1.1 only, and `true` and `null` in both. A
  double-quoted scalar is a string in both.
  Test: every vector above, quoted, reads as a string under a YAML 1.1 and a YAML 1.2 loader.
- KEY-7 **Reading.** `order:` is a key iff the loader returns a string that is a valid key (KEY-2). Any other value
  (integer, boolean, null, an uppercase or over-long string, one ending in `0`) is ignored and reported as
  `invalid_order`; the page counts as unkeyed and the bad value is replaced only when the page next gets a key.
  A plain `order: n` written by another tool is read by a YAML 1.2 loader as `"n"` and accepted, and rejected by a 1.1
  loader; Basa itself never writes it plain.
- KEY-8 **Sibling order.** A *sibling set* is the pages with the same parent (the same `Title/` folder, or the workspace
  root), excluding conflict copies (SCAN-1). Each page has a *sort tuple*; two pages are compared element by element,
  numbers numerically and strings in byte order, and the first difference decides. The *effective key* is the file's
  valid `order:` (KEY-7) or else the index's provisional key (IMP-3).

  | Page | Tuple |
  |---|---|
  | has an effective key | `(0, key, id, path)` |
  | no key, a daily note of a journal (DAY-2) | `(1, 0, date, folded_title, title, id, path)`, the later date first |
  | no key, anything else | `(1, 1, folded_title, title, id, path)` |

  Keyed pages therefore come first by key, equal keys by `id`; then dated notes, newest first; then the rest by
  title. This is a total order because `path` is unique, so no cycle can arise in a set that mixes daily and plain
  pages. `title` is the page title (a `title:` key, else the file base). `folded_title` is the title lowercased with
  `str::to_lowercase`, split into runs of ASCII digits and of other characters, digit runs compared by numeric value
  (leading zeros removed, then length, then bytes) and other runs by code point. No locale is involved, so the order is
  the same on every device; it can differ from a locale-aware comparison for titles with accents or non-Latin letters.
- KEY-9 **When a key is written on creation.** Only one case: a page is created in a keyed set (some member has an
  effective key). The new page gets `between(greatest effective key in the set, None)` in its own creation write, and no
  other file is written. Provisional keys stay in the index. In an unkeyed set a new page gets no key, and a daily note is
  never given a key (its position is its date, KEY-8). If `between` returns `None` (the greatest key is exhausted) the page
  gets no key and the result carries `key_exhausted`. A creation never rebalances a set and never promotes provisional
  keys; a manual reorder does (KEY-10).
  If the index is lost and the older registry is gone too, a page keyed by this rule keeps its key while its
  siblings lose theirs, and the set orders differently.
- KEY-10 **Manual reorder.** `between` and `spread` are used by hand placement as follows.
  1. *First reorder.* A page is placed by hand at a chosen position in a set where no page has an effective key: the set's
     order after the move is `s_1 … s_m` and each writable page gets `spread(m)[i]`.
  2. *Move in a keyed set.* With the neighbours `l` and `r` in the new order: if `l` exists and is unkeyed, rebalance.
     Otherwise the moved page gets `between(key l or open, key r or open)`, where an unkeyed `r` counts as an open end.
     Only the moved page is written. `None` means rebalance.
  3. *Promotion.* Any of these operations writes the index-only keys of the set into their files in the same operation.
  4. *Rebalance.* When `between` returns `None`, or the neighbours' keys are equal, the whole sibling set is renumbered:
     writable pages in their order after the move receive `spread(m)`. A page's file is written only if its key changes (a
     provisional key counts as a change); the moved page is always written; a folder-only page becomes a
     frontmatter-only `Folder.md` (ID-4). Read-only pages (UTF-4, `frontmatter_error`, `over_limit`) are never written: an
     unkeyed one stays unkeyed and sorts after the keyed ones; a keyed one makes the rebalance fail with
     `read_only_sibling`, naming it, and changes no file.

Example (creation). A set with `A = 9`, `B = i`, `C = r` and a new page `N`: `N` gets `between(r, None) = s` and only `N` is
written. The set sorts A, B, C, N. A set with no key and a new page: no key. Example (manual reorder). Siblings `X` with key
`0`×23 + `y` and `Y` with `0`×23 + `z`; `P` is moved between them. `between` is `None`, so the set is renumbered in the order
X, P, Y: `X = 9`, `P = i`, `Y = r`, and all three files are written. In the set `A = 9`, `B = i`, `C = r`, moving `D` between
`A` and `B` writes only `D`, with key `between(9, i) = d`. Mixed order example: a journal with the unkeyed notes
`2026-11-12` titled `Z`, `2026-11-10` titled `A` and an unkeyed ordinary child `M` sorts `Z`, `A`, `M`.

### Move and copy

`page.move` and `page.duplicate` (`spec/BRIDGE.md`) change where pages live and add pages that share names with others. They write no new
key; they use the ID and KEY rules and the link rules of the reader as follows.

- KEY-11 **Keys of a moved or copied page.** The page joins a sibling set: the new parent's children for a move, the original's
  for a copy (right after the original). If some member of that set has an effective key (KEY-8) or a move names an `index`, the
  page is placed by KEY-10 (item 2, with items 3 and 4 as they need): a move at `index`, absent meaning last; a copy at the
  original's position plus one. Only the page is written unless the neighbour is unkeyed or `between` is exhausted. A move with an
  `index` into a set with no key is a first reorder (KEY-10 item 1): the set is numbered. Otherwise the page gets no key, and
  the `order:` it had is removed: a key belongs to its set, and one left in an unkeyed set would put the page first. A
  provisional key (IMP-3) the page had is dropped with it. A copy never has the original's key. A moved page keeps its `id`
  (ID-1); the pages of a copy each get a new one (ID-2) written as `id:` (ID-3), and a copy of a folder-only page is a file, which
  holds the caller's id (ID-4). `favorite:` (FAV-1) is not copied.
- LINK-1 **Links.** A link is rewritten only when it no longer resolves, with the index as it is after the operation, to the page
  or file it resolved to before, from the page that holds it (in its folder after the operation). Before and after, a link
  resolves as the reader resolves it (`IndexResolver`: `[[path]]`, then `[[name]]` by file name closest to the root, then by
  title or alias; Markdown links relative to the page's folder, then from the workspace root; attachments by path, then by name). So
  `[[Title]]` links stay when they still reach the page, a path from the workspace root stays when it still resolves, and the
  links that change are the ones that name a path that moved, a relative path from a page that moved, a bare name that now
  reaches another page (a page of the same name nearer the root, a copy), and the links of a copy, which sit in another
  folder. The new text keeps the author's form: a path relative to the page's folder stays relative (`../x`, with `./` where
  the author wrote `./`), a rooted path stays rooted, a Markdown destination keeps its angle brackets and percent-encoding, the
  `#anchor`, `^block` and `?query` stay, and a `[[name]]` that has to become a path keeps the text it showed as an alias
  (`[[Archive/Projects 2|Projects]]`). The pages that can change are those in the moved or copied subtree, those that link
  into it by id, and (for a move) those that link to a page outside it sharing a file name, title or alias with a moved
  page, by the keys the resolver looks up (`LinkIndex::sharing_a_name`). Code spans and
  fenced code are not rewritten; neither are raw HTML links, a `[![](img)](page)` destination (the scanner stops at the
  image's), and pages that are read-only (the operation says so as a `retarget` warning). Rewriting is one coordinated
  write per page, after the files have moved or been created.
- LINK-2 **Relation values.** A rename, move or copy also rewrites the `[[link]]` texts in the frontmatter of rows
  whose database has a `relation` property, by the property's own rule (DB-7), not LINK-1's: a value is rewritten only
  when it no longer resolves to the row it resolved to before, and its new text is the picker's (DB-7: the title when it
  is unique among the target rows, otherwise the workspace path). The text is patched in place: only the target's bytes
  change, and the quoting, comments, key order, line endings, a byte-order mark and an `|alias` stay. A double-quoted
  value holding an escape is left as it is. A reverse relation (DB-8) has no stored value and is not touched. Relation
  values of a starter are not remapped. A row with both a body link and a relation link to rewrite gets two writes.
  A copied database page (a duplicate, or a page made from a template) has `relation.database` rewritten from the original's
  id to the copy's id in every property that names it, forward and reverse alike, so its self-relations (the sub-items
  parent, dependencies and their reverse) stay among the copied rows; relations to other databases and `reverseOf` are not
  changed, and the rest of the `database` value keeps its values.
  A rename made outside Basa is a direct write and rewrites nothing.
- LINK-3 **A link the app writes names its page.** The editor holds a page link as the page's id and the text
  it shows (a title, an alias, or what a command called the page). When the app writes a block, the link's text is the
  first of the page's title, its file name and its workspace path without `.md` that the reader (`IndexResolver`, from the
  page's folder) resolves to that id; the alias is written after `|` as before. Only when none resolves (a page the index
  does not know) is the shown text written. Blocks the write does not change keep their bytes. The shown text is not
  written as the target: that would store `[[Database]]` for a page titled Untitled, and an edited paragraph would
  rewrite `[[Folder/Page|shown]]` as `[[shown|shown]]`.
- LINK-4 **A mention the app links.** The command `page.linkMention` (BRIDGE.md) turns one occurrence of a page's title in
  another page's text into a wiki link: the occurrence's source bytes are replaced by `[[Title]]`, or by `[[Title|text]]`
  when the occurrence is written in another case than the title (the reader sees the same words), and no other byte of the
  file changes. The link is written only when the file, read again, shows the same text for that block, with that range now
  a link to the page, and the other blocks unchanged; an occurrence in code, inside an existing link to the page or in
  source text that is not what the reader sees (a link's address, an escape) is not a mention. A title that another page
  shares, and a title that `IndexResolver` does not resolve to the page alone, is not linked.

### Favorites

A favorite is a page whose frontmatter has a `favorite:` key holding a sort key of the same alphabet as `order:`. The key
lives with the page, so it syncs with it. An older registry's `favorite: true` entries are not imported.

- FAV-1 **Key.** `favorite:` is a favorite iff the loader returns a string that is a valid key (KEY-2). Any other value
  (`true`, an integer, an uppercase or over-long string, one ending in `0`) is ignored and reported as `invalid_favorite`; the
  page is not a favorite and the bad value is replaced when it is next starred. Written as `favorite: "<key>"`, always
  double-quoted (KEY-6). `favorite` joins `id` and `order` as a Basa key (ID-6): it is not in a page's `extra`, a database
  property named `favorite` is renamed `favorite 2` like `id` and `order`, and the commands refuse `favorite` (any case) as an
  extra key or a property name.
- FAV-2 **Order.** The favorites list is the pages with a key that are not in the trash nor inside a trashed page, ordered by
  key (KEY-3), equal keys by `id`. Two devices that each starred one page while nothing was starred both wrote `i`; the tie
  breaks by `id` on every device, and the next placement that touches the tie renumbers it (FAV-3).
- FAV-3 **Placing.** Starring puts the page at `index` among the other favorites, absent meaning last. With `l` and `r` the keys
  of its neighbours (an open end at either side), the page gets `between(l, r)`, and only its file is written. When `between`
  is `None`, or `l` and `r` are equal, the other favorites are renumbered: with `m` favorites in their order after the move,
  each gets `spread(m)[i]`, and a file is written only if its key changes, each write on its own page and revision. A
  favorite whose file cannot be written (UTF-4, `frontmatter_error`) makes the star fail with `read_only_sibling` and
  changes no file. An `index` past the count of the other favorites is refused with `invalid_index`.
- FAV-4 **Merge and removal.** Unstarring deletes the key (a frontmatter patch with a null value). Each page is its own
  file, so two devices that starred different pages keep both stars. On one page the key merges like any frontmatter key:
  a star on one side and an icon on the other both survive, and two different keys written on both sides conflict in the
  `frontmatter:favorite` region. Trashing keeps the key, so a restored page returns to its place.

Example. Nothing is starred and `P`, `Q`, `R` are starred in turn: `P` gets `i`, `Q` gets `between(i, None) = j`, `R` gets
`between(j, None) = k`. `R` moved to index 0 gets `between(None, i) = h`, and the list reads `R`, `P`, `Q`.

### Hidden tasks

- HIDE-1 **Key.** Only YAML boolean `hideTasks: true` hides the page's tasks and all descendants' tasks from the workspace task list.
  Any other value is ignored and reported as `invalid_hide_tasks`. `hideTasks` is a Basa key like `favorite`: it is not
  an extra or a property, and a database property of that name is renamed.
- HIDE-2 **Changes.** Showing tasks deletes the key with a null frontmatter patch. A folder-only page cannot hold the key
  and the command is refused. A duplicate or moved page keeps its own setting; a page made from a template does not inherit it.

### Importing the older registry

An older layout keeps `order` as a number per page in its registry, sorts each sibling set by it, and then replaces
the numbers by positions 0 to n−1. Opening a workspace that has such a registry writes no file (see "The older layout").

- IMP-1 **Once.** If the registry exists (in `.basa/`, or in the older folder when `.basa/` has none) and the index has
  not recorded `legacy_registry_imported`, the import runs and records that flag. A later change of the file is ignored.
  A file that is not a registry (not JSON, or without a `pages` object) is reported as `legacy_registry_unreadable` and
  does not set the flag, so the import waits for a readable file. If the index is lost and the file is still there, the
  import runs again and gives the same result; the rule is therefore a pure function of the workspace and that file.
- IMP-2 **Ids and order go to the index, in state `index`.** Registry entries are read in the document order of the
  `pages` object; the key is a file path with its extension (or a folder path for a folder-only page). An entry is
  skipped if its `id` fails ID-1 or repeats an earlier entry's id; a number that is not finite
  counts as absent. A page whose file holds a valid `id:` keeps it; a registry id that equals an id
  claimed by any file is discarded, and its page gets a new id by ID-2.
- IMP-3 **Order to keys.** For each sibling set that has at least one member with a finite registry `order`, and no member
  whose file holds an `order:` key, let the *numbered members* be those with a finite `order` that are not daily notes
  (DAY-2; their position is their date, KEY-8). Sort them by `order` ascending, ties by the KEY-8 tuple without the key
  element, and give them `spread(n)` keys in that order, with `n` their count, as provisional keys (state `index`). The other
  members stay unkeyed: they sort after the keyed ones by the KEY-8 tuple, so a missing `order` sorts last, as it does in
  the older layout. A set where a file already holds an `order:` is Basa's, and the registry is
  ignored for it. Pages in `.trash/` are not part of any set. The tie order and the order of the unkeyed members use the
  title rule of KEY-8, which is not locale-dependent, so import is exact except where that title order differs from the
  older layout's.
- IMP-4 **No file is written.** The import never writes provisional keys to files, and neither does a creation (KEY-9);
  a manual reorder promotes them (KEY-10 item 3).

Example. `pages` has `Alpha.md` (id `a1`, order 2), `Beta.md` (`b2`, order 0), `Gamma.md` (`g3`, no order) and
`Beta/Child.md` (`c4`, order 5). The root set has two numbered members, sorted Beta, Alpha, so the index holds `Beta = c`,
`Alpha = o` (`spread(2)`); `Gamma` stays unkeyed and sorts after them. The set `Beta/` holds `Child = i`
(`spread(1)`). Ids `b2`, `a1`, `g3`, `c4` are in the index with state `index`. Every workspace file keeps its bytes.

### Local state

- ST-1 **Location: outside the workspace.** `<state-root>/vaults/<key>/`, where `<state-root>` is
  `$BASA_STATE_DIR` if set, else `~/Library/Application Support/Basa` on macOS (the app is not sandboxed) and on the
  iPhone (`~` is the app's container, where only `Documents`, `Library` and `tmp` can be written, so a `.local`
  folder cannot be used there), `%LOCALAPPDATA%\Basa` on
  Windows, and `${XDG_STATE_HOME:-~/.local/state}/basa` elsewhere; `<key>` is the first 32 lowercase hex characters of
  the SHA-256 of
  the workspace's canonical absolute
  path (symlinks resolved, no trailing slash) as raw bytes. On the iPhone, a workspace inside the app's container is keyed
  by `ios-container:` followed by its path relative to the canonical container instead: the container moves when the
  app is reinstalled or updated, and the absolute rule
  would give the same workspace a new, empty state directory each time. A state directory that resolves inside the workspace
  root is refused (`state_inside_vault`).
- ST-2 **Contents.** `index.json` serializes `PathIndex`: `ids` maps workspace-relative paths to
  index-only ids, `file_ids` maps paths to ids last read from their files, `replaces` maps paths
  to the file id value displaced by an index id (non-string values as JSON text), `order_keys`
  holds provisional keys, and `legacy_registry_imported` is the registry import flag (IMP-1; an index written before
  2026-12 stores it under an older name, which still loads). The `file_ids` and
  `replaces` fields default when absent in an older index. The state directory also contains
  `base/`, `history/` and `journal/`, `batches/` (the records of `apply_batch`: `<id>.pending.json` from the batch's
  commit point, `<id>.done.json` after it is applied, 7 days) and `idempotency/<writer>/<sha256 of
  the key>.json` (the stored replies of `idempotency_key`, 7 days, at most 10,000), and `inbox-state.json`: what the person did with the Inbox's changes, `{"version": 1, "lamport": N, "entries":
  {"<page id>@<revision>": {"s": "read" | "unread" | "cleared", "l": N, "ms": …}}}`. `s` is the latest action on the
  change, `l` its Lamport number, and `ms` the time of the change; an entry is dropped 30 days after `ms`, and the oldest go first past 20,000. A device
  merges the hub's map of the same shape into it (`<hub state>/sync/inbox.json`; `basa_sync::inbox`), so the state
  follows the person across devices; the file itself is never synced as a workspace file. An entry carried over from an
  older store has `l = 0`. Deleting it lists every change as unread again and changes no page. `assistant/` holds what the
  in-app assistant keeps on this device: `config.json` (the chosen model or program with its arguments, never a key, and
  never synced), `upkeep.json` (where upkeep is on, and the revision of each page it last looked at) and
  `edits/<id>.json`, one per edit, with the page's text before and after it. Deleting it turns the assistant and upkeep off, drops waiting proposals and changes no page. There is no lock
  file (ST-5).
  Nothing in it is synced, watched or scanned.
- ST-3 **Rebuild.** Deleting `index.json` never changes a page file. Ids and keys that live in files are read back
  unchanged; the registry import runs again (IMP-1); duplicate detection takes branch 2.2; ids in state `index` that
  came from nowhere else (an Obsidian vault page not yet written) are generated anew. Deleting the whole state
  directory also empties the base store and journal, which the write path treats as missing bases and direct writes.
- ST-4 **"Writes no file" and the byte-identical check.** Opening a workspace creates and changes nothing under the
  workspace root, apart from the one-time rename of the older folder (see "The older layout"). The check takes, before and
  after opening, for every entry under the root (files, directories and
  hidden entries): relative path, size, modification time and the SHA-256 of files, and requires both lists to
  be equal. The state directory is outside the root, so nothing is excluded from this check.
- ST-5 **Lock identity.** The per-workspace lock is an exclusive `flock` on the canonical workspace root directory itself, opened
  read-only, not a file in the state directory. Every process that opens the workspace therefore contends on one object
  whatever its `BASA_STATE_DIR` is and however the workspace path is spelled. Opening a directory read-only and locking it
  changes no workspace entry, so ST-4 still holds. Removing the state directory while a process runs is unsupported: a write
  that finds its state directory gone is rejected `io` before the rename. Tests: two processes with different state roots
  contend (the second blocks or times out while the first holds the lock). A probe on macOS (Python `fcntl.flock`,
  `LOCK_EX|LOCK_NB`, on a directory descriptor) made a second process fail with `BlockingIOError` while the first held it;
  other filesystems, network volumes and Linux are untested. On Windows a directory cannot be locked
  (`LockFileEx` refuses a directory handle), so the lock there is the named mutex `Global\basa-vault-<first 32 hex
  characters of the SHA-256 of the lowercased canonical root>`, with the same properties: every process that names the
  root opens one kernel object, and a holder that dies abandons it to the next waiter (`crates/vault/src/lock.rs`).

Why outside. (1) The index is not synced. Obsidian Sync, iCloud Drive, Dropbox and Syncthing copy hidden
folders unless told otherwise; a path-keyed index copied to another device would describe paths that device does not
have. Outside the workspace the question does not arise, and sync needs no exclusion. (2) The check in ST-4 needs no
exception that a future writer could widen. (3) A workspace on a read-only volume, a backup or a shared folder opens. The
cost: a workspace that is moved, renamed or opened under another path starts with an empty state (ST-3 lists what that
loses), and a copy of a workspace made with the state does not carry it.

### Daily notes

A journal is found by its kind, a day's note is named by its date, and its title is derived from that date.

- DAY-1 **Date.** `today` takes an optional `YYYY-MM-DD`; without it the date is the local calendar date of the device
  when it is called (as `dateKey`). A date is valid iff it is a real Gregorian date with a four-digit year from 0001
  to 9999. A page named `2026-02-31` is an ordinary child, not a daily note.
- DAY-2 **Journal.** The page at the workspace root whose frontmatter says `kind: journal`; if there are several, the first in
  KEY-8 order. Its children whose file name base is a valid date are daily notes.
- DAY-3 **Path.** `<journal folder>/<YYYY-MM-DD>.md`, ASCII digits, zero-padded: `Journal/2026-11-12.md`.
- DAY-4 **Title.** The title of a daily note is not stored: no `title:` key is written, and the reader derives it from
  the file name. A daily note (DAY-2) that has no `title:` is titled with the long English form of its date,
  `Weekday, Month D, YYYY`, for example `Thursday, November 12, 2026` for `2026-11-12.md`. The day has no leading
  zero, and the form does not depend on the device's locale. A daily note that has a `title:` keeps it. A page that is
  not a daily note, even when its file name is a date, is titled by its file name as for any page, whatever its
  heading says.
- DAY-5 **Content.** Creating a page is its first write, so it writes `id:` (ID-5). A daily note is
  `---\nid: "<id>"\n---\n` with an empty body: the editor shows the title above the body, so a heading would repeat
  it.
- DAY-6 **Order.** A daily note is never given an order key; unkeyed dated notes sort by date, newest first (KEY-8).
- DAY-7 **Parent missing.** The journal is a page like any other, so each file below is a creation write with an `id:`.
  (a) No page has `kind: journal`: create `Journal.md` containing `---\nkind: journal\nid: "<id>"\n---\n`, then the
  note. (b) A folder-only top-level page named `Journal` exists: write that
  same `Journal.md` with the same content and use it (the folder-only rule of "Page ids and sibling order"). (c) `Journal.md`
  exists and is not a journal, or the path is otherwise taken: use `Journal 2.md`, `Journal 3.md`, … (first free, compared
  case-insensitively) containing `---\ntitle: Journal\nkind: journal\nid: "<id>"\n---\n`, because the name no longer implies
  the title. The parent is written before the child.
- DAY-8 **Idempotent and concurrent.** Under the workspace lock (ST-5), `today` re-checks existence at each step: it selects the
  journal (DAY-2), creates it only if still absent, then returns the child whose base is the date or creates it only if
  still absent. Two concurrent callers therefore converge on one journal and one note; the loser returns the winner's note
  and writes nothing. Calling it twice creates one note.

Example. No `Journal` anywhere; `today(2026-11-12)` writes `Journal.md` = `---\nkind: journal\nid: "Qk3_x9Lm-0aBcD2e"\n---\n` and then
`Journal/2026-11-12.md` = `---\nid: "Zp1-8fKq_w3Lm0Rt"\n---\n`; the title of the note is `Thursday, November 12, 2026`. A second call
writes nothing.

### Task dates

- TASK-1 **Syntax.** In a task's first paragraph as read by `tasks_in_doc`, a due marker is `📅` (U+1F4C5), optionally
  followed by U+FE0F, then zero or more spaces or tabs and a `YYYY-MM-DD` real Gregorian date valid under DAY-1.
  The date must be followed by whitespace or the end of the text. After the date, optionally spaces or tabs and a
  time `HH:MM` (`00` to `23`, `00` to `59`, two digits each), then whitespace or the end of the text, give the
  marker a reminder time. Anything else after the date, such as `9:00`, `25:00`, `09:60` or `09:00x`, is text.
- TASK-2 **Selection.** When several valid due markers occur, the last valid marker supplies the due date and its
  own time; the time of an earlier marker is ignored.
- TASK-3 **Reads.** Task reads report the selected date (`due`) and its time (`remind_at`) separately and remove the
  marker, the date and the time from `text`, collapsing whitespace around the gap to one space and trimming the
  result. The time is local time on the device that reads it. With no valid marker, `text` is unchanged and the due
  date is absent; an invalid date remains text; a date without a valid time has no `remind_at`.
- TASK-4 **Marker writes.** Basa writes the marker only when the person sets, changes or clears it with the date chip
  on a to-do or the Due cell of the Tasks view: `📅 YYYY-MM-DD` or `📅 YYYY-MM-DD HH:MM`. Setting replaces the selected
  marker in place; when there is none, the marker is appended to the checkbox's own line, before a trailing `^id`.
  Clearing removes every valid marker of the paragraph, so an older one does not come back. Checking a task changes
  only the checkbox byte, leaving the date and time intact. Other Obsidian Tasks signs such as `⏳`, `🛫`, `✅` and
  `🔁` remain text.
- TASK-5 **Tags.** A task's tags are the tags `inline_tags` reads from its first paragraph (`#tag` outside code and
  links, as for page tags), in order of appearance, followed by the page's `tags` property (frontmatter only: the
  `#tags` of the page's other tasks and text are not the page's part, so a `#work` on one task never tags its
  siblings). Duplicates that differ only in case collapse, keeping the first spelling. A nested tag such as
  `project/basa` stays as written, and `text` keeps the tags in it. A read that lists tasks for a screen also reports the two parts apart, the tags
  written on the task and the page's `tags` property, so that a page with several tags does not count or group each of
  its tasks once per tag; the combined list above stays the `tags` of a task that agents read.
- TASK-6 **Box.** A bullet item is a task when its first text is `[`, then nothing, a space, a no-break space, `x` or
  `X`, or one custom state character, then `]`, then white space or the end of the line. The state character is
  none of: white space, a digit (any Unicode numeric character), `[`, `]`, `^`. A box holding a digit, such as the
  citation lines `- [1] source` and `- [2] source` of an imported page, is therefore no task: the item stays an
  ordinary bullet item, with its text unchanged, and is not read by `tasks_in_doc`, not counted by task reads and not
  rendered as a checkbox. `[^1]` is a footnote reference, and a box of two or more characters (`[12]`, `[ab]`) is not a
  state either.
- TASK-7 **Checklist.** A bullet list whose bullet character is `+` and whose item starts with a TASK-6 box is a
  checklist. Its items are not tasks: no task read lists them, and a `📅` in them is text. `-` and `*` lists stay
  to-do lists, and ordered lists are never tasks. The `taskList` node of a checklist has the attribute
  `checklist: true`; a node without it is a to-do list. Each list decides for itself, so `- [ ] Trip` with
  `  + [ ] Socks` under it is a to-do holding a checklist. A change of bullet character starts a new list in
  CommonMark, so one list never mixes kinds: a to-do list directly followed by a checklist is two blocks, and
  ordinary items in a `+` list are split off and written with `-`, as ordinary items among tasks always are. A
  checklist is written `+ [ ] ` (state `x` or a custom character as in TASK-6); inside a table cell it is
  `<ul data-type="taskList" data-checklist="true">`, and the HTML export gives the list the classes
  `tasks checklist`. The index of a task (as `task.setChecked` and the agents' `item_path` use it) counts every
  checkbox item of the page, checklist items included, so listing the to-dos skips numbers but never renumbers
  them.
- TASK-8 **Reminder.** A reminder exists for an unchecked task whose selected marker has a time (TASK-1), on a page
  that is not in the trash, archived or under Templates. Hiding a page's tasks (`hide_tasks`) hides them from the
  Tasks view only; a reminder set there still exists.

Examples: `- [ ] Call Meta 📅 2026-11-20` reads as text `Call Meta` and due `2026-11-20`;
`Before 📅2026-11-20 after` reads as `Before after` with the same due date. In
`First 📅 2026-11-20 then 📅️ 2026-11-21`, the last marker (with U+FE0F) supplies `2026-11-21`, leaving
`First 📅 2026-11-20 then` as text. `📅 2026-02-31`, `2026-11-20` without the emoji, and
`📅 2026-11-20x` have no valid marker and stay unchanged. `- [ ] Pay rent 📅 2026-12-15 09:00 today` reads as
text `Pay rent today`, due `2026-12-15` and `remind_at` `09:00`; `📅 2026-12-15 9:00` and `📅 2026-12-15 25:00` have a
due date and no reminder, and keep the time as text. `+ [ ] Passport` is a checklist item and is not read as a task.

### Block ids `^id`

Alphabet and length: `^` plus `[A-Za-z0-9-]{1,64}` (no underscore, unlike page ids), as Obsidian writes them.

- BID-1 **Two placements.** *Trailing*: one space or tab, `^id`, then optional spaces and tabs, at the end of the block's
  last text line; the pattern is `[ \t]\^([A-Za-z0-9-]{1,64})[ \t]*$`. *Marker line*: after the block, one blank
  line, then a line that is only `^id` at column 0 (Obsidian's form for blocks that cannot end in text). The reader accepts
  a marker line after any top-level block; the writer chooses by block type, below.
- BID-2 **By type.**

  | Top-level block | Written as | Example |
  |---|---|---|
  | paragraph, and a paragraph that is one image or attachment | trailing, on the last line | `A thought ^idea-1` |
  | heading | trailing, at the end of the heading content, before any closing `#` run; for setext, on the text line | `## Goals ^goals` |
  | list (bullet, ordered, task), as a whole | marker line after the last item | `- a\n- b\n\n^list0001` |
  | table | marker line (a line directly after a table would be read as a row) | `\| a \|\n\|---\|\n\| 1 \|\n\n^tbl00001` |
  | blockquote and callout | marker line after the quote | `> [!note] T\n> body\n\n^c0ffee12` |
  | fenced code block | marker line after the closing fence, never inside it | see below |
  | math block `$$ … $$` | marker line after the closing `$$` | `$$\nx\n$$\n\n^eq000001` |
  | HTML block, `<!-- toc -->`, columns, details, aside | marker line after the block's last line (after the closing tag) | `</details>\n\n^tog00001` |
  | thematic break | marker line after it | `---\n\n^rule0001` |

  A trailing id on a list item names that item and is not the list's id; item ids are kept as text of the item
  (fixture `block-anchor`) and are not addressable.
- BID-3 **Marker lines.** A marker line is not a block: it sets `attrs.blockId` of the block before it and is part of
  that block's span by ENV-5, and the serializer writes `attrs.blockId` back by BID-2 for every block type. A paragraph
  that the mapping turns into an image or attachment block keeps its `blockId`.
- BID-4 **When written.** `^id` is written only by the `assign_id` operation, when an agent first targets a block; never
  at read or scan, and not by editing operations except as BID-6 says. The id is 8 characters from `[a-z0-9]` (CSPRNG),
  checked against every `^id` already in the page. The insertion is part of the same atomic write as the
  targeted edit, if any.
- BID-5 **Insertion point.** At the end of the block's last non-blank line (trailing form: before the line terminator; marker form: after that
  line, then a blank line and the marker line). The block's own trailing blank lines and its final-newline state are kept: a
  last block with no final newline stays without one, so `…\n\n^id` ends the file. The file's line terminator is used.
- BID-6 **Existing ids.** An id is preserved by every edit and moves with its block. *Replace* keeps the replaced block's id
  on the first block of the replacement, in the form BID-2 gives that block's type, unless the supplied Markdown carries its
  own `^id`: if that id equals the replaced block's it is kept, if it differs the operation is `invalid`. *Delete* removes the
  id with the block. An *insertion* carries exactly the ids its Markdown supplies. A supplied id that equals the id of
  another block of the page is `invalid`. Examples: replacing `text ^old` with `changed` gives `changed ^old`; with
  `a\n\nb` it gives `a ^old\n\nb`; with `x ^new` it is `invalid`.
- BID-7 **Duplicates.** Ids are unique per page, not per workspace. If two blocks of a page already carry the same id (written
  by another tool) both stay as written, the scan reports `duplicate_block_id`, and addressing that id returns an ambiguity
  error that names both blocks. An id on a read-only page is read but never written (UTF-4).
- BID-8 **Nested paragraphs.** Ids on paragraphs inside lists, quotes and table cells are kept as text and are not
  addressable.

Example (fenced code block). The source `` ```py\nx = 1\n```\n\nnext\n `` with the first block targeted becomes
`` ```py\nx = 1\n```\n\n^k3x9q2ab\n\nnext\n ``: the block's span grows by the marker line and its blank line; `next` keeps
its bytes. For a paragraph `text\n\nnext\n` the result is `text ^k3x9q2ab\n\nnext\n`.

### Database additions

Every addition is an optional key of the `database:` frontmatter mapping, so a file without them reads as before and
writes back byte for byte (the writer emits a key only when its field is set; the database fixtures in `spec/fixtures/vaults/`
are tested for it), and other Markdown apps ignore them. Keys are camelCase. `crates/core/src/model.rs` holds the
fields, `migrations.rs` reads them (an invalid value is dropped, as for the older keys) and `page_file.rs` writes them.

| Where | Key | Meaning |
|---|---|---|
| database | `description` | Text under the title. |
| database | `defaultTemplate` | Id of the template page "New" uses. |
| property | `description` | Tooltip on the column header. |
| property | `type: created`, `type: edited` | The row page's creation or last-edit time, in milliseconds, read from the row and never stored in it. Shown in UTC as `YYYY-MM-DD HH:mm` unless `dateFormat` says otherwise. |
| property | `type: formula`, `formula`, `result` | The expression, and what it gives: `checkbox`, `number`, `text` or `date`. `result` is read only on a formula. |
| property (date, created, edited, formula giving a date) | `dateFormat` | Display pattern; Moment tokens `YYYY YY MMMM MMM MM M dddd ddd DD D HH H mm ss` and `[text]`, as the template tokens of `templates.rs` do, and a lone `d` or `dd` is the day of the month (`MMM d` shows `Apr 8`), `yyyy` is `YYYY`. Only the display changes: the stored text, sorts and filters stay on the ISO date. |
| view | `filterMode` | `and` (also when absent) or `or`: how `filters` combine. Any other value reads as absent. |
| view | `properties` | Shown property ids in order, without the title. When present it replaces `hidden`; the core only carries it, the editor decides the columns. |
| view | `wrap`, `frozen` | Cells wrap; the first `frozen` columns stay while the table scrolls sideways. |
| view (table, list, timeline) | `pageIcons` | `true`: every row shows a page icon before its title. Absent: a row shows only an icon set on it (or the lock of an encrypted page). |
| view | `groupOrder`, `groupHidden` | Board column order and hidden columns, as option ids; `""` is the column of rows without a value. |
| filter rule | `op: lte`, `op: gte` | On or before, on or after, for numbers, dates and the row times. |
| filter rule | `relative` | One of `today`, `tomorrow`, `yesterday`, `weekAgo`, `weekAhead`, `monthAgo`, `monthAhead`, in place of `value` (which is then absent). |

- DB-1 **Dates are text.** A date is `YYYY-MM-DD`, optionally `YYYY-MM-DDTHH:MM`, and a range is `start/end`. A
  row's own date property is a day or a range of days: `YYYY-MM-DD` or `YYYY-MM-DD/YYYY-MM-DD`, the ISO 8601
  interval spelling without times, which is one frontmatter scalar (`Due: 2017-11-18/2017-12-02`). Reading keeps the
  leading `YYYY-MM-DD` of each end, so a time on either end is dropped and a range whose end is not a day reads as its
  start; the range is written back as the same text, byte for byte. A filter on a date compares the day of the
  cell with the day of the rule, and a sort orders by it; both use the start of a range (two ranges with one start
  tie, in page order). The cell shows a range as `start → end`, each end in the property's `dateFormat`
  (`formatValue`; a range with no `dateFormat` shows its two ISO days). A time of day appears only in a formula's
  result. Limits: Obsidian shows the range as text; the editor's date picker holds one day, so a range cell shows
  both days and the picker that opens holds the start, and choosing a day there replaces the range with that day.
  The Notion importer writes a Notion range in this form, and a date that had a time keeps its day and is reported
  `date_time_dropped`, once per property.
- DB-2 **Today comes from the caller.** The core has no clock. `visibleRows`, `groupRows` and `formulaValues` take the
  local day as `YYYY-MM-DD` (with `THH:MM` for `now()`), and `basa db rows` reads it from `date(1)`. Without a valid
  day a relative rule matches no row and `today()` is a formula error. `weekAgo` and `weekAhead` are 7 days;
  `monthAgo` and `monthAhead` move the month and keep the day, or the last day of a shorter month (`2026-03-31` and
  `monthAgo` give `2026-02-28`).
- DB-3 **Filter semantics.** With no `filterMode` every rule must match; `or` needs one; no rules show every row.
  `isNot` also matches a row with no date. A `lte`/`gte` rule without a value matches nothing. A formula is
  compared, sorted and grouped by its value, and a formula that fails reads as empty. Rows that tie keep their page order,
  and empty values sort last in either direction.
- DB-4 **Board columns.** The groups of a select are the option columns, and the column without a value first. A
  `groupOrder` puts the options it names first in its order; the others follow in their option order; the no-value
  column stays first unless `""` is named. `groupHidden` marks columns hidden, and their rows stay in them; the
  count of a column is its number of rows. A formula giving a checkbox groups as a checkbox does.
- DB-5 **Formulas.** The language is Notion's formula syntax, restricted to this subset:
  `prop("Name")` (case-insensitive; `Title` and `Name` are the page title when no property has the name), numbers,
  `"text"` with `\"`, `\\`, `\n`, `\t`, `true`, `false`; `+ - * / %`, `== != < <= > >=`, `and or not` and `&& || !`;
  `if ifs and or not empty`; `length concat format contains lower upper replace replaceAll test` (regular expressions
  as the Rust `regex` crate reads them, `$1` in a replacement); `round floor ceil abs min max toNumber`; `now today
  dateStart dateEnd dateAdd dateSubtract dateBetween formatDate`; a call may be written `a.f(b)` for `f(a, b)`.
  Values are number, text, checkbox, date (a start with an optional end) and empty. An empty number reads as 0 in
  arithmetic, an empty checkbox as false; `==` between two empty values or an empty and an empty text is true; an order
  comparison with an empty value is false; a date compares by day when either side has no time. `and`, `or`, `if`
  and `ifs` do not evaluate what they do not need. `dateEnd` gives the start when there is no end. `dateAdd` units
  are `years quarters months weeks days hours minutes`, singular or plural; `dateBetween(a, b, unit)` is `a - b`
  truncated toward zero. A formula refers to another formula but not to itself.
- DB-6 **Errors have a position.** A formula that fails gives its message and `at`, the offset in the expression
  counted in UTF-16 code units (the index of a JavaScript string). `checkFormula(expr, database)` finds syntax errors,
  unknown functions, wrong argument counts and unknown `prop("…")` names without a row; type errors appear when a row
  is evaluated. In the view a failing cell shows `{error}`, and in `basa db rows` the cell is `{"error": message}`.

### Database additions: relations, rollups, charts and timelines

Like the keys above, every addition is an optional key, so a file without them reads as before and writes back byte for
byte (the writer emits a key only when its field is set), and other Markdown apps ignore them. Keys are camelCase.
`crates/core/src/model.rs` holds the fields, `migrations.rs` reads them (an invalid value is dropped, as for the older
keys: an unknown function, a number format that is not listed, `decimals` over 6, a chart kind that is not listed, a
`button` that is not an object, a key on a property type that does not take it), and `page_file.rs` writes them.

| Where | Key | Meaning |
|---|---|---|
| property | `type: rollup`, `rollup: {relation, property, function}` | `function` (a name of DB-10) over `property` (a property id, or `title`) of the rows the relation property `relation` leads to. Never stored in a row. |
| property | `type: button`, `button` | The button's `{label, actions}`, stored as it is (the "Button block" section has the action schema). No value. |
| property | `type: id`, `prefix` | A row's identifier, stored in the row under the property's name as `PREFIX-7`, or `7` without a prefix. A new row takes one more than the highest number any row holds. |
| property (relation) | `relation: {database, reverseOf, limit}` | `database` is the id of the database page the links point to. With `reverseOf` (the id of a relation property of that database) the property is the other side of that relation: computed, never stored in a row. `limit` is the most links a row may hold (1 for the sub-items parent). |
| property (number, formula, rollup) | `numberFormat`, `currency`, `decimals` | How a number shows (DB-11). The stored number never changes. |
| view | `calcs` | A mapping of property id (or `title`) to a function of DB-10: the footer under a table (DB-12). |
| view (`type: chart`) | `chart: {kind, x, y: {function, property}, sort, hideEmpty}` | `kind` is `bar`, `column`, `line`, `donut`, `area`, `pie`, `radar`, `polar`, `scatter`, `bubble`, `heatmap`, `calendar` or `cloud`; `x` a property id or `title`; `sort` is `x` or `value` (DB-13). |
| view (`type: chart`) | `chart.by`, `chart.xGroup`, `chart.size`, `chart.stacked`, `chart.scheme`, `chart.animate` | `by` a property id: a second grouping, one series per group (`bar`, `column`, `line`, `area`, `radar`, `polar`) or the rows of a `heatmap`. `xGroup` is `day`, `week`, `month` or `year`: how the days of a date `x` are grouped (`month` when absent; a `calendar` groups by day). `size` a number property id: the size of a `bubble` point. `stacked: true` stacks the series. `scheme` is `green`, `blue`, `purple`, `orange` or `red`: the colour ramp the chart uses instead of its own colours. `animate` is `{duration, play}`: `duration` is 0 to 5000 milliseconds (600 when absent, 0 turns it off), `play: true` adds a button that builds the chart point by point (DB-13). |
| view (`type: timeline`) | `dateProp`, `endProp`, `zoom` | `dateProp` is a date property (a day or a range, DB-1); with `endProp` the bar runs from the day of `dateProp` to the day of `endProp`; `zoom` is `day`, `week`, `month`, `quarter` or `year` (DB-14). |
| view | `subItems` | `nested` or `flat`: whether sub-items show under their parent (DB-15). |
| view (board) | `subGroupBy` | A property id: the lanes inside each column, in the group order of DB-4. |
| database | `subItems`, `dependencies` | The id of a self-relation property: the parent item (limit 1), and "Blocked by" (DB-15). |

- DB-7 **Relation links resolve to page ids.** A relation cell is a list of `[[link]]` texts, as before; the file keeps
  only these. `relation.rs` turns a link into a page id by one rule, and display, reverse lookup, rollups, filters, the
  agent tools and the importer all use it. The text is first cleaned: `[[`, `]]`, an alias after `|` and a `.md` or
  `.canvas` extension are dropped. When the property names a database, only that database's live rows are candidates (not
  trashed, and not inside a trashed page): the workspace path without `.md` is tried first, ignoring case (an exact-case
  match breaks a tie between two paths that differ only by case); then a title that exactly one candidate has, ignoring
  case and accents as the search does; then, for a link with folders, the last segment as a title. Two candidates with
  one title make the link `Ambiguous`, shown as a broken chip and matched by nothing. A link no candidate fits is
  `Missing`. When the property names no database the body-link rule of `search.rs` applies, which takes any live page.
  The picker stores the title when it resolves to the row alone, and otherwise the workspace path without `.md`
  (`[[Projects/Alpha]]`), which is unique; `link_target` checks that what it gives resolves to the row. Comparisons are of
  resolved ids, never of link text.
- DB-8 **A reverse relation is derived.** The property with `reverseOf` has, in each row, the rows of the source database
  (`relation.database`) whose forward property resolves to that row (DB-7), in the source database's row order, as link
  texts that resolve (by DB-7, with the reverse property's own definition) to those rows. Nothing of it is written: the
  writer emits no value for it, and a row file that has a key named like the reverse property keeps that key and its
  value byte for byte (the reader leaves it with the unclaimed keys); it is ignored for display. Links live only on the
  forward side, which Obsidian reads.
- DB-9 **One evaluation context.** Formulas, created and edited times, reverse relations and rollups are computed
  together, keyed by (database, row, property), over the pages the caller holds (the editor's mirror has everything
  needed: each page's `properties`, `database`, `path`, `parentId`, `trashedAt` and `createdAt`/`updatedAt`; nothing
  else is read). A rollup goes through a forward or a reverse relation and reads any property of the related rows,
  including a formula or another rollup; a formula reads a rollup with `prop("Name")`; filters, sorts, groups,
  calculations and charts read these values, and an error reads as empty there. A property whose cell cannot be computed
  shows `{error}` with the message (DB-6). Cycles are found over (database, property) pairs before any row is read: a
  formula that names another computed property in `prop("…")`, and a rollup whose relation names its database and which
  reads a computed property there, are edges. Every property on a cycle, and every one that reads it, is an error in
  every row (`A refers to itself through B`), whether the rows would have read each other or not. A cycle that only the
  data makes (a relation without a database, `prop(` with a computed name) is caught when it is entered. Without a
  workspace (a caller that has only the rows of one database) rollups and reverse relations are empty, not wrong.
- DB-10 **Aggregate functions.** `aggregate.rs` has Notion's names: `showOriginal`, `countAll`, `countValues`,
  `countUnique`, `countEmpty`, `countNotEmpty`, `percentEmpty`, `percentNotEmpty`, `sum`, `average`, `median`, `min`,
  `max`, `range`, `earliest`, `latest`, `dateRange`, `checked`, `unchecked`, `percentChecked`, `percentUnchecked`. The
  list a type offers: the first eight for every type; with `sum`, `average`, `median`, `min`, `max`, `range` for a
  number; with `earliest`, `latest`, `dateRange` for a date, created or edited; for a checkbox only `showOriginal`,
  `countAll`, `checked`, `unchecked`, `percentChecked`, `percentUnchecked`; none for a button. A formula and a rollup are
  taken by their result (`resultType`: a formula's `result`, `text` without one; a rollup is `number` for the counts, sums
  and percentages, `date` for `earliest` and `latest`, `text` for `showOriginal`). A function that the type does not
  offer is an error, `sum is not available for a text property`. A cell is empty when it is null, empty text, an empty
  list or an unchecked checkbox (the `empty` filter's rule); `0` is a value. Over an empty list of cells (no rows) the
  counts, `checked` and `unchecked` are 0 and every other function is empty. Over rows, `sum`, `average`, `median`, `min`,
  `max` and `range` read only the cells that are numbers: `sum` of rows with no number is 0, the others are empty; the
  median of an even count is the mean of the middle two. The four percentages
  are 0 to 100 and are of all rows. `earliest` is the first start and `latest` the last end among the dates (a date
  without an end ends at its start), as `YYYY-MM-DD` or with `THH:MM`; `dateRange` is the days between them. `countValues`
  and `countUnique` count the items of a list cell one by one. `showOriginal` gives the text each non-empty cell shows,
  one per list item, as a list.
- DB-11 **Number formats.** `numberFormat` is `number` (also when absent), `commas`, `percent` or `currency`. `number`
  shows the number as it is, or with `decimals` digits after the point when set. `commas` puts a comma between each three
  digits of the whole part. `percent` shows the value times 100 and a `%`, so `0.25` is `25%`, as Notion does (Notion
  stores `0.25` for 25%); without `decimals` it shows up to six digits of the fraction and no trailing zero. `currency` shows
  the symbol of the ISO 4217 code `currency` (`$ € £ ¥ ₩ CN¥ ₹ CA$ A$ MX$ R$`; any other code before the number, as
  `CHF 5.00`; USD when absent), with commas, and `decimals` digits, by default 0 for KRW and JPY and 2 for every other
  code. A negative number has the minus first (`-$1,234.50`, `-25%`) unless it rounds to zero. Rounding is half away from
  zero. A formula or a rollup with a number format shows its number the same way. The format only changes
  `formatValue`; `writeProperty` and `readProperty` give the same number for every format.
- DB-12 **Calculations under a table.** `calcs` is computed over the rows the view's filters keep (all of them when the
  view has none), after formulas, rollups and reverse relations are computed (DB-9): `calcValues` gives, for each key, the
  function, the value, the text the footer shows and, when the calculation cannot run (a function the type does not
  offer, a property that is gone), an `error` and a null value. The text follows the column: sums, averages and the
  like use the property's number format, `earliest` and `latest` its `dateFormat`, counts are whole numbers,
  percentages are whole percents, and a `dateRange` has its unit (`9 days`).
- DB-13 **Chart series.** The view's chart is computed over the rows its filters keep. The rows are grouped by `x`: the
  groups of a select or a multi-select (a row counts in each of its options, as a board counts it) and the two of a
  checkbox are those of DB-4; for a date, a group per month (`YYYY-MM`), ascending, a range counting by its start; for
  any other type, a group per distinct shown value
  (per list item), in natural order. Rows without a value form the group with no key, first, and it is left out when it
  has no rows. `y` is the function over the `property` of the rows of each group, `countAll` when it has no property
  (any other function needs one). With `hideEmpty` every group without rows is left out, otherwise the options with no
  row stay with a value of 0 for a count. `sort: value` orders the largest value first, empty values last, ties in
  group order; `sort: x` (also when absent) keeps the group order. Each point carries its key, label, colour, value, the
  text of the value, the number of rows and their ids. The editor draws.

  The other keys of the chart change that computation only as follows. A date `x` is grouped by `xGroup`: a day
  (`YYYY-MM-DD`), a week (named by its Monday, `YYYY-MM-DD`, weeks starting on Monday), a month (`YYYY-MM`, as above) or
  a year (`YYYY`); any other `x` ignores it. `calendar` needs a date, created or edited property for `x` and groups by
  day: its points are the days that have rows, keyed by the day, and an `xGroup` other than `day` is an error. With `by`
  (the kinds `bar`, `column`, `line`, `area`, `radar`, `polar`; any other kind ignores it) the result keeps `points` (all
  the rows) and adds `series`: one entry per group of `by` (the order of DB-4, a date grouped by month, the group with no
  value first and left out when it has no rows, empty groups left out with `hideEmpty`), each holding a value for every
  group of `x`, in the order of `points`, computed over the rows that are in both groups. `heatmap` is that result and
  requires `by` (its columns are the groups of `x`, its rows the groups of `by`; a cell whose count is 0 is empty).
  `scatter` and `bubble` do not group: `x` and `y.property` must be number properties (`size` too for a bubble), each row
  that has a number in all of them is one point with `x`, `y` and, for a bubble, `size`, its key the row id and its
  label the row title, in the view's order (`sort` and `hideEmpty` do not apply, and a property that is missing or is not
  a number is an error that names it). `stacked`, `scheme` and `animate` are returned as written. `pie`, `donut` and
  `cloud` draw the points of `x` alone.
- DB-14 **Timeline dates.** The bar of a row runs from the day of `dateProp` (its start, when it holds a range) to the day
  of `endProp` when the view has one, otherwise to the end of the range of `dateProp`, otherwise it is one day. Both days
  are included (DB-1). A row with no date is not on the timeline. An end before the start is read as a one-day bar at
  the start. Moving a bar keeps its length and rewrites the property or properties it comes from; resizing cannot put the
  end before the start; a bar of one day is written as a single day (`2026-11-15`), never as a range of one. With
  `endProp` the start and the end are written in one `page.setProperties`. Only a date property the row stores can be
  moved: a formula, a created, an edited or a rollup cannot. `dependencies` draws an arrow from each row of the
  "Blocked by" property to the row it blocks, and nothing is scheduled from it. These are the contract of the editor and
  the agent tools; the core stores `dateProp`, `endProp` and `zoom` and checks `zoom`.
- DB-15 **Sub-items and dependencies.** `subItems` of the database names a self-relation with `relation.limit: 1` (the
  parent item), usually with its reverse side as "Sub-items"; `dependencies` names another self-relation ("Blocked by")
  with its reverse side "Blocking", and cycles among dependencies are allowed. Sub-items are sibling row files of the
  database; a row's own subpages are ordinary pages and not sub-items. The first link of the parent property decides, and
  a parent that is not a live row of the database counts as no parent, so the row is at the top. `subItemTree` lists the
  rows in nested order for the rows a view shows: a row follows its parent, siblings keep the view's order, and a row
  whose parent is not among the shown rows is at the top level (a sub-item that matches the filters while its parent does
  not is shown there). A cycle written outside Basa (a under b under a) has no top: its rows are at the top level with
  `cyclic` set, and rows under them still nest. `wouldCycle(row, newParent)` is true when `newParent` is the row itself
  or one of its sub-items at any depth; the editor and the agent tools refuse such a parent. A view's `subItems` is `nested` or
  `flat`; `subGroupBy` on a board gives lanes inside each column.

### Repeating templates

Frontmatter keys of a page under the Templates page that repeats (`crates/core/src/recurring.rs`), and of the
pages it makes. Keys are found whatever their case; all are optional, and a file without them reads and writes back byte for byte.

- REP-1 **Template keys.** `repeat: daily | weekdays | weekly | monthly` turns repeating on (any other value repeats
  nothing). `repeat-into: "[[Path/To/Page]]"` is where the pages go: a page named by its path of titles from the top level
  (`Work/Meetings`), else by a unique title; absent, the pages go into the database `templateFor` names, else to the top level. A
  destination that is named and not found is not replaced by another place: the template is skipped and stays due.
  `repeat-last: <period key>` is the last period a page was made for.
- REP-2 **Period keys.** `daily` and `weekdays` use the day, `YYYY-MM-DD` (`weekdays` makes nothing on a Saturday or a
  Sunday); `weekly` the Monday of the week, `YYYY-MM-DD`; `monthly` the month, `YYYY-MM`. The day is the caller's local day
  (DB-2). A template is due when `repeat-last` is not the key of today's period.
- REP-3 **Marker.** A page made for a period has `repeat-of: <id of the template>` and `repeat-period: <period key>` in its
  frontmatter, and not the template's `repeat`, `repeat-into`, `repeat-last` and `templateFor`. A live page (not in the
  trash) with both keys is the page of that period, whoever made it: a run that finds one writes `repeat-last` and makes
  nothing. The marker is on the page that is written last of a copy (subpages first), so a page that has it was made whole.
- REP-4 **Orphans.** A crash after the subpages and before that page leaves a folder under the destination, named as the template
  names its pages, with no page file next to it. It is reported (`repeatOrphans`) and is neither reused nor removed.
- REP-5 **The scheduler.** One device per workspace makes the pages (BRIDGE.md, `templates.runDue`): the one whose id is the
  frontmatter key `repeatScheduler: <device id>` on the workspace's Templates page (`kind: templates`). A device id is a UUID the
  device keeps in its own settings (UserDefaults). The key is a page of the workspace, so it syncs with the rest of it. It is written
  only on a person's action, never when a workspace is opened: when a template's repeat is first set in the editor and the key is
  absent, and when "Make repeating pages on this device" is turned on in Settings, which replaces another device's id; turning it
  off removes the key if it is this device's. A device whose id is not the key makes nothing. With no key, nothing is made, and
  the template's bar says so and offers "Make them on this device" (a workspace with repeating templates and no key shows this).
  Two devices that make pages offline at once, after a change of the key that has not synced, can make two pages for one period.

## Fixtures

`spec/fixtures/index.json` lists the single-file and workspace fixtures with their inputs and expectations. Each entry has a
short `source` description, an `input` and an `expected` file, and `recordedOutput` for the single-file ones.
Single-file fixtures contain generated parse trees, Markdown, import plans or frontmatter edit results. The workspace fixtures
in the index have an `input/` tree, an `operation.json` with the commands of the case, and an `expected/` tree captured
after them; `input.json` is the manifest of the input tree. Registry timestamps and generated ids in an expected tree are
values of the recorded run, not universal constants. `spec/fixtures/vaults/` holds further workspace fixtures, each with a
`README.md` that says what its files are and what is expected of them, among them `older-layout` for the layout
described in "The older layout".
