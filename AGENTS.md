# Instructions for AI coding agents

This file is for AI coding agents (and the people running them) working on Basa's source. It is not about using
Basa as an agent: for that, run `basa guide` or read [docs/agent-guide.md](docs/agent-guide.md).

You are responsible for every line you submit. Read what you change, run the checks below after your last edit, and
say in the pull request which checks you ran and what they printed. A change whose checks you did not run is not
ready.

## Layout

The folders are described in the layout table of [CONTRIBUTING.md](CONTRIBUTING.md).

Build outputs are not in git: `editor/dist`, `apple/Frameworks`, `apple/Generated`, `apple/Basa.xcodeproj`. After a
change under `crates/`, rebuild them (`cd editor && npm run build`, `scripts/build-xcframework.sh`, `cd apple &&
xcodegen`) before you test an app, or you test old code.

## Checks

The same as CI; see [CONTRIBUTING.md](CONTRIBUTING.md) for the full list:

```sh
cargo nextest run && cargo test --doc
scripts/check/lints.sh
cd editor && npx tsc --noEmit && npx vitest run
scripts/check/format-freeze.sh   # after: cargo build --release -p basa
                                 # and: cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm
```

Run the narrowest check that covers your change while you work, and the full list once at the end. Every Rust file
you touch must be `rustfmt`-clean.

## Rules

- **The format freeze.** `spec/format-freeze.json` holds hashes of what Basa writes and reports for a fixed corpus.
  A failure means your change altered bytes on disk or in a reply. Do not re-record it to make a check pass. Record
  it again (`scripts/check/format-freeze.sh --record`) only when the new bytes are the intent, and name every changed
  entry and its reason in the commit.
- **The agent contract.** Tools, arguments, reply keys, outcomes, error codes and exit codes of `basa`, `basa mcp`
  and the hub change only by addition. `crates/app/tests/door_contract.rs` checks this against a recorded baseline;
  re-record it only for an addition, and keep `spec/AGENT-API.md` in step with the code.
- **The write path.** Every write goes through the vault (`crates/vault`): it takes the lock, names the revision it
  read, and merges or leaves a conflict copy. Never write a vault file directly.
- **Never weaken a check** (skip, loosen, delete a test, add an allow) to make a change pass. A test goes only
  together with the code it covers.
- **Fixtures are synthetic.** Never put real notes, names, paths, addresses or tokens in the repository.
- **Comments** say what the code does that is not obvious, and why. No references to conversations, tickets or
  plans a reader cannot see.
