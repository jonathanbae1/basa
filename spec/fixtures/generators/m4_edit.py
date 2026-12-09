#!/usr/bin/env python3
"""Generate the M4 oversize page and paste payloads in a target directory."""
import argparse
from pathlib import Path

# crates/core/src/envelope.rs: MAX_INPUT_BYTES
MAX_INPUT_BYTES = 4_000_000


def sized(prefix: bytes, suffix: bytes, size: int) -> bytes:
    return prefix + b'a' * (size - len(prefix) - len(suffix)) + suffix


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('target', type=Path, help='vault copy receiving Oversize.md and paste/')
    args = parser.parse_args()
    args.target.mkdir(parents=True, exist_ok=True)
    paste = args.target / 'paste'
    paste.mkdir(exist_ok=True)
    (args.target / 'Oversize.md').write_bytes(sized(b'', b'\n', MAX_INPUT_BYTES + 1))
    (paste / 'markdown.txt').write_bytes(sized(b'# ', b'\n', MAX_INPUT_BYTES + 1))
    (paste / 'plain.txt').write_bytes(sized(b'', b'', MAX_INPUT_BYTES + 1))
    (paste / 'html.txt').write_bytes(sized(b'<p>', b'</p>', MAX_INPUT_BYTES + 1))
    (paste / 'markdown-10kb.txt').write_bytes(sized(b'# ', b'\n', 10 * 1024))


if __name__ == '__main__':
    main()
