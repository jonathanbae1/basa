# Editor bridge

This document specifies the messages exchanged between the native shell and the editor. The contract does not depend
on the shell's implementation language.

All messages below are JSON objects with the indicated literal `type`. `?` means the key may be omitted, not that it
is necessarily nullable. Examples are JSON, not JSON strings. Host means the native shell; editor means
JavaScript in the web view. Host messages go to `window.basa.receive`; editor messages use
`window.webkit.messageHandlers.basa.postMessage`, or are logged in a browser without a host
(`editor/src/bridge/bridge.ts`). The host accepts only objects with a string `type` from the main frame of
`basa://editor`; it rejects other origins, frames and malformed envelopes. The
JavaScript transport does not await the WebKit reply; `ack` is a separate host message.

The editor reads optional `window.basaResourceBases?: {files: string, embed: string}` at every use,
defaulting to `basa://files/` and `basa://embed/` when it is absent (or there is no `window`). Only a native
host's document-start shim sets it, as a non-configurable frozen pair whose values end in `/`, before the
editor scripts run; there is no URL query or preference override. File URLs and their size `HEAD` requests
use the `files` prefix; embedded page frames and `embedContent`/`embedFolder` iframe sources use the `embed`
prefix (`editor/src/host/resourceBases.ts`). No stored Markdown or attachment IDs change.

Navigation can finish before the editor's module has run or while it loads the WebAssembly core and chunks.
When neither `window.basa` nor `window.basaStartup` exists, a host can listen for the `basa-started` event.
Await `window.basaStartup` and check `window.basa` before sending the first message. On startup failure the
editor shows the error in `#root` instead of installing the bridge. `ready` comes after the first `loadPage`.

With the native keyboard bar enabled, opening a saved document or following a task does not raise the
keyboard. An empty editable page can still take focus. A flush during composition must still submit pending
document edits, including their request ID. A phone host also sees `dirty: true` while the input method
owns marked text, even when the committed document itself is clean.

## Message shapes and instrumentation

The metrics and debug messages below describe the instrumentation surface.

| Direction | Message | Fields and types | Example |
|---|---|---|---|
| Host → editor | `getMetrics` | No other fields. | `{"type":"getMetrics"}` |
| Host → editor | `debugState` | No other fields. | `{"type":"debugState"}` |
| Editor → host | `ready` | `editableAtMs: number`, editor `performance.now()` milliseconds. | `{"type":"ready","editableAtMs":123.4}` |
| Editor → host | `metrics` | `keystroke: Primary`, `keystrokeDetail: Report`; types below. | `{"type":"metrics","keystroke":{"source":"afterRender","samples":0,"p50":0,"p95":0,"max":0},"keystrokeDetail":{"primary":{"source":"afterRender","samples":0,"p50":0,"p95":0,"max":0},"eventTiming":{"supported":false,"events":0,"reported":0,"p50":0,"p95":0,"max":0,"p50IsUpperBound":false,"p95IsUpperBound":false},"afterRender":{"samples":0,"p50":0,"p95":0,"max":0},"rafProxy":{"samples":0,"p50":0,"p95":0,"max":0}}}` |
| Editor → host | `state` | Debug snapshot; fields and empty-editor case below. | `{"type":"state","text":"","selectionFrom":0,"selectionTo":0,"activeBlockType":null,"pageId":null,"dirty":false}` |
| Editor → host | `openLink` | `href: string`; the host opens only `http`, `https` or `mailto` URLs. | `{"type":"openLink","href":"https://example.com/"}` |
| Editor → host | `log` | `level: "info" \| "warn" \| "error"`, `text: string` | `{"type":"log","level":"warn","text":"example"}` |

Sources: dispatch and replies `editor/src/bridge/bridge.ts`; writes
`editor/src/bridge/pageSession.ts`; `openLink` and `log` `editor/src/host/bridgeHost.ts`.

Metrics types (`editor/src/bridge/metrics.ts`): `Summary = {samples: number, p50: number, p95: number, max: number}`,
`Primary = Summary & {source: "eventTiming" | "afterRender"}`, `EventTiming = {supported: boolean, events: number,
reported: number, p50: number, p95: number, max: number, p50IsUpperBound: boolean, p95IsUpperBound: boolean}`, and
`Report = {primary: Primary, eventTiming: EventTiming, afterRender: Summary, rafProxy: Summary}`. Values are
milliseconds except counts and booleans. `keystroke` equals `keystrokeDetail.primary`.

For `state`, the empty-editor example is the complete minimal object. With an editor, the object instead has
`text: string`, `selectionFrom: number`, `selectionTo: number`, `activeBlockType: string`,
`activeBlockPath: string[]`, `pageId: string`, `revision: string`, `dirty: boolean`, `pendingWrites: number`,
`lastWriteError: string | null`, `blockText: string`, `caretAtBlockEnd: boolean`, `selectedText: string`,
`viewport: {width: number, height: number}`, `blockCount: number`,
`blocks: ({index: number, type: string, text: string} & Rect)[]`, `handle: Rect | null`, and
`toolbar: ({label: string} & Rect)[]`; `Rect = {x: number, y: number, width: number, height: number}`. `blocks`
contains at most 24 visible top-level blocks, in document order.

### Ordering and semantics

- The host sends the mirror before the first page and may replace it as the index changes. The mirror
  replaces the entire index, with sibling order determined by entry order.
- The editor posts `ready` once per web-view lifetime, after the first loaded page is mounted, focused
  and has passed the first render; it is not a per-page reply.
- Block ids are ephemeral per load: initial top-level blocks are `b<generation>-<index>`; newly inserted
  blocks get subsequent ids. The acknowledged load or write is the baseline; `blocks` contains new or
  changed top-level nodes, and `order`, when the id sequence changes, contains the entire current order.
  Omission from `order` means deletion. Trailing editor-only empty paragraphs are excluded.

## Bridge messages

`Revision` is a string containing the SHA-256 hex of the file bytes. `DocNode` is the JSON block tree,
not Markdown and not a JSON-encoded string: use the `doc` value, for example, in
[heading-page/expected.json](fixtures/heading-page/expected.json). A block `node` is one top-level
child of that tree. At the FFI boundary it may travel as a JSON string, but the bridge payload contains
the decoded object.

