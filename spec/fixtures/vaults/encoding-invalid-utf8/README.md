# Invalid UTF-8 pages

The input vault contains lone invalid bytes and truncated UTF-8 sequences in page bodies and frontmatter. `expected/hashes.json` records hashes of the input bytes and `expected/readonly.json` records read-only reasons. The vault range integration tests read these files.

Run `python3 spec/fixtures/generators/encoding.py` to regenerate the encoding fixtures.
