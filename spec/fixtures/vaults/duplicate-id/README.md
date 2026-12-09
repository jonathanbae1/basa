# Duplicate page IDs

`input/Copy.md` and `input/Original.md` share an ID; `Normal.md` has a different ID. The expected hashes check that opening the vault does not write files. The expected duplicate outcomes specify a fresh ID for the newer copy and retain the original ID for the older file. Tests set modification times because Git does not preserve them.

The vault ID integration tests and the app duplicate-ID write test read this fixture.
