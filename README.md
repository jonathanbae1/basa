<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/wordmark-dark.svg">
  <img src="brand/wordmark-light.svg" alt="Basa" height="72">
</picture>

**A Notion-style workspace on plain Markdown files, built so you and your AI agents can work in the same notes.**

[![CI](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml/badge.svg)](https://github.com/jonathanbae1/basa/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/board-dark.png">
  <img src="docs/images/board-light.png" alt="Basa on macOS: a page with a job-search database shown as a board grouped by status">
</picture>

## What Basa is

Basa is a note-taking and knowledge app in the spirit of Notion, with two differences:

- **Your notes are files.** A vault is a folder of ordinary `.md` files on your own disk. Pages, databases, views
  and templates are all stored as Markdown and frontmatter, so you can open them in any editor, keep them in git
  and use them offline. Nothing is kept in a server or in a format only Basa can read.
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
- **Open source, all of it.** Obsidian's app is closed source, and its sync is a paid add-on. Basa is Apache-2.0,
  sync server included, and you can run every part of it yourself.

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
- **Databases**: table, board, list, gallery, calendar, chart and timeline views; formulas, relations, rollups,
  sub-items and templates. A row is a page; the schema lives in the database page's frontmatter.
- **Tasks**: every `- [ ]` checkbox in the vault, with due dates and tags, in one list.
- **Search, backlinks and a graph** of how pages link.
- **Agent access**: the `basa` CLI and `basa mcp` share one set of tools. Concurrent edits are merged block by block;
  a real conflict keeps both versions. See [spec/AGENT-API.md](spec/AGENT-API.md).
- **Notion import**: from a Notion "Markdown & CSV" export. With the capture script in
  [scripts/notion](scripts/notion/README.md), the import also rebuilds databases with their views and property types.
- **Sync** through a small server you run yourself (`basa serve`).

Basa is early and built by one person. The macOS app is used daily; the iPhone app syncs through `basa serve`.

**Download:** the [latest release](https://github.com/jonathanbae1/basa/releases/latest) has the Mac app for Apple
silicon (a signed and notarized DMG) and the `basa` command-line tool for macOS and Linux. The iPhone app is built
from source for now.

## Getting started

You need the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml) (`rustup` installs it on first use)
and Node 22. The editor's WebAssembly build needs the target from `rustup target add wasm32-unknown-unknown`. The Mac
app targets macOS 26, so it also needs Xcode 26, [XcodeGen](https://github.com/yonaskolb/XcodeGen) and the Rust
targets `aarch64-apple-darwin`, `aarch64-apple-ios` and `aarch64-apple-ios-sim` (`rustup target add` each of them).

Try it on the example vault first ([examples/](examples/README.md)), and use a copy of your own notes after that.

```sh
# the command line: commands print one line of JSON by default
cargo run -p basa -- page list --vault examples/demo-vault
cargo run -p basa -- search "marketing" --vault examples/demo-vault

# import a Notion "Markdown & CSV" export into a new vault
cargo run -p basa -- import notion ~/Downloads/Export.zip --vault ~/notes-from-notion

# serve a vault to an MCP client such as Claude Desktop
cargo run -p basa -- mcp --vault ~/notes --writer claude
```

The Mac app:

```sh
(cd editor && npm ci && npm run build)   # the editor, with the Rust core compiled to WebAssembly
scripts/build-xcframework.sh             # the Rust core for Swift
cd apple && xcodegen && xcodebuild -project Basa.xcodeproj -scheme BasaMac \
  -configuration Debug -derivedDataPath build build
open build/Build/Products/Debug/Basa.app
```

## How it is built

| Part | What it does |
|---|---|
| `crates/core` | Markdown ↔ blocks, frontmatter, links, search, database queries, three-way merge. No I/O; also builds for WebAssembly. |
| `crates/vault` | Reading and writing a vault on disk: atomic writes, the lock, history, the file watcher. |
| `crates/app` | The `basa` binary: the CLI, the MCP server and `basa serve`. |
| `crates/sync` | The sync protocol and client. |
| `crates/ffi`, `crates/wasm` | The core as a Swift library and as WebAssembly. |
| `editor/` | The page editor and database views (TypeScript, Tiptap), backed by the WebAssembly core. |
| `apple/` | The macOS and iOS apps (SwiftUI). |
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
