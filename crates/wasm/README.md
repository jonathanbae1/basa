# basa-wasm

The core's Markdown mapping and lookups as one WebAssembly module for the editor bundle.

## Build and test

```sh
cargo build -p basa-wasm --target wasm32-unknown-unknown --release
cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm  # size-first
cargo test -p basa-wasm                                                      # native unit tests
TZ=UTC BASA_WASM=editor/public/basa_wasm.wasm node crates/wasm/js/test/database-logic.mjs
```

`scripts/check/editor.sh` writes the size to `target/wasm-size.json`.

`database-logic.mjs` reads recorded probe outputs from the directory named by `DATABASE_PROBES_DIR`.

## Interface

A plain C ABI, JSON text across it. `wasm-bindgen` is in the offline registry but its command-line tool is
not installed, and the module cannot be loaded without that tool's JavaScript.

- `basa_alloc(len)`, `basa_free(ptr, len)`: buffers.
- `basa_call(name, args) -> ptr`, `basa_result_len()`: one call by the TypeScript name with a JSON
  array of arguments; the result is `{"ok": value}` or `{"error": {"message", "report"?}}`.
- Import module `basa_host` (`call`, `take`): the caller's own callbacks (`newId`, and `resolvePage`,
  `resolveLink`, `resolveFile`, `titleOf`, `linkTarget`, `filePath` where it passes them).
  `UtcOffset = 7` is installed by `timelineBars`: it takes a moment in milliseconds
  as decimal text and returns the local offset at that instant, in minutes east of UTC.

`js/core.ts` is the loader and the typed surface: `initCore(wasmUrl)`, `setMirror(pages, state?)`, and every
export of the stand-in with its signature. The constants (`COLORS`, `TITLE_PROP`, ...) are live bindings that
`initCore` fills, so modules that read them at load time must be imported after it resolved.

## The mirror

`setMirror` takes the `pages` array of the bridge's `mirror` message once. Lookups given the registered
`state` (or its `pages`) read the module's copy and send nothing; any other state is sent along and read
instead. `markdownToDoc` and `docToMarkdown` resolve pages and titles through the mirror unless the caller's
options carry a callback for that lookup. Sibling order is the order of the entries, kept as `order:` keys;
a record sent with numeric `order` is placed by it.
The editor keeps a confirmed page's vault path on its mirror record so optimistic calls
still resolve links and break ties by that path. No path is inferred for an unconfirmed page.

## Computed values, calculations, charts and relations

These take a `Scope` or a `state` and read rollups and reverse relations over its pages; the registered mirror
holds what they need (each page's `properties`, `database`, `path`, `parentId`, `trashedAt`, times). The row
objects the caller passes are evaluated as given and the other rows come from the state, so a cell is computed
once per (database, row id, property) for the life of one call. `computedValues`, `calcValues`, `chartSeries`,
`resolveRelation`, `relationLinkTarget`, `reverseRows`, `subItemTree`, `wouldCycle`, `aggregateFunctions` and
`resultType` are typed in `js/core.ts`, and `visibleRows` and `groupRows` take an optional `scope`. Without a
scope a rollup or a reverse relation is empty. `formulaValues` is unchanged. The shapes are in
`spec/FORMAT.md` and in the doc comments of `src/api/database.rs`.

## Database view logic and command plans

- Timeline: `dayNumber`, `dayKey`, `timelineBars`, `canDrag`, `dragSpan`, `daysFor`, `dropCommand`,
  `axisRange`, `axisOf`, `openingScroll`, `clampSpan`, `dependencyEdges`, `arrowPath`.
  `axisOf` returns tick geometry and styles; `js/core.ts` formats locale-sensitive labels in UTC.
  Dependency edges take row ids for rows represented by the state, and full row records
  for any detached or modified rows, in caller order.
- View columns and sub-items: `shownIndexes`, `hiddenIndexes`, `toggleShown`, `moveShown`, `frozenCount`,
  `groupKeyOf`, `reorderGroups`, `toggleGroupHidden`, `withCalc`, `isNested`, `shownNodes`, `planTurnOn`.
  Indexes are mapped back to the caller's objects.
- Templates and cells: `readTemplateValues`, `isTemplateComputed`, `cellValue`, `cellValues`, `hasComputed`,
  `templatesOf`, `templateTitle`, `templateTarget`, `freeName`, `linksOf`, `isReverseRelation`,
  `isComputedProp`, `reverseOfProp`.
- Writes: `planDatabaseSet`, `planMoveViewProperty`, `planInsertProperty`, `planSetDescription`,
  `planSetDefaultTemplate`, `planSetValue`, `planSetOptionValue`, `planCreateRow`,
  `planCreateRowFromTemplate`, `planCreateDefaultRow`, `planCreateTemplate`, `planRemoveProperty`,
  `planSetReverseShown`, `planSetRelationLink`, `planSetReverseLink`. A plan is a command batch (with
  its new page id for creation), `null` when no plan can be made, or a domain refusal. The editor
  dispatches the commands, and the caller supplies creation ids and time.
- The constants also expose `ZOOMS`, `DEFAULT_ZOOM`, `DAY_WIDTH`, `MAX_TICKS` and `PICKER_TYPES`.

## Behaviour the module fixes

All by design (the format specification and the fixtures under `spec/fixtures` assert them):

- **Ties go by vault path, then id**, not by insertion order (`find_pages_by_title`, `compare_by_path` in the
  core). The mirror carries each page's `path`, so over a mirror in path order the module lists pages in path
  order; a record sent without `path` ties by id, because Basa's ids are random.
- **Sibling order** follows the `order:` key, then title; the mirror and records carry the position or
  numeric `order`, kept as keys.
- The core keeps aligned tables, inline HTML, raw blocks, reference links, footnotes, heading block ids,
  custom task statuses, image titles and link titles in the tree. Eight write back byte for byte; the
  table keeps its alignment and drops its padding.
- `id` and `order` are reserved property names (ID-6); `PROP_TYPES` has no `formula`; input over
  4,000,000 bytes throws a `CoreError` with the core's finding instead of being cut; dates and titles
  use the fixed conventions named in the core's file headers.
