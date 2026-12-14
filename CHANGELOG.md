# Changelog

What changes in each release of Basa. Versions follow [Semantic Versioning](https://semver.org); while the version
is below 1.0, a minor version may change the agent tools or the vault format, and its notes say how older vaults and
agents keep working.

## [Unreleased]

### Removed

- The SwiftUI Mac app, replaced by the GPUI desktop in 0.2.0, and the SwiftUI iPhone app have been removed from
  the source tree. The iPhone app is being rebuilt.

## [0.2.0]

Basa is now officially available on Windows and Linux. GPUI is the new desktop shell on Mac, Windows and Linux.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.2.0.dmg` and drag
  **Basa** to **Applications**.
- **Windows 11 (x64):** Run `Basa-Setup-0.2.0.exe`. It installs for your user account, upgrades 0.0.1 in
  place and downloads Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen shows
  **Windows protected your PC**, check that the file came from this release and its SHA-256 matches
  `SHA256SUMS`. If it matches, choose **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Make `Basa-Linux-0.2.0-x86_64.AppImage` executable with
  `chmod +x Basa-Linux-0.2.0-x86_64.AppImage`, then run it. For an application menu entry, extract
  `Basa-Linux-0.2.0-x86_64.tar.gz` instead and run `./install.sh` inside the extracted folder.

### Desktop

- **A shared workspace on Linux, Windows and Mac.** The GPUI desktop brings tabs, page search, tasks,
  databases and calendar views together around the same Markdown editor. On Mac, choose **Open Vault…**
  to use your existing folder of Markdown pages, or **New Vault…** to start with an empty folder.
- **Sync with your own hub.** On all three desktop platforms, open **Settings → Sync** and enter your
  hub URL and device token. Basa remembers the token in your operating system's credential store. If you
  change the scheme, host or port, enter a new token for that hub.
- **Themes change while you work.** Scroll the color themes without moving the rest of Settings.
  Choose a theme to see it in the open editor before closing Settings.
- **Menus stay above the page.** The main menu sits beside Search. Opening it or the page actions menu
  keeps the document visible underneath.
- **Calendar choices.** Connect a local `.ics` file and choose whether to allow edits. On Mac,
  Settings → Calendar also offers Apple Calendar. Changes to Apple events go to Apple Calendar, not the vault.

### Editor and imports

- Switch the desktop language without reloading the editor. Selecting text no longer interferes with
  editing a button.
- Import Notion exports into a new vault on Linux and Windows without replacing an existing folder.

## [0.1.2]

Bring a Notion export straight into Basa for Mac, preview linked pages without leaving your notes, and give an
agent just the tools it needs.

### New

- **Import from Notion on Mac.** Export as Markdown & CSV in Notion, then choose **Import from Notion…** in
  Basa. Select the ZIP or its extracted folder and choose a name for the new vault. Your existing vault stays
  separate.
- **Follow links without losing your place.** Preview a linked page and open it in another tab on Mac. Paste
  a copied Basa page link into a paragraph to link the page inline. You can also copy a link to a heading.
- **Find new subpages in the parent.** When you create a subpage, Basa adds a link to it on the parent page.

### Better

- **Page and block menus.** Hover over a sidebar page and click **…** for its actions. You can now change the
  type of a list item from its block menu.
- **Fewer previews in memory.** The Mac app waits for the first Back or Forward slide before it starts saving
  previews, then keeps only three. Older pages stay in your history and can slide in by title.
- **Lighter table setup.** The editor waits until you interact with a cell to create the row and column controls.

### Fixed

- The formatting toolbar waits until you finish dragging to select text.
- The block handle no longer covers list markers, and the selection outline fits the selected image.

### For agents

- Add `--compact` to `basa page read` or `basa page edit`, or pass `compact: true` to `read_page` or `edit_page`
  over MCP. Clean Markdown reads and whole-body edits keep the revision but omit extra metadata. Conflicts,
  warnings and other results that need attention still return the full reply.
- Start `basa mcp --vault ~/Notes --tools read_page,edit_page` to list and directly call just those tools over
  stdio. This reduces discovery traffic, not permissions. Omit `--tools` for the full catalogue.

Existing clients need no changes. The Markdown and vault formats are unchanged.

[한국어로 변경 내용 보기](https://basa.fyi/ko/changelog/0.1.2/)

## [0.1.1]

Files, Markdown import, Korean, and a calmer, faster day-to-day: tasks you can tick where you see them and an Inbox
that stays quick on a busy day.

### New

- **Bring your Markdown in by dragging it.** Drop `.md` files on the sidebar and each becomes a page, at the top
  level or under the page you drop it on. Basa is also listed under Finder's Open With for Markdown files (and can be
  made the default): a file in the open vault opens as its page, a file from elsewhere is imported into it.
- **Every attachment in one place.** A new Files screen (sidebar, or ⌃⌘8) lists the vault's files that are not
  pages, with previews, sizes, dates and the pages that link to each. Filter, sort, Quick Look, Reveal in Finder,
  or add files from there.
- **Attach a file by dropping it anywhere on a page.** PDFs, archives, audio, video or any other file dropped on
  the margin, the title or below the last block is stored and attached, not just a drop on the text.
- **Basa speaks Korean.** The Mac and iPhone apps and the editor follow your system or per-app language, with
  terms you know from Notion and Obsidian; English stays the fallback for anything untranslated. On the Mac,
  Settings > General > Language switches Basa alone between System, English and 한국어.
- **Checklists apart from to-dos.** `/checklist` makes boxes that never show up in Tasks (a packing list, the steps
  of a recipe); `/todo` stays tracked. Turn into converts between them, and Tab and Shift-Tab keep each item's kind.
- **Due dates and reminders right on the to-do.** A to-do's date shows as a chip (Today, Tomorrow, Dec 15) that
  opens a picker with a calendar and a reminder time, and warns when the task is due or overdue.

### Better

- **Tick tasks off from the Tasks screen.** Clicking the middle of an empty checkbox now completes the task (only
  its outline took clicks before), and finished tasks fade and close their gap instead of jumping out of the list.
- **A task counts once.** A page's tags no longer multiply its tasks across tag chips and groups; rows show the
  task's own tags and the page's tags appear once on its heading. Tags that differ only in case are one tag.
- **An Inbox that keeps up with your agents.** Changes are grouped by writer and time, with Keep all and Revert
  all per run. With 500 agent changes in a day the Inbox now settles in 6 ms instead of 5.9 s, and Keep takes 46 ms
  instead of 1.7 s. The arrow that unfolds a change is easier to hit.
- **The hidden sidebar is easier to reach.** With the sidebar collapsed, it slides in when the pointer rests within
  20 points of the window's left edge, not only at the very edge.
- **More room to read.** More space between lines, list items, sidebar rows and task rows, and at the top of a page;
  Settings shows its categories on a card over the pane.
- **iPhone editing.** Indent and Outdent on the format bar keep the caret where it was.
- **The emoji picker** has the Emoji 17.0 set.

### Fixed

- A page deleted on one device right after it was first synced no longer comes back on the next sync.
- Opening a vault that another Basa was opening at the same moment no longer reports a failed folder rename.

### Under the hood

- HTTPS to a hub uses rustls with aws-lc-rs, which adds the hybrid post-quantum key exchange; the `zip` update
  closes the advisories 0.1.0 listed as ignored.
- The README covers the CLI and MCP setup for Claude Desktop, Claude Code, Codex and Cursor, running your own hub
  (with a systemd unit, HTTPS and backups), agents through the hub, and how Basa compares with Notion. It is also
  available in Korean ([README.ko.md](README.ko.md)).

### Vaults and agents

- The vault format gains two lines, both written only when you use the new controls: a `+ [ ]` list is a checklist,
  and a date marker may carry a time (`📅 2026-12-15 09:00`) that sets a reminder. Basa 0.1.0 reads the first as
  to-dos and keeps the time as part of the task's text; it rewrites neither.
- Agents: `list_tasks` reports `remind_at` and leaves the time out of `text`; checklist items are not listed as tasks.
  The `tags` field is unchanged. Nothing was removed from the agent tools.

## [0.1.0]

The first public release: the Mac app for Apple silicon (a signed and notarized DMG) and the `basa` command-line
binary for macOS (Apple silicon and Intel) and Linux.

### What works

- **Pages and blocks**: a block editor over Markdown that rewrites only the block you changed, so files keep their
  formatting byte for byte.
- **Databases**: table, board, list, gallery, calendar, chart and timeline views; formulas, relations, rollups,
  sub-items and templates. A row is a page; the schema lives in the database page's frontmatter.
- **Tasks**: every `- [ ]` checkbox in the vault, with due dates and tags, in one list.
- **Search, backlinks and a graph** of how pages link.
- **Agent access**: the `basa` CLI and `basa mcp` share one set of tools. Concurrent edits are merged block by block;
  a real conflict keeps both versions. Every agent change shows up in the app's Inbox with a diff and a Revert
  button. See [spec/AGENT-API.md](spec/AGENT-API.md) and `basa guide`.
- **Notion import**: from a Notion export, or the whole workspace with databases, views and property types.
- **Sync** through a small server you run yourself (`basa serve`); the iPhone app syncs through it.
- **An example vault** in `examples/demo-vault` to try all of this without your own notes.

### Vaults written by earlier versions

Basa keeps what it stores inside a vault in a `.basa/` folder. A vault written before this release has an older
folder instead; opening it renames that folder to `.basa/` once, when it holds nothing but Basa's own files, and
reads it in place otherwise (a read-only vault, or one another app still uses). Page ids and sibling order recorded
by the older layout are imported once.
