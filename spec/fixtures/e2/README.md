# Markdown round-trip fixtures

Each case contains `input.md`, the parsed block tree in `expected.json`, and the serialized page in `expected.md`. The cases cover raw HTML, video, footnotes, link and image titles, references, table alignment, task states and block IDs. Table-cell padding and separator dash counts may be restyled; reference links inside details or aside bodies serialize inline.

The core Markdown parser tests in `crates/core/src/markdown/parse/tests_e2.rs` and the `markdown_roundtrip` integration test read these fixtures. The `writeback_tree` integration test also reads their inputs and compares edited pages with `vaults/m4-edit/expected-after-edit/`.
