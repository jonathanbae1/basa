# Contributing to Basa

Basa keeps notes as plain Markdown files in a folder (a *workspace*) and lets people and AI agents edit the same files
without overwriting each other. This file says how to build it, which checks a change must pass, and which rules a
change must not break. Questions and ideas are welcome in
[Discussions](https://github.com/jonathanbae1/basa/discussions); a bug or a concrete feature goes into an issue.

## Layout

| Folder | What it holds |
|---|---|
| `crates/core` | Parsing, serializing and querying Markdown pages and databases. No file I/O; also builds for WebAssembly |
| `crates/vault` | Reading and writing a workspace on disk: the lock, atomic writes, the journal, the base store, the file watcher |
| `crates/sync` | The sync client and protocol |
| `crates/app` | The `basa` binary: the CLI, `basa mcp` (stdio) and `basa serve` (the hub) |
| `crates/ffi` | The workspace library used by the desktop apps and, through UniFFI, the iPhone app |
| `apple/` | SwiftUI iPhone app, Share extension, Control Center control and simulator tests |
| `crates/wasm` | The core compiled to WebAssembly for the editor |
| `editor/` | The page editor and database views (TypeScript, Tiptap), shared by the apps |
| `resources/` | Starter templates and colour themes shared by the apps |
| `spec/` | The contracts: workspace format (`FORMAT.md`), agent API (`AGENT-API.md`), editor bridge (`BRIDGE.md`), edit protocol (`EDIT-PROTOCOL.md`), Swift library (`FFI.md`), and the fixtures the tests read |
| `docs/` | The agent guide `basa guide` prints, and the colour themes |
| `examples/` | An example workspace to try Basa on, written by `scripts/demo_vault.py` |
| `scripts/` | The checks (`scripts/check/`), the release scripts, and helper scripts |

## Build

You need the Rust toolchain pinned in `rust-toolchain.toml` plus the target from `rustup target add
wasm32-unknown-unknown`, and Node 22 (22.18 or newer for the format freeze check).

```sh
cargo build                          # core, vault, sync, app, ffi
cd editor && npm ci && npm run build # builds basa-wasm, then the editor bundle
```

The editor bundle carries the Rust core as WebAssembly, so a change to `crates/core` or `crates/wasm` needs
`npm run build` again before an app shows it.

For iPhone development, run `scripts/build-ios.sh --help` from the repository root for the Xcode,
XcodeGen and Rust requirements. `scripts/build-ios.sh build` builds the editor, generates the Swift bindings
and Xcode project, and builds the simulator app. To run tests, open `apple/Basa.xcodeproj`, select **BasaiOS**
and choose a disposable iPhone simulator. The UI tests write to the simulator's workspace.

## Checks a change must pass

CI runs these on every pull request. Run them before you push, and say in the pull request which ones you ran:

```sh
cargo nextest run          # or: cargo test
cargo test --doc
scripts/check/lints.sh     # clippy (pedantic), cargo deny, cargo machete, no `any` in the editor
cd editor && npx tsc --noEmit && npx vitest run
```

`scripts/check/lints.sh` needs `cargo-deny` and `cargo-machete` (`cargo install cargo-deny cargo-machete --locked`)
and a network connection, because `cargo deny` fetches the advisory database. CI runs the tests with `cargo nextest`;
`cargo test` also works.

Every Rust file a change touches must be `rustfmt`-clean (`cargo fmt`).

Changes to these areas have checks of their own:

| You changed | Also run |
|---|---|
| How a page is read or written (`crates/core`, `crates/vault`) | `scripts/check/format-freeze.sh`, after `cargo build --release -p basa` and `cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm` |
| An agent tool, its arguments or its reply (`crates/app`) | `cargo test -p basa --test door_contract` |
| `scripts/demo_vault.py` | `scripts/check/demo-vault.sh` |
| `apple/` or the Swift-facing API in `crates/ffi` | On an Apple silicon Mac, run `scripts/build-ios.sh build` and the affected `BasaiOS` simulator tests |
| The desktop app or the editor's behaviour in it | Build the Mac, Windows or Linux desktop app and try the change |

## Rules a change must not break

- **The workspace format is frozen.** File names, frontmatter, block ids, the `.basa/` folder and conflict-copy names
  stay byte-compatible, so that workspaces written by older versions open unchanged. `scripts/check/format-freeze.sh`
  compares what Basa writes for about 1,700 documents and 50 workspaces with `spec/format-freeze.json`. When it fails,
  the change altered bytes Basa writes: fix the change, or, if the new bytes are the intent, open an issue first and
  record the freeze again (`--record`) in a commit that names every changed entry and why.
- **Agent tools change additively.** New tools and new reply keys are fine; existing ones keep their names, types,
  outcomes (`applied`, `merged`, `conflict`, `rejected`) and exit codes. `crates/app/tests/door_contract.rs`
  compares them with a recorded baseline, and `spec/AGENT-API.md` describes them.
- **No write bypasses the write path.** Every write takes the workspace lock, names the revision it read, and merges or
  keeps a conflict copy instead of overwriting.
- **A check is never weakened to make a change pass.** A test goes only together with the code it covers.

## Tests

A new test should fail on a bug a user or an agent would notice. Prefer driving the real `basa` binary or the core's
public functions over testing private helpers. Fixtures under `spec/fixtures` hold synthetic data only: never add
real notes, names, addresses or tokens.

## AI-assisted contributions

Contributions written with AI coding tools are welcome. You are responsible for every line you submit: you have read
it, you can explain it, and it passes the checks above. [AGENTS.md](AGENTS.md) is written for the agents themselves.

## License

Basa is licensed under the Apache License 2.0 (`LICENSE`; `NOTICE` for attributions). Contributions are licensed
under the same terms.