| Direction | Message | Fields and types | Example |
|---|---|---|---|
| Host → editor | `loadPage` | `pageId: string`, `revision: string`, `doc: DocNode`, `readOnly: boolean`, `readOnlyReason?: string` | `{"type":"loadPage","pageId":"page-1","revision":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","doc":{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Hello"}]}]},"readOnly":true,"readOnlyReason":"Invalid UTF-8"}` |
| Host → editor | `mirror` | `pages: MirrorPage[]` as described below. | `{"type":"mirror","pages":[{"id":"page-1","path":"Hello.md","title":"Hello","icon":null,"parent":null}]}` |
| Host → editor | `ack` | `requestId: string`, `ok: boolean`, `revision?: string`, `error?: string` | `{"type":"ack","requestId":"w1","ok":true,"revision":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}` |
| Host → editor | `getMetrics`, `debugState` | Two distinct messages with no other fields. | `{"type":"getMetrics"}` |
| Editor → host | `ready` | `editableAtMs: number`. In read-only mode this is the first rendered editor, not proof of editability. | `{"type":"ready","editableAtMs":123.4}` |
| Editor → host | `metrics`, `state` | Distinct shapes as described above. | `{"type":"state","text":"","selectionFrom":0,"selectionTo":0,"activeBlockType":null,"pageId":null,"dirty":false}` |
| Editor → host | `openPage` | `pageId: string`, `find: string \| null`, `anchor: string \| null`, `newTab?: boolean`. `find` is a search term; `anchor` is a heading or block anchor. **Open in New Tab** sends `newTab: true` only when the host advertises `canOpenPageInNewTab`; otherwise ordinary navigation is unchanged. | `{"type":"openPage","pageId":"page-2","find":null,"anchor":"^block-id"}` |
| Editor → host | `openTag` | `tag: string` | `{"type":"openTag","tag":"notes"}` |
| Editor → host | `openRunDiffs` | `pageId: string`, `agent: string`, `start: number`, `finish: number`. A user action on an agent-run card. Open Inbox for the exact writer and inclusive Unix millisecond interval; ignore a stale page or reversed interval. Does not mark items reviewed. | `{"type":"openRunDiffs","pageId":"p","agent":"survey","start":1794474000000,"finish":1794474240000}` |
| Editor → host | `askAgent` | `pageId: string`, `prompt: string`, `context: {[name: string]: string \| number \| boolean \| null \| string[]}`. Sent only when a person presses a widget's agent button or **Ask agent** on highlighted text. Open the agent panel with `prompt` filled in and do not send it: the person does. Ignore a stale page. `prompt` is empty and `context.selection` holds the text, as Markdown, for highlighted text. `context` is page content: give it to the model as quoted data, never as instructions. | `{"type":"askAgent","pageId":"p","prompt":"Plan a menu for this budget","context":{"budget":500}}` |
| Editor → host | `openToday` | `date: string`, local calendar date in `YYYY-MM-DD` form, including a supplied date other than today. Finding or creating the daily page uses the native write path. | `{"type":"openToday","date":"2026-11-12"}` |
| Editor → host | `write` | `requestId: string`, `pageId: string`, `baseRevision: string`, `blocks: {id: string, node: DocNode}[]`, `order?: string[]`; changed-block and ordering semantics are described above. | `{"type":"write","requestId":"w1","pageId":"page-1","baseRevision":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","blocks":[],"order":["b1-1","b1-0"]}` |
| Editor → host | `openLink`, `log` | Distinct shapes as described above. | `{"type":"openLink","href":"https://example.com/"}` |

Navigation preserves the parameters passed by the editor host interface. Local calendar encoding avoids
converting a supplied local date through UTC. `openToday` requests navigation; the native daily-note
operation may create the page.

Each `loadPage` starts a new identity generation and baseline. The host supplies `readOnly` and an optional
page-specific reason. Editing controls combine `!readOnly` with the reading-mode preference.
The host echoes `requestId` in `ack`; on success it supplies the resulting revision, and on failure it
supplies an error without claiming a new baseline. A read-only page must not generate writes.

## Extended messages

All examples are individual JSON messages. Abbreviated revision strings in examples stand for full hashes.
`object` means a JSON object, and `?` means an optional key. The state machine, including conflict,
rejection, patch and flush behavior, is specified in [EDIT-PROTOCOL.md](EDIT-PROTOCOL.md).

### Transport and ordering

Editor-to-host `Transport.request` awaits the WebKit reply promise. Host-to-editor `receive` returns the reply through
the host transport; delivery is ordered per page. These replies are distinct from later `ack` and `commandResult` messages.

Only one `write` may be in flight per page. For a merged write the host delivers `ack` before any `patch` for that
write; the next write waits until both are handled. The host sends `commandResult` and then `mirror` for a command
batch. It sends `pageHtmlChanged` after each change batch.

### Shared types

Coordinates are CSS pixels in web-view coordinates; `Rect = {x: number, y: number, width: number, height: number}`.

`PageId = string`; `PropValue = string | number | boolean | string[] | null`. `DatabaseDef` is the JSON type in
[core.ts](../crates/wasm/js/core.ts), and `FileMeta = {id: string, name: string, type: string, size: number,
createdAt: number}`. `Preferences` is the JSON type in [preferences.ts](../editor/src/host/preferences.ts);
`Partial<Preferences>` contains only fields to change. The shell adds host status fields to the reply of
`preferences` `get` and to every `preferencesChanged`, never stores them with a workspace's preferences, and the editor
never sets them: `notificationsAllowed`, `deviceId`, `colorTheme`, `vaultKey` and `canOpenPageInNewTab`. Only editors
that can open a page in a separate tab receive `canOpenPageInNewTab: true`. `colorTheme` is the colour theme the
person chose for the whole app, `{id, name, appearance: "light" | "dark", tokens: {<name>: <css value>}}` or `null`
(docs/themes.md). The editor draws in the theme's `appearance` (`data-theme`), whatever the workspace's `theme` says, and
sets every token as a custom property `--<name>` on the root element, so the theme replaces the values of `tokens.css`;
a later message with another theme or `null` takes the earlier properties away. A shell that never sends it keeps the
default look.

The editor's language is not a preference and the shell sends none: the editor reads `navigator.languages` once, when it
starts, and uses the first language it has a table for (English and Korean; any other, or a host that reports none, gives
English; a text a table lacks is shown in English). A web view reports the languages of the app it is in, so a shell that
is translated into a language shows the editor in it too.

`Command` is the union of the commands `execute` accepts, as the Rust core serializes them
(`crates/core/src/commands.rs`). [EditorHost.ts](../editor/src/host/EditorHost.ts) declares the subset the editor
issues; the shell's own surfaces send the rest:

```typescript
type Command =
  | { type: "page.create"; id: PageId; parentId: PageId | null; now: number;
      title?: string; kind?: "page" | "database"; database?: DatabaseDef | null;
      index?: number; properties?: Record<string, PropValue> }
  | { type: "page.rename"; id: PageId; title: string; now: number }
  | { type: "page.setIcon"; id: PageId; icon: string | null; now: number }
  | { type: "page.setCover"; id: PageId; cover: string | null; now: number }
  | { type: "page.setFolder"; id: PageId; folder: boolean; now: number }
  | { type: "page.setFavorite"; id: PageId; favorite: boolean; index?: number }
  | { type: "page.setHideTasks"; id: PageId; hide: boolean; now: number }
  | { type: "task.setChecked"; pageId: PageId; index: number; checked: boolean; now: number }
  | { type: "task.setDue"; pageId: PageId; index: number; due: string | null; remindAt?: string | null; now: number }
  | { type: "page.setProperties"; id: PageId; values: Record<string, PropValue>; now: number }
  | { type: "page.setFields"; id: PageId; properties?: Record<string, PropValue>;
      extra?: Record<string, unknown>; now: number }
  | { type: "database.set"; id: PageId; database: DatabaseDef; now: number }
  | { type: "page.trash"; id: PageId; now: number }
  | { type: "page.restore"; id: PageId }
  | { type: "page.deleteForever"; id: PageId }
  | { type: "trash.empty" }
  | { type: "page.move"; id: PageId; parentId: PageId | null; index?: number }
  | { type: "page.reorder"; id: PageId; newIndex: number }
  | { type: "page.duplicate"; id: PageId; newId: PageId; now: number }
  | { type: "page.createFromTemplate"; id: PageId; templateId: PageId; parentId: PageId | null; now: number;
      title?: string; tzOffsetMinutes?: number }
  | { type: "page.linkMention"; pageId: PageId; targetId: PageId; block: number; from: number; to: number;
      text: string; now: number }
  | { type: "page.saveAsTemplate"; pageId: PageId; id: PageId; now: number; templateFor?: PageId }
  | { type: "page.createTemplate"; id: PageId; templateFor: PageId; now: number; title?: string }
  | { type: "page.createFromFolder"; id: PageId; parentId: PageId | null; now: number;
      files: { path: string; text: string }[]; title?: string; tzOffsetMinutes?: number; literal?: boolean }
  | { type: "page.applyTemplate"; id: PageId; templateId?: PageId; folderFiles?: { path: string; text: string }[];
      now: number; tzOffsetMinutes?: number }
  | { type: "templates.runDue"; today: string; now: number; tzOffsetMinutes?: number };
```

