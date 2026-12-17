# Display blocks

The input vault holds one page with every kind of display block in its widened form: a status with header keys and
tasks, a source without a quote, stats with a text value and a database source, a calendar chart, a bubble chart in a
`basa-chart` fence, a chart with series, a timeline with a short item and a range, a compare block and an agent run
with only the required keys. The page must produce no warnings; `crates/core/src/rich_blocks.rs` tests it, and the
format freeze (`scripts/check/format-freeze.sh`) records what the app reads and writes for it.
