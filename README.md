<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/wordmark-dark.svg">
  <img src="brand/wordmark-light.svg" alt="Basa" height="72">
</picture>

**A Notion-style workspace on plain Markdown files, built so you and your AI agents can work in the same notes.**

[![CI](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml/badge.svg)](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

</div>

English | [한국어](README.ko.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/board-dark.png">
  <img src="docs/images/board-light.png" alt="Basa on macOS: a page with a job-search database shown as a board grouped by status">
</picture>

## What Basa is

Basa is a note-taking and knowledge app in the spirit of Notion, with two differences:

- **Your notes are files.** A vault is a folder of ordinary `.md` files on your own disk. Pages, databases, views
  and templates are stored as Markdown and frontmatter, so you can open them in any editor, keep them in git
  and use them offline. An optional self-hosted hub keeps a copy for sync.
- **Agents are first-class writers.** A command-line tool and an MCP server let AI agents read and edit the vault
  with the same rules the app uses. Every write names the version it was based on, so an agent never overwrites
  your typing, and every agent change shows up in the app's Inbox with a diff and a Revert button.

## Why Basa

Notion is a lovely place to organize things, but a few parts of it get in the way. Large databases get slow. Offline,
you still have to think about which pages you'll have. Your notes live on Notion's servers. And letting an AI agent
edit your pages means trusting it not to write over a change it never saw.

Basa keeps what works about Notion: pages made of blocks, and databases you can view as a table, a board, a calendar
or a timeline. Underneath, every page is a plain Markdown file on your own disk. You can open it in any editor, it
works with no network at all, and agents write to it through rules that never overwrite an edit they haven't seen.

**Why not Obsidian?** Obsidian already gets the most important thing right: your notes are Markdown files in a folder
you own. If it suits you, it's a great choice. Basa is for you if you want something different in three places:

- **Notion's way of working.** You edit in blocks, and databases come with relations, rollups, formulas and
  templates, set up the way you would set them up in Notion.
- **Agents that can't overwrite you.** Agents can reach an Obsidian vault too, through its command-line tools,
  connectors or plugins. In Basa, every agent edit names the version it read and goes through the same lock and merge
  as your own typing. If you changed the page in the meantime, Basa merges the two, and when the edits really clash it
  keeps both. Each agent edit then lands in an Inbox, where you can see the diff and undo it.
- **Self-hosted sync.** Obsidian Sync is a paid add-on. Basa's sync server is included in this repository
  under Apache-2.0, so you can run it yourself.

## Basa compared with Notion

| | Basa | Notion |
|---|---|---|
| Where your notes live | Markdown files in a folder on your disk; the hub, if you run one, keeps a copy | Notion's servers |
| Offline | Everything, always: the app reads and writes the files on your disk | Pages downloaded for offline use beforehand |
| Large databases | Queried on your machine, with no round trip to a server (below) | Loaded from Notion's servers |
| Footprint | About 20 MB for the Mac DMG, 22 MB for Windows setup and 24 MB for the Linux AppImage | A desktop app built on a web runtime |
| AI agents | Any agent, through the CLI or MCP; writes are checked against the version read, and each one can be reverted from the Inbox | Notion AI and integrations through Notion's API |
| Sync | A server you run yourself, Apache-2.0 | Notion's hosted service |
| Lock-in | None: the files are the format, readable in any editor | Export to Markdown or HTML |

The core that the apps and the CLI share is written in Rust. On an Apple M4 Pro, its benchmarks filter and sort a
10,000-row database in about 4 ms and group it by status in under 0.3 ms, search 5,000 pages in about 5 ms, and
open a 5,000-page vault in about 130 ms. These are measurements of the engine, not of the screen.

Notion does things Basa does not: real-time editing with other people, comments, sharing and permissions, a web
app, and an Android app. The hub keeps your own devices in step; it is not a shared workspace.

## What it aims to be

AI answers today end up scattered across chat histories, or copied into notes by hand. Basa's goal is a workspace
that files those answers for you: it captures them from the tools where you asked, organizes them by topic,
remembers where each one came from, notices when a new answer repeats or contradicts an old one, and lets you find
them later in your own words. You can see and undo everything it filed.

The workspace and the safe agent access described below are the foundation for that. Capturing and organizing
answers automatically is the next stage and is not built yet.

## What works today

- **Pages and blocks**: a block editor over Markdown that rewrites only the block you changed, so files keep their
  formatting byte for byte.
- **Workspace**: organize pages in folder notes without moving files. Right-click a note and choose **Turn into
  folder**, or choose **Workspace → + → New Folder**. Click a folder name for its overview, **Open page** for the
  original note, or **Focus** to limit the tree, search and linked tasks to that folder.
- **Projects**: connect a repository, local directory or website to a folder. Connection names and ordinary web
  links sync; local paths stay on each device, and **Locate…** picks the local copy elsewhere. Disconnecting a
  synced project removes the connection on every device, not the files.
- **Home and appearance**: change the workspace icon and color. **Customize** on Home shows, hides and reorders
  sections. Hover over a folder picture to reveal **Change picture**, then fit, fill, zoom or reposition it; saving
  leaves the original image file untouched.
- **Databases**: table, board, list, gallery, calendar, chart and timeline views; formulas, relations, rollups,
  sub-items and templates. A row is a page; the schema lives in the database page's frontmatter. A table wider than
  the window scrolls with arrow buttons, Shift + wheel or the keyboard, and database pages fill wide windows.
- **Starters**: the template gallery's **Starters** tab offers ten redesigned starters, including a daily journal,
  project brief, budget, job tracker, reading list and recipe book. Preview one from Home or the gallery before
  adding a copy; pages already in the vault stay as they are.
- **Rich blocks**: status and source callouts, `stats`, `timeline`, `chart` (bar, line, area and donut) and
  `agent-run` report blocks render in the editor. They are written as plain Markdown, so other editors still show
  them as ordinary callouts and code, and nothing runs when a page opens. See [spec/FORMAT.md](spec/FORMAT.md).
- **Editor**: insert charts and cards from the slash menu, and edit chart data, stats, comparisons and timelines in
  a table. Database charts support a second grouping and calendar heatmaps. Paste a spreadsheet or CSV as a table
  or database, paste a web address to make a bookmark, link unlinked mentions from backlinks, and copy a page link
  from the editor.
- **Tasks**: a to-do manager of its own. It opens on **Today**, with overdue tasks included, and also has Upcoming,
  No date, All and Completed, plus lists and saved views. A task can have a due date and time, a reminder, a repeat,
  a priority, tags, notes, subtasks and linked pages, and is stored as a file in `Basa Tasks/`, so it syncs like a
  page. Checkboxes in pages are collected under **Page tasks**; checklists (`+ [ ]`) are boxes that stay out of it.
  Quick add reads dates in English and Korean (`Review tomorrow 3pm`). Arrow keys move, Space completes, D
  reschedules and Enter opens, and you can drag a task onto Today, Upcoming or No date.
- **Calendar**: day, week and month views with a current-time line, an all-day row and "+N more" on busy days.
  Tasks and dated pages appear next to your calendar events, and each source can be shown or hidden. Drag to
  reschedule, click an empty slot to create a task or page there, and use **Go to date** to jump. Week start and
  time zone are in **Settings → Calendar**.
- **Files**: every attachment of the vault on one screen, with previews and the pages that link to it. Drop a file
  anywhere on a page to attach it.
- **Markdown in**: drop `.md` files on the sidebar to make them pages, or open them with Basa from Finder.
- **Search, backlinks and a graph** of how pages link.
- **Agent access**: the `basa` CLI and `basa mcp` share one set of tools. Concurrent edits are merged block by block;
  a real conflict keeps both versions. Agents read the block schema with `basa blocks --schema` and can reschedule
  tasks with a revision check. On the Mac, **Settings → Agents** installs `basa` and connects Claude Code, Codex,
  Claude Desktop or Cursor. See [spec/AGENT-API.md](spec/AGENT-API.md).
- **Notion import**: from a Notion "Markdown & CSV" export. With the capture script in
  [scripts/notion](scripts/notion/README.md), the import also rebuilds databases with their views and property types.
- **Sync**: in **Settings → Sync**, choose **No sync** (the default), **This device is the hub**, or **A server or
  VPS** that you run yourself (`basa serve`). Setup walks you through connecting to a server or making this
  computer the hub; then the page shows the sync status, with **Sync now** and **Pause**. A saved conflict copy can
  be marked once with **Review changes → Mark as reviewed**, which clears the notice on every synced device running
  0.2.1 or later, and Inbox read status syncs through hubs running 0.2.2 or later.
  On Mac and Linux, Basa keeps syncing with its window closed and shows the sync status in the menu bar or system
  tray, and **Open at login** in **Settings → General** starts it in the background when you log in.
- **English and Korean**: follow the system language or choose one in **Settings → General** on desktop. Text is set
  in Inter with Pretendard for Korean, and code in JetBrains Mono with D2Coding, so Korean looks the same on every
  computer.

## Download Basa

Basa 0.2.3 lets you organize notes in workspace folders, connect a project without moving its files, customize Home,
pick from a new starter gallery and edit charts and cards directly on the page. [See what changed](CHANGELOG.md#023).
Choose a download from the [latest release](https://github.com/jonathanbae1/basa/releases/latest).

| Platform | Install |
|---|---|
| Mac · Apple silicon · macOS 13 or later | Open `Basa-0.2.3.dmg` and drag **Basa** to **Applications**. The app and disk image are signed and notarized. |
| Windows 11 · x64 | Run `Basa-Setup-0.2.3.exe`. It installs for your account, upgrades earlier versions in place and downloads WebView2 if missing. |
| Linux · x86_64 · Wayland | Run `chmod +x Basa-Linux-0.2.3-x86_64.AppImage`, then launch the AppImage. Or extract `Basa-Linux-0.2.3-x86_64.tar.gz` and run `./install.sh` in the extracted folder. |

**Windows SmartScreen:** The installer is unsigned. If Windows shows **Windows protected your PC**, run
`Get-FileHash .\Basa-Setup-0.2.3.exe` in PowerShell in the download folder. Only if the file came from the
official release and its hash matches `SHA256SUMS`, choose **More info** → **Run anyway**.

**Linux re-download:** After release, `Basa-Linux-0.2.3-x86_64.AppImage` and `Basa-Linux-0.2.3-x86_64.tar.gz` were
replaced to fix a Workspace sidebar that could stay empty after a vault opened. The files keep the same names, and
`SHA256SUMS` lists the hashes of the replacements. If you downloaded either file earlier, download it again and
check the hash against the current `SHA256SUMS`. Quit Basa completely before updating: launch the newly downloaded
AppImage, or extract the new archive and run `./install.sh` again, then reopen Basa. A running copy keeps using the
old program until you quit it.

On Linux, use a Wayland session with Vulkan, glibc 2.39+, GTK 4.18+, libadwaita 1.5+, WebKitGTK 6.0,
libsecret and libsoup 3. Sync needs a Secret Service keyring.

To update on a Mac, let Basa do it: **Settings → About** checks GitHub for a newer version once a day, downloads it,
checks its signature and notarization, and installs it when you relaunch. On Windows and Linux, the same page links
to the download; install it over the old version. On Linux, quit Basa before reinstalling (see the note above for
the replaced 0.2.3 files).

The release also includes the `basa` CLI for macOS and Linux. The iPhone app is available from source only, for
iOS 26 or later: it has a local vault, optional hub sync, the shared editor and starters, and Share and Control
Center extensions. There is no iPhone installer in this release. On an Apple silicon Mac with Xcode 26 or later,
run `scripts/build-ios.sh --help` for the prerequisites (including XcodeGen, Node and Rust targets), then
`scripts/build-ios.sh prepare` to generate `apple/Basa.xcodeproj`. Select the `BasaiOS` scheme and an iPhone
simulator to run it. With your `DEVELOPMENT_TEAM` and signing identities installed,
`scripts/build-ios.sh archive` creates a device archive; nothing is uploaded or distributed for you.

Try the [example vault](examples/README.md) first, then a copy of your own notes.

## Building from source

The CLI uses the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). For the editor, install
Node 22 and run `rustup target add wasm32-unknown-unknown` from this repository.

```sh
# the command line: commands print one line of JSON by default
cargo run -p basa -- page list --vault examples/demo-vault
cargo run -p basa -- search "marketing" --vault examples/demo-vault

# import a Notion "Markdown & CSV" export into a new vault
cargo run -p basa -- import notion ~/Downloads/Export.zip --vault ~/notes-from-notion

# serve a vault to an MCP client such as Claude Desktop
cargo run -p basa -- mcp --vault ~/notes --writer claude
```

The GPUI desktop shell lives in the separate `basa-linux` repository. If you have access, check it out
beside `basa` and use Rust 1.100.1 there. On an Apple silicon Mac with Xcode's command-line tools,
run these commands from `basa` to build and open a local Mac app:

```sh
cd ../basa-linux
bash gpui/macos.sh production
open target/release-mac/Basa.app
```

## CLI and MCP

Download a `basa` archive from the [latest release](https://github.com/jonathanbae1/basa/releases/latest):
macOS Apple silicon and Intel, and Linux x86-64 are provided. Extract it and put the `basa` binary on your `PATH`.
From a source checkout, install with `cargo install --path crates/app` or build with `cargo build --release -p basa`
and use `target/release/basa`.

These examples use a copy of the [example vault](examples/README.md). Replace the revision with the one returned
by the preceding read:

```sh
cp -R examples/demo-vault /tmp/basa-demo
basa page list --vault /tmp/basa-demo
basa search "marketing" --vault /tmp/basa-demo
basa page create --title "First note" --content "Hello" --vault /tmp/basa-demo
basa page read "First note.md" --vault /tmp/basa-demo
basa page edit "First note.md" --base-revision "$REVISION" --content "Updated" --vault /tmp/basa-demo
basa tasks --vault /tmp/basa-demo
basa db rows "Job Search" --vault /tmp/basa-demo
basa import notion ~/Downloads/Export.zip --vault ~/notes-from-notion
basa guide
```

Set `REVISION` to the `revision` from the read before running the edit. Import requires a Notion Markdown & CSV
export and an empty or absent target vault. Commands normally print one JSON document per line; `watch` streams
JSON lines, while help and `guide` print text. Read a page before changing it and pass its returned revision as
`--base-revision`. Basa merges non-overlapping changes; an overlapping edit leaves the page unchanged and normally
saves a conflict copy. Check the outcome and read again before resolving a conflict. See the
[agent API](spec/AGENT-API.md) and [agent guide](docs/agent-guide.md).

`basa mcp` speaks MCP over standard input and output. Give each agent a stable `--writer` name: its changes are
attributed to that name in the app's Inbox, where you can inspect and revert them. Replace the paths below with
absolute paths on your machine.

Claude Desktop (`claude_desktop_config.json`) and Cursor (`.cursor/mcp.json`) use:

```json
{
  "mcpServers": {
    "basa": {
      "command": "/usr/local/bin/basa",
      "args": ["mcp", "--vault", "/path/to/vault", "--writer", "claude"]
    }
  }
}
```

Claude Code:

```sh
claude mcp add basa -- /usr/local/bin/basa mcp --vault /path/to/vault --writer claude
```

Codex (`~/.codex/config.toml`):

```toml
[mcp_servers.basa]
command = "/usr/local/bin/basa"
args = ["mcp", "--vault", "/path/to/vault", "--writer", "codex"]
```

## Self-hosting the hub

In **Settings → Sync**, choose **No sync** to keep the vault on this device without a listener.
Choose **This device is the hub** to serve the open vault while Basa is running and this computer is awake. On Mac
and Linux, Basa keeps running with its window closed unless you turn that off in **Settings → Sync → Background**.
Setup takes three steps. **Start the hub** creates a Git repository in the vault if needed and adds missing page
IDs; the hub listens only on `127.0.0.1:7420`. **Make it reachable** checks whether Tailscale is installed but does
not configure it: point Tailscale Serve or an HTTPS reverse proxy at `127.0.0.1:7420`, then enter its HTTPS address.
**Add a device** shows the device's access key once, with a QR code for a phone. The same screen then lists
connected devices and lets you revoke one. Pause stops the local service; other devices keep their files and can
retry when it resumes. Changing modes never deletes the local vault. Workspace folders and connections need Basa
0.2.3 to appear in the sidebar. For a separate always-on host, use the steps below.

The hub is the sync server for one vault. Install `basa` and `git` on the server, create a vault directory, then
initialize it and issue a separate token for each device:

```sh
mkdir -p /srv/basa/vault /srv/basa/state
export BASA_STATE_DIR=/srv/basa/state
basa serve init --vault /srv/basa/vault
basa serve token add laptop --vault /srv/basa/vault
basa serve token list --vault /srv/basa/vault
basa serve token revoke laptop --vault /srv/basa/vault
basa serve --vault /srv/basa/vault --listen 127.0.0.1:7420
```

`token add` prints the token once; the hub keeps only its hash, so store it where the device can read it. The token's
name is recorded as the writer of every change made with it. `token revoke` takes effect on the next request.
`init` runs `git init` in the vault, and the hub commits each settled change there (after 5 s; change it with
`--git-debounce-ms`); its own state (epoch, sequence, token hashes) goes in the state directory. `BASA_STATE_DIR`
selects that directory: use the same value for `init`, the token commands and the server. The server binds loopback
only (`127.0.0.1:7420` by default) and speaks plain HTTP.

For example, after initializing as the `basa` service user, a systemd unit can run the hub:

```ini
[Unit]
Description=Basa sync hub
After=network.target

[Service]
User=basa
Environment=BASA_STATE_DIR=/srv/basa/state
ExecStart=/usr/local/bin/basa serve --vault /srv/basa/vault --listen 127.0.0.1:7420
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

Give that user access to both directories. Put the hub behind HTTPS, for example with Caddy reverse-proxying to
`127.0.0.1:7420` or Tailscale Serve. Basa's sync transport sends tokens over HTTPS only, except for HTTP to
`127.0.0.1`. On Mac, Windows or Linux, choose **Settings → Sync → A server or VPS**: enter the hub URL, then the
device name and its access key (the token from `token add`; the step shows the command), and choose **Connect and
sync** for the first sync. Basa saves the token in Keychain, Credential Manager or Secret Service, respectively. If
the scheme, host or port changes, enter a new token. For a CLI device, save its token alone in a private file and
run a sync cycle:

```sh
chmod 600 /path/to/token
basa sync --vault /path/to/local-vault --hub https://basa.example.com --token-file /path/to/token --device laptop
```

The first cycle saves the hub URL and device name; the token file is read on every run. To back up, stop the hub and
copy the vault (with its `.git`) and the state directory. Protect the copies as you would your notes and passwords.

### Agents through the hub

The hub also serves MCP over HTTP at `/mcp` and every tool at `POST /v1/call/<tool>`, so an agent on another machine
can work in the vault without a local copy. Give it a token of its own, made with `--agent` (such a token cannot use
the sync routes), and have the client send it as `Authorization: Bearer <token>`:

```sh
basa serve token add assistant --agent --vault /srv/basa/vault
claude mcp add --transport http basa https://basa.example.com/mcp --header "Authorization: Bearer <token>"
```

Its changes appear in each device's Inbox under the token's name. A token cannot change a database's schema unless it
was made with `--schema`. Requests that carry an `Origin` header are refused unless the origin is allowed with
`--allow-origin`.

## How it is built

| Part | What it does |
|---|---|
| `crates/core` | Markdown ↔ blocks, frontmatter, links, search, database queries, three-way merge. No I/O; also builds for WebAssembly. |
| `crates/vault` | Reading and writing a vault on disk: atomic writes, the lock, history, the file watcher. |
| `crates/app` | The `basa` binary: the CLI, the MCP server and `basa serve`. |
| `crates/sync` | The sync protocol and client. |
| `crates/ffi`, `crates/wasm` | The vault library the desktop and iPhone apps call, its UniFFI Swift bindings and the WebAssembly core. |
| `apple/` | The iPhone app (iOS 26 or later), Share extension and Control Center control. |
| `editor/` | The page editor and database views (TypeScript, Tiptap), backed by the WebAssembly core. |
| `resources/` | Starter templates and colour themes shared by the apps. |
| `spec/` | The vault format, agent API and bridge contracts, and the conformance fixtures. |
| `examples/` | An example vault to try Basa without your own notes. |

[spec/FORMAT.md](spec/FORMAT.md) describes exactly how pages and databases are stored.

## How AI is used in this project

Basa is written with AI coding agents. I decide what to build, write the specifications and acceptance checks,
review the changes and answer for every line that is merged. The agents write most of the code and tests. Nothing
lands without passing the test suite, the lints and the format checks in [CI](.github/workflows/ci.yml); a check is
never weakened to make a change pass.

Contributions written with AI tools are welcome under the same rule: you are responsible for what you submit, and
it has to pass the same checks. See [CONTRIBUTING.md](CONTRIBUTING.md) and, for coding agents, [AGENTS.md](AGENTS.md).

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Security issues: [SECURITY.md](SECURITY.md).
