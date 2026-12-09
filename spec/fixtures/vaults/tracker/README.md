# Synthetic tracker vault

`input/Opportunities.md` defines a 34-column database with table and board views; its twelve child pages are invented rows. The board groups by Status. `expected/rows.json` maps row paths to property names and human-readable values. Tests that modify the vault should use a copy of `input/`.

The core database query integration test and app database, search and contract tests read this fixture.
