# Edit and writeback fixture

`Shared.md` contains paragraphs, a list and a two-column block; `Links.md` links to it. `Long.md` is a 1,200-line page. The `E2/` pages exercise Markdown constructs including footnotes, references, images, tables, task states and video. `expected-after-edit/` holds their expected contents after an edit. The core `writeback_tree` integration test compares edited pages with those expectations; app contract tests also use this vault.

Run `python3 spec/fixtures/generators/m4_edit.py <vault-copy>` to generate oversize page and paste payloads in a disposable copy. Each large payload has 4,000,001 bytes; `paste/markdown-10kb.txt` is a 10,240-byte control. The generator replaces existing files with the same names.