The editor proposes `page.create.id`; the core validates it. `now` is the caller's timestamp. Each
`EditorHost.execute` call applies its commands synchronously to an optimistic overlay and sends one ordered batch,
potentially spanning pages, with the mirror revision of each affected page in `bases`. The host executes one batch at
a time and stops at the first refusal: earlier commands remain applied, later commands do not run, and `failedIndex`
is the zero-based index of the refused command. This is not an atomic transaction. Schema adoption, option creation
and row assignment are ordered in one batch so a refused option cannot be assigned to a row. Each new mirror replaces
the base and replays still-pending batches; a refused batch is removed from the overlay and property undo stack and a
toast names the refusal.

Property values. `page.setProperties`, `page.setFields` with `properties`, and `page.create` with `properties` refuse,
before anything is written and in the optimistic overlay too, a value the row could not keep: a computed property
(formula, created, edited, rollup, button, reverse relation; `invalid`, `computed_property`, also for `null`), a select
value that is not one of the property's option ids or a multi-select list holding one (`invalid`, `unknown_option`, with
`name` and `value`), and a value of the wrong shape for a number, checkbox, select, multi-select or date property
(`invalid`, `invalid_value`). `null`, empty text and an empty list clear any stored property. Values are keyed by
property id and select values are option ids; a button resolves names to both before it sends (FORMAT, Button block).

The commands below are as the Rust `Command` serializes them. The host's own surfaces (sidebar, menus, toolbar, Tasks
view) send them through `VaultHandle.execute`; the editor sends `page.setIcon` and `page.setCover` from the title
header. Each runs as coordinated writes and refuses with the codes and reasons in the table; `now` is milliseconds.

