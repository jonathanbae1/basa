# Database fixture

`input/` contains a synthetic tracker vault with persisted page IDs, a 34-property database, twelve row pages, table and board views, and a dashboard embedding the database. `expected/rows.json` holds the expected database and rows. `read-only/Opportunities.md` has an invalid UTF-8 byte for read-only checks. Tests that modify the vault should use a copy of `input/`.

The FFI command tests, WASM API tests and editor shell tests read this fixture.
