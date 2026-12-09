# Pages without a final newline

The input vault contains pages ending in a list and an unclosed fenced code block without a final newline. `expected/hashes.json` records hashes of the input bytes and `expected/readonly.json` records read-only reasons. The vault range integration tests read these files.

Run `python3 spec/fixtures/generators/encoding.py` to regenerate the encoding fixtures.
