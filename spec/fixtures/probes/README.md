# Writeback probes

This corpus contains 50 Markdown cases with valid page IDs in frontmatter. The files provide LF, CRLF, UTF-8 BOM and missing-final-newline variants; `probe.md` and its index duplicate the LF variant.

Each index gives ordered case IDs, names, feature labels and zero-based half-open byte offsets. Separating blank lines and frontmatter are outside the case ranges. `edits.json` supplies one literal find-and-replace edit per case. A case can cover multiple top-level constructs, such as a reference and its definition.

The app integration tests use `crates/app/tests/support/probes.rs` to read the corpus and compare writeback results.
