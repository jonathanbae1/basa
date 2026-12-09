#!/usr/bin/env python3
"""Write Markdown pages exactly one byte below and above a supplied byte limit."""
import argparse
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('limit', type=int)
p.add_argument('target', type=Path)
a = p.parse_args()
if a.limit < 3:
    p.error('limit must be at least 3 bytes')
a.target.mkdir(parents=True, exist_ok=True)
for name, size in [('below.md', a.limit - 1), ('above.md', a.limit + 1)]:
    (a.target / name).write_bytes(b'a' * (size - 1) + b'\n')
