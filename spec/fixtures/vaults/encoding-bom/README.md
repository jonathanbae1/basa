# UTF-8 BOM pages

The input vault contains pages with UTF-8 BOMs, with and without frontmatter. `expected/hashes.json` records hashes of the input bytes and `expected/readonly.json` records read-only reasons. The vault range integration tests read these files.

Run `python3 spec/fixtures/generators/encoding.py` to regenerate the encoding fixtures.
