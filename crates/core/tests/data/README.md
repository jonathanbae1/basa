# Test data

These files hold expected outputs for core tests. Probe snapshots are read by the named test modules; the corresponding probe programs are in `tests/probes/`.

| File | Tests | Contents |
|---|---|---|
| `patch-golden-12k.jsonl` | `patch_golden.rs` | 12,000 frontmatter patch inputs, output bytes and rewrite flags |
| `patch-probes.jsonl` | `patch_golden.rs` | Additional frontmatter patch cases |
| `emit-join-random.jsonl`, `emit-join-edge.jsonl` | `emit_equivalence.rs` | YAML output for random mappings and selected edge cases |
| `probes/<name>.txt` | `page_model.rs`, `frontmatter_rules.rs`, `page_file.rs`, `patch_golden.rs` | Public API probe output |
| `parser/*.jsonl`, `parser/bomfuzz.json` | `frontmatter_parser.rs`, `src/frontmatter/tests.rs` | Frontmatter parsing, insertion and number formatting cases |
