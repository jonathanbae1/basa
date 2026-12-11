# Changelog

What changes in each release of Basa. Versions follow [Semantic Versioning](https://semver.org); while the version
is below 1.0, a minor version may change the agent tools or the vault format, and its notes say how older vaults and
agents keep working.

## [Unreleased]

- **Korean**: the Mac and iPhone apps and the editor are translated into Korean and follow the system or per-app language; English stays the fallback.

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