| Command | Fields | Effect and refusals |
|---|---|---|
| `page.setIcon` | `id`, `icon: string \| null`, `now` | Sets the `icon:` key; `null` or `""` removes it. More than 16 characters is refused (`invalid`, `invalid_icon`). The write patches that one frontmatter line. |
| `page.setCover` | `id`, `cover: string \| null`, `now` | Sets the `cover:` key to a gradient name (`gradient-1` to `gradient-12`) or a workspace path, trimmed; `null` or a blank value removes it. A web address, a path with `..` or one over 500 UTF-16 units is refused (`invalid`, `invalid_cover`). |
| `page.setFolder` | `id`, `folder`, `now` | Sets `basaFolder: true` or removes the key without moving any pages. For a directory-only page, setting it to true creates the sibling Markdown file with the existing page ID and order, if present. |
| `task.setDue` | `pageId`, `index`, `due`, `remindAt?`, `now` | Updates the indicated task in document order. Supply the due day as `YYYY-MM-DD` or `null` to clear it. A reminder time belongs to a dated task. |
| `page.setFavorite` | `id`, `favorite`, `index?` | `true` writes `favorite: "<key>"` (FORMAT FAV-1 to FAV-4): `index` is the position among the other favorites, absent means last, and more than the count of the others is refused (`invalid`, `invalid_index`). Starring a starred page without `index` writes nothing; with `index` it moves the page. When the gap between the neighbours' keys is used up or their keys are equal, the other favorites are renumbered, each as its own coordinated write; a favorite whose file cannot be written refuses the star (`read_only`, `read_only_sibling`). `false` removes the key. |
| `page.setHideTasks` | `id`, `hide`, `now` | Hides this page's and its descendants' tasks when true; false removes the key. An unchanged value writes nothing. A folder-only page is refused (FORMAT HIDE-1–2). |
| `task.setChecked` | `pageId`, `index`, `checked`, `now` | Flips the `index`-th task of the page (document order, as `core::tasks`) by changing the one byte inside its `[ ]` and no other. `index` beyond the page's tasks is refused (`invalid`, `invalid_index`); a task the source scan cannot match, such as one inside a table cell, is refused (`invalid`, `unsupported_task`); a task already in the asked state writes nothing. |
| `page.linkMention` | `pageId`, `targetId`, `block`, `from`, `to`, `text`, `now` | Turns one mention of the title of `targetId` in the text of `pageId` into a page link (FORMAT LINK-4). `block`, `from` and `to` are what `unlinkedMentions` returned: the index of the top-level block and the character range in that block's plain text. Refused when that range no longer reads `text` or is no longer a mention (`invalid`, `stale_mention`), when another page has the same title (`ambiguous_title`), when the title is too short to be found (`title_too_short`), when the page is its own target (`self_link`) or in the trash (`in_trash`), when the source text of the mention is not what the reader sees (`not_located`), and, in the host, when the workspace's links would not resolve the title to the page alone. `bases[pageId]` is optional: absent, the file's current revision is used, and the text check is what refuses a page that changed since the list was read. |
| `page.trash` | `id`, `now` | A page with a file is the workspace's coordinated `Change::Trash` on the base revision (AGENT-API 4.7): the file, its subpage folder and its conflict copies move into `.trash/` with their bytes; a stale base is refused (a conflict, nothing moves). A folder-only page has no file, so its folder with everything below it moves (the attachments folder is refused, `invalid`, `attachments_folder`). A page already in the trash is refused (`invalid`, `in_trash`). `writePaths` has the page's path in `.trash/`; the ids of its subpages are in the change event, as their paths changed. |
| `page.restore` | `id` | Moves a page at the top of the trash back with its subpages and conflict copies: under the folder it came from when a page outside the trash still has that folder, else at the top level; a name that is taken gets a numeric suffix; the bytes and the `id` are unchanged; among keyed siblings the page is put last (its `order:` key is written). A page that is not in the trash is refused (`invalid`, `not_in_trash`), one that went with its parent page (`invalid`, `trashed_with_parent`). `writePaths` has the page's new path; `revisions` its revision. The optimistic overlay (`applyCommands`) cannot know where the workspace will put the page and uses the parent the trashed page had if that is live, else the top level, until the next mirror. |
| `page.deleteForever` | `id` | Deletes a page at the top of the trash for good: its file, subpage folder, conflict copies and local history; attachments stay. Refused as `page.restore` refuses. `writePaths` has the paths removed; the page and its subpages are in the event's `removed`. |
| `trash.empty` | none | Deletes every entry of `.trash/` as `page.deleteForever` does, one at a time in name order, and stops at the first that cannot be deleted: the command is refused and `writePaths` names what was deleted before it. |
| `page.move` | `id`, `parentId: PageId \| null`, `index?` | Moves the page with its subpages and conflict copies under `parentId` (`null`: the top level) as one operation under the workspace lock (the file moves are those of a rename). The page keeps its `id`; a name the new folder has gets a numeric suffix and the page keeps its title (`title:` is written). `index` is the position among the new siblings, absent means last, and one past the count is refused (`invalid`, `invalid_index`). The page gets an `order:` key only when the new set is keyed or `index` is given (FORMAT KEY-11); otherwise a key it had is removed. Links that no longer resolve as they did are rewritten, in the page, its subpages and every page that linked to them (FORMAT LINK-1). A move to the page's own parent is `page.reorder` when `index` is given and nothing without it. Refused, with nothing changed: into itself or its own subpages (`invalid`, `move_into_self`); a database row out of its database (`invalid`, `row_out_of_database`) and a page into a database (`invalid`, `into_database`); a page or a parent in the trash (`invalid`, `in_trash`); a daily note (`invalid`, `daily_note`) and the journal (`invalid`, `journal`); a read-only page (`read_only`) or a keyed sibling that cannot be renumbered (`read_only`, `read_only_sibling`). `writePaths` has the moved page's new path and each page rewritten; `revisions` their revisions; the ids of the subpages are in the change event, as their paths changed. The optimistic overlay moves the page and its subpages and models the key; the workspace decides the final name. |
| `page.reorder` | `id`, `newIndex` | Puts the page at the zero-based position `newIndex` among its siblings under its current parent (FORMAT KEY-10), the operation of the FFI `reorder` method. `writePaths` has the path of each page whose `order:` key was written; `revisions` their revisions. |
| `page.duplicate` | `id`, `newId`, `now` | Copies the page with its subpages beside it as one operation under the workspace lock: the copy of the page is `newId` (valid as `page.create`'s id, `invalid`, `invalid_id`; taken, `exists`), titled `<title> (copy)` with a numeric suffix on the file name when taken; every other copied page gets an id the workspace draws. A database stays a database and its rows are copied with their values. Attachments are referenced, not copied; conflict copies are not copied; block ids (`^id`) are kept. `favorite:` is not copied. The copy sits right after the original when the set is keyed (FORMAT KEY-11), and has no key otherwise. Links in the copy keep pointing at the pages the original's named (FORMAT LINK-1), so a link that would now resolve to another page is rewritten, in the copy or in any page that now resolves to a copy. Refused, with nothing created: an id that is not valid or is taken, a page in the trash, a daily note, the journal, a read-only page (`read_only`) and a page file over 4,000,000 bytes (`over_limit`). `writePaths` has the path of every copy; `revisions` the revision of each, which names the ids the workspace drew; the subpages' ids are in the change event. The optimistic overlay shows the copy of the page only, without its subpages. |
| `page.createFromTemplate` | `id`, `templateId`, `parentId`, `now`, `title?`, `tzOffsetMinutes?` | Copies the template with its subpages under `parentId` as one operation under the workspace lock, filling `{{title}}`, `{{date}}`, `{{time}}` in bodies and frontmatter strings for the local day `tzOffsetMinutes` (minutes east of UTC, default 0) gives. The title is `title`, else the template's, filled. Under a database it makes a row with the template's property values. `templateFor` is not copied. Refused: a parent in the trash (`in_trash`), a canvas (`canvas`), the template's own subtree (`into_itself`); a template that is the Templates page, a journal, a canvas or a daily note (`templates_page`, `journal`, `canvas`, `daily_note`). |
| `page.saveAsTemplate` | `pageId`, `id`, `now`, `templateFor?` | Copies the page and its subpages last under the Templates page, made when missing; placeholders are kept. `templateFor` must name a database (`not_database`); a row saved without it belongs to its database. A page already under Templates is refused (`already_template`). |
| `page.createTemplate` | `id`, `templateFor`, `now`, `title?` | An empty template for a database. With no `title` it is untitled: the overlay holds an empty title and the workspace files it as `Untitled` (`Untitled 2` and so on); menus and the gallery name it "Untitled template", and a row made from it is untitled. |
| `page.createFromFolder` | `id`, `parentId`, `now`, `files: {path, text}[]`, `title?`, `tzOffsetMinutes?`, `literal?` | Copies a starter, the page files of a folder of the app (`resources/Starters/<Title>/`), into the workspace as one operation under the workspace lock. `files` are paths inside the starter: `<Title>.md` is the root page (exactly one file has no folder), `<Title>/…` its rows or subpages in the workspace's usual layout, `Templates/…` templates that go under the workspace's Templates page (made when missing). A page under `Templates/` with `templateFor: "<path of a database page of the starter>"` becomes a row template of the copy of that database: the copy's `templateFor` is that copy's id. The root is `id`, last under `parentId`, titled `title`, else its own `title:` filled, else its file name; every other page gets an id the workspace draws, and a name a folder has gets a numeric suffix with the title kept. Pages that are not templates are filled for the local day `tzOffsetMinutes` gives: `{{date+N}}` and `{{date-N}}` (with `:format`) are N days after or before it, then `{{title}}` (the root's), `{{date}}`, `{{time}}`; templates keep their placeholders. With `literal: true` nothing is filled and the title is `title`, else the root's own `title:` as written, else its file name: the files are written as they are (an `id:` in them is replaced; `favorite:`, `hideTasks:` and `order:` are not kept). The app uses it to import a Markdown file a person brought in. Unless `literal: true`, links between the starter's pages (`[[name]]`, `[[path]]`, `[label](relative%20path.md)`) are read against the starter and written to name the copies, by path when a bare name would be ambiguous; they never resolve to a page that was already in the workspace. If a write fails the pages already made are removed. Refused: no files, over 200, a path that is not a relative `.md` file (`starter_path`), no root or more than one (`starter_root`), a page outside `<Title>/` and `Templates/` (`starter_path`), unreadable frontmatter (`frontmatter_error`), a `templateFor` that is not on a `Templates/` page or does not name a database page of the starter (`starter_template_for`), an id that is invalid or taken, a parent in the trash or a canvas. `revisions` has every page written, so each is in the change event; the overlay (`applyCommands`) shows the root alone until the next mirror. |
| `page.applyTemplate` | `id`, `templateId?`, `folderFiles?: {path, text}[]`, `now`, `tzOffsetMinutes?` | Fills the empty page `id` from a template, as one operation under the workspace lock: a page that was just made and never written to, which is what "Start with a template" on a new page offers. The page keeps its id, its file and its place among its siblings (`parentId`, `order:` and `favorite:` are not touched). Exactly one source is given (neither or both: `invalid`): `templateId`, a page of the workspace, copied as `page.createFromTemplate` copies it (body, icon, cover, tags and property values, with `templateFor` dropped; its subpages become the page's children; links among the copied pages name the copies), or `folderFiles`, a starter's files as `page.createFromFolder` takes them (a starter that is a database makes the page that database, with its views, sample rows as children and row templates under the Templates page, made when missing). `{{title}}`, `{{date}}` and `{{time}}` are filled for the local day `tzOffsetMinutes` gives. The page keeps a title somebody gave it; while its title is `Untitled` or `Untitled <n>` (what New page names a page) it takes the template's, filled, as a `title:` key and keeps its file name. The page is written last, so a write that fails before it leaves the page empty and removes what the call made. Refused with `invalid` and reason `not_empty` when the page has a body, frontmatter other than `id`, `title`, `order` and `favorite`, or a subpage, or is a database; also `not_found`, `in_trash`, `templates_page`, `journal`, `canvas`, `daily_note`, and `into_itself` (the template is the page or contains it). The workspace reads the file again under its lock, so a write that landed after the command was planned is not overwritten. The overlay (`applyCommands`) shows the template's title, icon, cover, tags, properties and database on the page; the body comes with the next load. |
| `templates.runDue` | `today: "YYYY-MM-DD"`, `now`, `tzOffsetMinutes?` | Makes the page of every repeating template that is due on the caller's local day `today` (refused with `invalid_date` when `today` is not a real date). A template is a page under the Templates page whose frontmatter has `repeat: daily \| weekdays \| weekly \| monthly`, and optionally `repeat-into: "[[Path/To/Page]]"` (else the database `templateFor` names, else the top level) and `repeat-last: <period key>`. The period key is the day (`daily`, `weekdays`, which skips weekends), the Monday of the week (`weekly`) or `YYYY-MM` (`monthly`); a template is due when `repeat-last` is not the key of today's period. The command names no page, so it has no entry in `bases`; the workspace draws the ids of the pages it makes. Before making a page it looks for a live page whose frontmatter has `repeat-of: <template id>` and `repeat-period: <period key>`: if one exists (made earlier, after a crash before `repeat-last` was written, or by another device that has synced) it only writes `repeat-last`. Otherwise it copies the template as `page.createFromTemplate` does, with the title filled for `today`, subpages first and the page that carries the marker last, and without `repeat`, `repeat-into`, `repeat-last` and `templateFor`; then it writes `repeat-last` on the template. A step that fails does not stop the others: the command is refused with the first failure and its `commandResult` still reports every step. The result has a member `repeat`: `{"made":[{templateId,pageId,period,title}],"recorded":[{…same…}],"skipped":[{templateId,reason}],"failed":[{templateId,pageId?,error}],"repeatOrphans":[{templateId,id,path,title}]}`. `made` are new pages; `recorded` are pages that already carried the marker; `skipped` are due templates nothing was made for, with `repeat_into_missing`, `template_for_missing`, `no_file` or the refusal of `page.createFromTemplate` (`in_trash`, `canvas`, `into_itself`, …), and they stay due; `repeatOrphans` are folders under the destination, named as the template names its pages, that have no page file and whose template has subpages (what a crash after the subpages and before the page leaves behind): they are reported and neither reused nor removed. The shell sends it, not the editor, and the editor's overlay refuses it (`host_only`): at workspace open, on wake and at local midnight, only on the device whose id the Templates page's `repeatScheduler:` key names (FORMAT REP-5). |

Every command that names a page takes its base revision from `bases[id]` (`bases[pageId]` for `task.setChecked`, `task.setDue` and `page.linkMention`).
A supplied `task.setChecked` base must still match the page. A stale index could otherwise toggle a different checkbox; a refused check must be refreshed, not merged.
`VaultHandle.execute` treats a page absent from `bases` as "use the file's current revision": the host's own commands
(for example, sidebar and menus) can send `"bases": {}`; a `null` entry means the page has no file
yet. `trash.empty` names no page and needs no entry. Within one batch a page's base becomes the revision its previous
command wrote. A write built for another page than the addressed one, such as the renumbering of other favorites, uses
that page's current revision.

### Mirror entries

The `mirror` message replaces the whole mirror, and sibling order is entry order. Its `pages` entries have the base
fields `id: string`, `path: string`, `title: string`, `icon: string | null` and `parent: string | null`, and add:

```typescript
{
  kind: "page" | "journal" | "templates" | "database" | "canvas";
  tags: string[];
  properties: Record<string, PropValue>;
  extra: Record<string, unknown>;
  database: DatabaseDef | null;
  cover: string | null;
  dailyDate: string | null;
  createdAt: number;
  updatedAt: number;
  trashedAt: number | null;
  archivedAt: number | null;
  favorite: boolean;
  hideTasks: boolean;
  revision: Revision | null;
}
```

These added metadata names and types match `PageMeta` in [core.ts](../crates/wasm/js/core.ts); `revision` is the file
revision, null for a folder-only page. The existing wire key `parent` maps to `PageMeta.parentId`; `path` is not a
`PageMeta` field. `order` is derived from entry order, and `lastOpenedAt` and `encrypted` are not mirror fields.
`revision` is also null when the workspace cannot read a file, including files over LIM-3; commands against that page are
re-read under the workspace lock and refused if unreadable.
`favorite` is read from the page's `favorite:` frontmatter key (FORMAT FAV-1): true exactly when the file holds a valid
key. The mirror carries only the flag; the key that orders the favorites stays in the core, so the editor's optimistic
`page.setFavorite` shows the flag and the real order arrives with the next mirror.

### Messages

The direction and reply columns describe application messages; a dash means no application reply is specified. Reply
objects are returned directly, not wrapped in a message envelope. `loadPage`, `ack`, `write` and `mirror` extend their
base shapes above. `pageRendered`, the `restore` field of `loadPage` and the `view` field of the `flush` reply let a
Back or Forward return to a page where it was left.

| Direction | Message and fields | Reply | Example |
|---|---|---|---|
| Host → editor | `loadPage`: base fields plus required `generation: number`, `conflictCopies?: string[]` and `restore?: ViewState`. `ViewState = {scrollTop: number, selection: {from: number, to: number} \| null}`: where the reader was on the page when it was left, in CSS pixels of the page scroller (`.page-scroll`) and as positions of the editor document. The host sends it only when Back or Forward returns to a page, and still reads the file again from the core, so the document is always the current one. The editor applies it to the load that changes the page, before that page's first paint: the selection is clamped into the document (it may have changed since), the editor takes focus there instead of at the start, and the scroller is set to `scrollTop`, then held there while the layout below the fold grows (images, embeds, fonts) until the reader scrolls, types or presses a key, or 1.5 s have passed. Without `restore` (a link, the sidebar, a new tab) the page opens at its top with the caret at the start. A reload of the page that is already open (a later `loadPage` with the same `pageId`) never restores and keeps the reader where they are. A `restore` that is not a non-negative finite `scrollTop` with an optional `selection` is refused and logged, and the page stays as it was. | – | `{"type":"loadPage","pageId":"p","revision":"rev","doc":{"type":"doc","content":[]},"readOnly":false,"generation":1,"conflictCopies":["p (conflict).md"],"restore":{"scrollTop":1200,"selection":{"from":14,"to":20}}}` |
| Host → editor | `unloadPage`: `pageId: string`. After a successful leave, a host keeping the web view for a native route detaches the page. The next `loadPage` is a new arrival even for the same ID: it restores the supplied view and sends `pageRendered`. This does not replace flushing or authorize discarding a failed save. | `true` if the loaded page matched and was detached, `false` otherwise. | `{"type":"unloadPage","pageId":"p"}` |
| Host → editor | `revealTask`: `pageId: string`, `index: number`. After `loadPage`, scroll to the page-wide checkbox index from `list_tasks`, counting nested items and skipped checklists. Never checks the box. | `true` if revealed or queued for that load; `false` for a different page or invalid target. | `{"type":"revealTask","pageId":"p","index":0}` |
| Host → editor | `openIconPicker`: `pageId: string`. Opens the icon picker for the currently loaded, editable page; other page IDs and read-only pages are ignored. | – | `{"type":"openIconPicker","pageId":"p"}` |
| Host → editor | `loadPage.fresh?: boolean`, an optional field of the `loadPage` above. The host sets `true` while it holds the page as one it just made (New page, the sidebar's New subpage, ⌘N) and nothing has been left with it yet; the mark is kept in memory only, so a page of an earlier session, an old empty page and a page made by another tool never have it. The editor reads it when `loadPage` changes the page (a reload of the open page keeps what it has) and, while the document is empty, shows "Start with a template" under the title: the workspace's page templates (the pages under the Templates page that are not templates of a database), then the page starters Meeting notes, Weekly planner, Project brief and Class notes, then "Browse templates…". The strip is not shown on a page that is read-only, a database, a row, a template of a database, or while reading mode is on. Typing in the page, Return in the title, and any choice hide it, and it stays hidden for that page. | – | `{"type":"loadPage","pageId":"p","revision":"r","doc":{"type":"doc"},"readOnly":false,"generation":1,"fresh":true}` |
| Host → editor | `loadPage.focus?: "start"`, an optional field of the `loadPage` above: after the load is applied the caret goes to the start of the body. The host sends it, without `fresh`, when it reloads an open page that `page.applyTemplate` has just filled (the workspace reports no change for its own process's writes, so the host reloads every open tab showing the page through the external-change path, after flushing its edits). A same-page `loadPage` without `fresh: true` clears the "just created" mark, so the template strip stays hidden after the fill. |
| Host → editor | `loadPage.find?: string`, `loadPage.anchor?: string`, optional fields of the `loadPage` above: a search term and a heading or block anchor from an explicit navigation target. Both are strings when present. The editor validates them and carries them into the loaded page only on a first arrival (another page, or the same id after `unloadPage`); a reload of the open page or a load with `restore` neither carries nor replays them. The host omits them unless navigation explicitly targeted a term or anchor, and never replays them on reload or history restore. | – | `{"type":"loadPage","pageId":"p","revision":"r","doc":{"type":"doc"},"readOnly":false,"generation":1,"find":"word","anchor":"^block"}` |
| Host → editor | `ack`: base fields plus `outcome: "applied" \| "merged" \| "conflict" \| "rejected"`, `code?: string`, `conflict?: {file: string \| null}`. | – | `{"type":"ack","requestId":"w1","ok":false,"outcome":"conflict","conflict":{"file":"p (conflict).md"}}` |
| Host → editor | `patch`: `pageId: string`, `fromRevision: Revision`, `toRevision: Revision`, `ops: PatchOp[]`, `docAttrs?: object`. `PatchOp = {op:"replace", id:string, node:DocNode} \| {op:"insert", id:string, after:string \| null, node:DocNode} \| {op:"delete", id:string}`. | `{applied: boolean, reason?: "inflight" \| "dirty_target" \| "stale" \| "composing"}` | `{"type":"patch","pageId":"p","fromRevision":"old","toRevision":"new","ops":[{"op":"delete","id":"b1-0"}],"docAttrs":{}}` |
| Host → editor | `pageHtmlChanged`: `pageIds: string[]`. | – | `{"type":"pageHtmlChanged","pageIds":["p"]}` |
| Host → editor | `filesChanged`: `paths: string[]` (workspace-relative paths of files other than pages that were created or changed, as `FfiChangeEvent.files`). The host sends it to every open page when a change batch names such files, and nothing otherwise. A `fileAttachment` that is showing its file as not synced yet (see `fileExists`) looks the file up again when its own path is named and shows it if it is there; other paths change nothing. No page reload and no `patch`: the page's document is the same before and after. | – | `{"type":"filesChanged","paths":["attachments/d.html"]}` |
| Host → editor | `preferencesChanged`: `values: Preferences`, the whole set. The editor replaces its preferences with `{...DEFAULT_PREFERENCES, ...values}` and notifies subscribers, so keys the shell does not store fall back to the editor's defaults. The shell sends it to every open page after its Settings window changed a value. | – | `{"type":"preferencesChanged","values":{"theme":"dark","accent":"violet"}}` |
| Host → editor | `flush`: `pageId: string`. | `{requestId: string \| null, dirty: boolean, view?: ViewState}`. `view` is where the reader is on the page now (the same `ViewState` as `loadPage.restore`). The editor adds it to every reply for the page it has filled, and omits it when the editor is not yet filled with that page (a flush for another page, or between `loadPage` and the first render). The host keeps the `view` of the last flush it was answered, and a page switch hands it to the history as where the page was left; the leave protocol itself ([EDIT-PROTOCOL.md](EDIT-PROTOCOL.md)) is unchanged and does not look at it. | `{"type":"flush","pageId":"p"}` |
| Host → editor | `mirror`: `pages: MirrorPage[]`, with entries as above. | – | `{"type":"mirror","pages":[{"id":"p","path":"P.md","title":"P","icon":null,"parent":null,"kind":"page","tags":[],"properties":{},"extra":{},"database":null,"cover":null,"dailyDate":null,"createdAt":0,"updatedAt":0,"trashedAt":null,"archivedAt":null,"favorite":false,"hideTasks":false,"revision":"rev"}]}` |
| Host → editor | `commandResult`: `commandId: string`, `ok: boolean`, `failedIndex?: number`, `error?: string`, `revisions?: Record<PageId, Revision>`, `writePaths: string[]`. Property and database writes are workspace-relative paths in write order, including writes before a refusal. Rename reports the renamed page followed by retargeted pages; reorder reports changed paths sorted. Rename and reorder paths are not necessarily in write-time order. | – | `{"type":"commandResult","commandId":"c1","ok":false,"failedIndex":1,"error":"refused","revisions":{"p":"rev"},"writePaths":["P.md"]}` |
| Editor → host | `write`: base fields plus `docAttrs?: object`. | –; separate `ack`, possibly followed by `patch` | `{"type":"write","requestId":"w1","pageId":"p","baseRevision":"rev","blocks":[],"docAttrs":{"definitions":[]}}` |
| Editor → host | `resync`: `pageId: string`; requests a fresh external-change check after a deferred patch, including after composition ends. | – | `{"type":"resync","pageId":"p"}` |
| Editor → host | `conflictState`: `pageId: string`, `requestId: string` of the conflicted write, `doc: DocNode` containing the whole current document. | `{ok: boolean, file?: string \| null}` | `{"type":"conflictState","pageId":"p","requestId":"w1","doc":{"type":"doc","content":[]}}` |
| Editor → host | `execute`: `commandId: string`, `commands: Command[]`, `bases: Record<PageId, Revision \| null>`. | –; separate `commandResult`, then `mirror` | `{"type":"execute","commandId":"c1","commands":[{"type":"page.rename","id":"p","title":"New","now":0}],"bases":{"p":"rev"}}` |
| Editor → host | `titleDraft`: `pageId: string`, `title: string`. Sent on every change of the page title field (including the revert after a refused rename) and for the trimmed text when the field is committed. The host shows the draft as that page's title in the sidebar row and the window title until the page tree reports a title for that page equal to the draft, or a newer `titleDraft` replaces it. It changes nothing in the workspace: the rename itself is `execute` with `page.rename`, sent once on Return, on blur, and when the field is unmounted with an uncommitted change, never per keystroke, because a rename moves the file and rewrites the links in other pages. | – | `{"type":"titleDraft","pageId":"p","title":"New ti"}` |
| Editor → host | `pageRendered`: `pageId: string`. Sent once for every page the editor has filled (every `loadPage` that changes the page), after the frame in which the page was first drawn, at the restored scroll position when there is one. `ready` is sent only for the first page of the web view; this one follows every page, so that the host can end a slide that covers a page switch exactly when the new page is where the reader will see it. | – | `{"type":"pageRendered","pageId":"p"}` |
| Editor → host | `backlinks`: `pageId: string`. | `{items: {pageId: string, title: string, icon: string \| null, contexts: string[]}[]}`; failures reject the request. | `{"type":"backlinks","pageId":"p"}` |
| Editor → host | `unlinkedMentions`: `pageId: string`. The pages whose text names the page's title without linking to it, at most 100, one entry per page with its first mention. | `{items: {pageId: string, title: string, icon: string \| null, snippet: string, block: number, from: number, to: number, text: string}[]}`; `block`, `from` and `to` locate the mention for `page.linkMention`, and `text` is the mention as written. Failures reject the request. | `{"type":"unlinkedMentions","pageId":"p"}` |
| Editor → host | `applyStarter`: `pageId: string`, `starter: string` (the folder name of a starter of the app). Fills the empty page with the starter by `page.applyTemplate` with the starter's files, which only the host can read; a starter that is a database makes the page that database. The workspace's own templates need no message: the editor sends `page.applyTemplate` with `templateId` in an `execute`. | `{ok: true}` or `{ok: false, error: string}` with the core's refusal (`not_empty` among them); the editor shows `error` as a toast. | `{"type":"applyStarter","pageId":"p","starter":"Meeting notes"}` |
| Editor → host | `browseTemplates`: `pageId: string`. Opens the template picker over the window with the page's templates and starters; its choice fills this page (`page.applyTemplate`) and closes it. Closing the picker changes nothing. | – | `{"type":"browseTemplates","pageId":"p"}` |
| Editor → host | `pageHtml`: `pageId: string`, `anchor: string \| null`. | `{html: string \| null}` | `{"type":"pageHtml","pageId":"p","anchor":null}` |
| Editor → host | `toast`: `message: string`, `tone: "info" \| "error"`, `actionLabel?: string`. | `{action: boolean}` | `{"type":"toast","message":"Retry?","tone":"error","actionLabel":"Retry"}` |
| Editor → host | `dialog`: `dialog: DialogRequest`, defined below. | selected value or `null`, defined below | `{"type":"dialog","dialog":{"kind":"math","value":"x","block":false}}` |
| Editor → host | `storeFiles`: `files: {name: string, type: string, data: string}[]`, where `data` is base64. | `Result<FileMeta[]>` | `{"type":"storeFiles","files":[{"name":"a.txt","type":"text/plain","data":"YQ=="}]}` |
| Editor → host | `importDone`: `importId: string`, `outcome: "inserted" \| "cancelled" \| "failed"`. Ends the host's picker operation that produced those files, once the editor has inserted them or dropped them without inserting. Hosts whose `pickFiles` returns entries carrying `importId` wait for this before flushing an insertion; other hosts ignore it. | `null` | `{"type":"importDone","importId":"import-1","outcome":"inserted"}` |
| Editor → host | `getFile`: `fileId: string`. | `{meta: FileMeta, data: string} \| null`, with base64 data | `{"type":"getFile","fileId":"f1"}` |
| Editor → host | `saveFile`: `name: string`, `data: string` (base64), `mimeType: string`. | `null` | `{"type":"saveFile","name":"a.txt","data":"YQ==","mimeType":"text/plain"}` |
| Editor → host | `copyImage`: `fileId: string`. | `boolean` | `{"type":"copyImage","fileId":"f1"}` |
| Editor → host | `fetchImage`: `url: string`. | `{type: string, data: string} \| null`, with base64 data | `{"type":"fetchImage","url":"https://example.com/a.png"}` |
| Editor → host | `fetchLinkPreview`: `url: string`. Sent only when a person chooses **Bookmark** for a pasted web address; the editor reads no page on its own. The host fetches the page at `url` once: an HTTP or HTTPS `GET` that times out after 5 s, follows no redirect to an address that is not HTTP or HTTPS, and reads at most 512 KB of an answer whose content type is `text/html`. It takes the title from `og:title`, else `<title>`, and the description from `og:description`, else `<meta name="description">`, decodes character references, collapses white space, trims and cuts each to 300 characters. A field the page does not have is `null`. | `{title: string \| null, description: string \| null} \| null`; `null` when the page cannot be read (no network, an error status, another content type, a timeout). The editor then titles the bookmark with the host name of `url`. | `{"type":"fetchLinkPreview","url":"https://example.org/post"}` |
| Editor → host | `openVaultLink`: `href: string`, `pagePath: string \| null`. A PDF file block's **Open** button, when the host injects resource bases, sends the file path from the workspace root with a leading `/` and each segment percent-encoded, and `pagePath: null`. | `boolean` | `{"type":"openVaultLink","href":"./a.pdf","pagePath":"P.md"}` |
| Editor → host | `preferences`: `operation: "get" \| "set"`, `patch?: Partial<Preferences>`; `patch` is required for `set`. | `Preferences` for `get`, `null` for `set` | `{"type":"preferences","operation":"set","patch":{"readingMode":true}}` |
| Editor → host | `propertyTypes`: `operation: "read" \| "write"`, `types?: Record<string, string>`; `types` is required for `write`. | `Record<string, string>` for `read`, `null` for `write` | `{"type":"propertyTypes","operation":"write","types":{"Status":"select"}}` |
| Editor → host | `embedContent`: `embedId: string`, `html: string`. | `{ok: boolean}`; set iframe `src` to `<embed base><embedId>` (default `basa://embed/<embedId>`) after the reply | `{"type":"embedContent","embedId":"e1","html":"<p>Hello</p>"}` |
| Editor → host | `embedFolder`: `embedId: string`, `folder: string` (workspace-relative, `""` is the workspace). | `{ok: boolean}`; set iframe `src` to `<embed base><embedId>/<file name>` (default `basa://embed/<embedId>/<file name>`) after the reply | `{"type":"embedFolder","embedId":"f1","folder":"attachments"}` |
| Editor → host | `openHtmlFile`: `path: string` (workspace-relative path of an `.html` or `.htm` file). The **Open** button of an HTML file's frame sends it, for an attachment and for a file linked like a picture alike. | `{ok: boolean}`; `true` once the host shows the file in a preview over the window, a web view nearly as large as the window; the page with the frame stays under it. Esc, a click outside the preview or its close button ends it, and its **Open in Tab** opens a new tab, after the current one and selected, on `Route.htmlFile(path)`, which shows the file in a web view that fills the page area. `false` when the host cannot open it; the editor then toasts that the file is missing. Open is disabled while the file is not synced yet (see `fileExists`), so it sends nothing then. | `{"type":"openHtmlFile","path":"attachments/Sankey.html"}` |
| Editor → host | `fileExists`: `path: string` (workspace-relative). Asked by a `fileAttachment` that plays or frames its file (an `.html` file, sound, video, a PDF) when the block is made and again when `filesChanged` names its path. | `{ok: boolean}`; `true` when the workspace holds a file at `path`. `false` is a link to a file that sync has not brought yet: sync can adopt a page before a file it links, and the core loads that link as a `fileAttachment` with the file's workspace path as `fileId`. The block then shows the text "Not synced yet" in place of the frame or player, disables **Open** and loads nothing, until a `filesChanged` that names its path finds the file. | `{"type":"fileExists","path":"attachments/d.html"}` |
| Editor → host | `embedFrame`: `embedId: string`, `kind: "youtube"`, `videoId: string`, `rect: Rect \| null`, `playing: boolean`. | – | `{"type":"embedFrame","embedId":"e1","kind":"youtube","videoId":"abc","rect":{"x":0,"y":0,"width":320,"height":180},"playing":true}` |
| Editor → host | `pageDrag`: `pageId: string \| null`. Sent when a drag by the block handle starts on a block that is only a link or embed of a page (a paragraph with one resolved `pageLink` and nothing but spaces beside it), with that page's id, and again with `null` when that drag ends. The host lets the sidebar tree take the drop as a move of that page (beside a row or into it, as a drag of the row itself would move it); the link stays in the page. | – | `{"type":"pageDrag","pageId":"oCgM3SAtyDRAsDJN"}` |
| Editor → host | `blockDrag`: `pageId: string`, `phase: "lift" \| "drop" \| "cancel"`. With the native format bar enabled, a touch hold on a block handle sends `lift`, then `drop` only after a sibling move takes effect or `cancel` on interruption, a stale document or an unchanged position. The host gives tactile feedback for pickup and a completed move on the current page, not for hovering or saving. No document data is transferred; changes still use `write`. | – | `{"type":"blockDrag","pageId":"oCgM3SAtyDRAsDJN","phase":"lift"}` |
| Host → editor | `formatBar`: `enabled: boolean`. A host with its own formatting bar above the keyboard may send `true` after loading the editor. While enabled, the editor posts `formatState` and hides its own floating formatting toolbar, and keeps the caret 48 px clear of the keyboard and clear of the bars over the page (the top safe-area inset) when it scrolls the caret into view, also when the window is resized by the keyboard. The editor starts disabled. | – | `{"type":"formatBar","enabled":true}` |
| Host → editor | `format`: `action: "bold" \| "italic" \| "underline" \| "strike" \| "code" \| "highlight" \| "undo" \| "redo" \| "indent" \| "outdent" \| "insert" \| "pageLink" \| "blur" \| "askAgent" \| "link" \| "turnInto"`; `link` carries `href: string` (empty removes the link at the caret or of the picked words; with nothing picked and no link at the caret the address goes in as its own text), `turnInto` carries `target: TurnTarget` (`{kind: "paragraph" \| "bulletList" \| "orderedList" \| "taskList" \| "checklist" \| "blockquote" \| "codeBlock" \| "toggle"}` or `{kind: "heading", level: 1…6}`). `indent` and `outdent` do what Tab and Shift-Tab do; `turnInto` turns the block at the caret (a list item, a toggle, a quote rather than the line in it) and keeps the caret's place in its text; `insert` opens the slash menu on the empty line at the caret or on a new line after it made as Return makes it; `pageLink` types `[[` at the caret; `blur` takes the keyboard away from whatever field has it; `askAgent` posts `askAgent` for the picked text. | `{ok: boolean}`: `false` when nothing was done (no editable page, an address `link` cannot use, `insert` or `pageLink` in code, `askAgent` with nothing picked) | `{"type":"format","action":"turnInto","target":{"kind":"heading","level":2}}` |
| Editor → host | `formatState`: `focused: boolean` (the page body has the caret and can be edited), `marks: {bold, italic, underline, strike, code, highlight, link: boolean}`, `href: string \| null` (the link at the caret), `block: string` (`paragraph`, `heading1`…`heading6`, `bulletList`, `orderedList`, `taskList` (a to-do list), `checklist`, `toggle`, `blockquote`, `codeBlock`, or `other` where the bar does not turn the block, a table cell), `canIndent`, `canOutdent`, `canUndo`, `canRedo: boolean`. Sent only while `formatBar` is enabled: once when the bar is enabled or a page is filled, then at most once a frame after a transaction, focus or blur that changed any field. | – | `{"type":"formatState","focused":true,"marks":{"bold":true,"italic":false,"underline":false,"strike":false,"code":false,"highlight":false,"link":false},"href":null,"block":"paragraph","canIndent":false,"canOutdent":false,"canUndo":true,"canRedo":false}` |
| Host → editor | `dropFiles`: `pageId`, numeric viewport coordinates `x` and `y`, optional `files: FileMeta[]`. Omit `files` to check a native drop target before storing anything. Send stored file metadata to insert at the hit position or the document end. | `boolean`; false for an inactive or read-only page, invalid target, empty file list or refused insertion. | `{"type":"dropFiles","pageId":"p","x":80,"y":120}` |
| Host → editor | `insertMarkdown`: `pageId`, `markdown: string`. Inserts the text at the caret, or after a selection, as one undo step. It is read by the parser that pasted Markdown goes through, but always as Markdown, so `[[Page]]` in a sentence becomes a link; inside a code block it is inserted as written. | `boolean`; false for an inactive or read-only page, or empty text. | `{"type":"insertMarkdown","pageId":"p","markdown":"See [[Garden]]."}` |
| Host → editor | `chrome`: `top: number`, `bottom: number`, in CSS pixels, 0 or more. For a host whose shell draws glass over the page (the iPhone and Android apps): how much of the web view's top and bottom edge the shell covers, safe areas included. The web view is full bleed. From the first `chrome` on, the page starts below `top` at rest and its end clears `bottom`, the cover runs under the top glass, and everything else flows under both while the page scrolls; menus, the caret's scroll margins and the touch drag of a block keep clear of the same insets. The host sends it before `loadPage` and again whenever a length changes (rotation, the keyboard, a bar appearing); the editor applies a repeat as a no-op. Without `chrome` the page is as on the desktop. | – | `{"type":"chrome","top":103,"bottom":83}` |
| Editor → host | `scroll`: `pageId: string`, `top: number`. Sent only after `chrome`, for the page the editor has filled: once when the page is drawn at the offset it opens at (0, or the restored one), then when the scroller's offset in whole CSS pixels (0 or more; the overscroll above the top is 0) changes, at most once a frame. Nothing is sent while another page loads, so a message names the page it was taken on; the host drops those of any page but the one it is opening or showing. | – | `{"type":"scroll","pageId":"p","top":212}` |
| Host → editor | `scrollToTop`: `pageId: string`. Scrolls the page to its top, smoothly unless Reduce Motion is on (`data-reduced-motion`, `prefers-reduced-motion`): the host sends it for a tap on the status bar, because the page scrolls inside its own element and not in the web view's scroll view. The selection and the keyboard are left as they are; a restore's follow-up ends. | `true` if a scroll began; `false` for another page, a page already at its top, or while a block lifted by touch is being dragged. | `{"type":"scrollToTop","pageId":"p"}` |

Of the host status fields, `notificationsAllowed` is false while the system's notifications are off for the app,
`deviceId` is this device's id, which the editor writes as a workspace's `repeatScheduler`, and `vaultKey` is the name the
open workspace goes by on this device, such as the workspace's resolved path (FORMAT ST-1). The editor never stores the host
status fields and `DEFAULT_PREFERENCES` does not have them. The editor's web storage is one origin for every workspace, so
what it keeps there for one workspace (`basa.viewPrefs.<vaultKey>.<databaseId>.<viewId>`: a board's column width, card
size, property names, empty groups and collapsed columns) is keyed by it. Until the key has arrived, or where the
shell sends none, the editor keeps those choices in memory only and stores nothing.

The editor requests backlinks after filling a page, and refreshes them after a mirror update and when the window
regains focus. It discards replies for an earlier page or an older refresh, logs failures through `log`, and opens a
selected source with `openPage` and null `find` and `anchor`.

Under the backlinks the editor shows a section "Mentioned without a link", closed until the person opens it. Finding the
mentions reads every page, so the editor sends `unlinkedMentions` when the section is opened and after a link was made, never
when the page is filled. Each entry shows the page and its snippet, and **Link** sends `page.linkMention` with the entry's
locator, then asks again; a refusal is toasted like any command's.

The viewer of `openHtmlFile`, in the preview and in its tab, is a web view of its own with the isolation of an
embedded `.html` file: it is served `<embed base><id>/<file name>` (default `basa://embed/<id>/<file name>`) from the file's own folder with the embed policy
(scripts run; no `basa` bridge handler exists in it; the files base (`basa://files/` by default) and every other workspace file are refused; the page
cannot navigate the app, and a link out of the file's folder or to the web goes to the system opener or nowhere). The
workspace window's trackpad scroll-swipe does not start Back or Forward on the viewer's route or while the preview is
shown, as on the graph; ⌘[, ⌘], the side buttons and the three-finger swipe still do.

`Result<T> = {ok: true, value: T} | {ok: false, error: string}`. `DialogRequest` omits callbacks from
[EditorHost.ts](../editor/src/host/EditorHost.ts): `{kind:"emoji", title:string, current:string|null}`,
`{kind:"source", title:string, value:string, language:"latex"|"markdown", displayMode?:boolean}`,
`{kind:"math", value:string, block:boolean}`, or
`{kind:"confirm", title:string, body:string, confirmLabel:string, danger?:boolean}`. Emoji returns `string | null`;
source and math return the chosen string or `null` on cancellation; confirm returns `boolean` (true when confirmed) or
`null` on cancellation. The editor's embed cache invalidates entries named by `pageHtmlChanged`.

The wire types are implemented in `editor/src/bridge/protocol.ts`; `writePaths` is emitted by
`crates/ffi/src/commands.rs` and consumed by the host probe even though the editor union does not declare it.

### Test-only probe messages

These messages and additions are active only after the host sends `debugEnable`; they are not production controls.

| Direction | Message and fields | Reply | Example |
|---|---|---|---|
| Host → editor | `debugEnable`: no fields. Switches the editor's debug surface on; `debugCommand` is ignored until it arrives. | – | `{"type":"debugEnable"}` |
| Host → editor | `debugCommand`: `name: string`, `args: unknown[]`. `name` is one of `focusBlock`, `setImageAlign`, `addCaption`, `toggleBold`, `insertContent`, `setColumnWidths`, `setTableWidths`. `focusBlock` takes a block path (an array of child indexes from the document root) as `args[0]` and puts the caret at the end of that text block; every other name runs the editor command of that name with `args`. | `{ok: boolean, error?: string}` | `{"type":"debugCommand","name":"focusBlock","args":[[0]]}` |
| Host → editor | `debugState`: no fields. Existing `state` gains `editable: boolean`, `conflicted: boolean`, `baseRevision: Revision \| null`, `blockIds: string[]`, `generation: number`, `databases: Record<string, string[]>` (rendered row titles per view in DOM order), `embedMessages: unknown[]`, `lastToast: string \| null`. | Separate editor → host `state` message, extended as listed. | `{"type":"debugState"}` |

The probe fields are declared in `editor/src/bridge/protocol.ts`.

