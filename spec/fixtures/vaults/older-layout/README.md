# older-layout

A vault in the layout written before 2026-12 (`crates/core/src/legacy_layout.rs`): the vault's own folder is the
older one, and it holds the registry `workspace.json`, which records each page's id and its numeric sibling order.
None of the pages carries an `id:` or an `order:` of its own, so the ids and the order come from the registry alone.

The registry's root order is Zebra, Middle, Alpha, and Middle's children are ordered Second, First: both differ from
alphabetical order on purpose.

| File | What it holds |
|---|---|
| `expected/pages.json` | Every page's path, title, parent and the id the registry gives it |
| `expected/order.json` | The sibling order per parent, from ascending registry order; the key `""` is the root, the other keys are parent page paths |
| `expected/hashes.json` | The SHA-256 of every input file, the registry included. Opening the vault renames the older folder to `.basa/` and changes no file's bytes |
| `expected/oracle-raw.json` | What a reference implementation reported for `input`, kept as data; `pages.json` is derived from it |
