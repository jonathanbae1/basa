## What changed

<!-- What the change does and why. Link the issue it closes, if any. -->

## Checks you ran

<!-- The commands from CONTRIBUTING.md you ran after your last edit, and what they printed. -->

- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test`
- [ ] `cd editor && npx tsc --noEmit && npx vitest run`
- [ ] `scripts/check/format-freeze.sh` (when the change touches how pages are read or written)
- [ ] The Mac or iPhone app, built and tried (when the change touches `apple/` or the editor)

## Compatibility

<!-- Does it change the files Basa writes, or a tool, argument, reply or exit code agents rely on? If so, say how
older vaults and agents keep working. -->
