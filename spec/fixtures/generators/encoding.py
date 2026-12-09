#!/usr/bin/env python3
"""Reproduce byte-sensitive vault inputs and SHA-256 expectations."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / 'vaults'
BODY = '# Heading\n\n- first\n- second\n\n| Key | Value |\n| --- | --- |\n| a | b |\n\n```text\ncode\n```\n\n> [!note] Note\n> Callout body\n\nSee [[Other]] in a paragraph.\n'
HEAD = '---\ntags: [fixture]\n---\n\n'
def page(title):
    return (HEAD + BODY.replace('Heading', title)).encode()

cases = {
    'encoding-crlf': {'CRLF.md': page('CRLF').replace(b'\n', b'\r\n'),
                      'Mixed.md': page('Mixed').replace(b'\n', b'\r\n', 7)},
    'encoding-bom': {'With frontmatter.md': b'\xef\xbb\xbf' + page('BOM frontmatter'),
                     'Without frontmatter.md': b'\xef\xbb\xbf' + BODY.encode()},
    'encoding-no-eol': {'List end.md': page('List end') + b'\n- final item',
                        'Fence end.md': page('Fence end') + b'\n```python\nprint(1)'},
    'encoding-invalid-utf8': {'Body ff.md': page('Body ff') + b'\nInvalid: \xff\n',
                              'Body truncated.md': page('Body truncated') + b'\nInvalid: \xe2\x82',
                              'Frontmatter ff.md': b'---\ntags: [fixture]\nnote: "\xff"\n---\n\n' + BODY.encode(),
                              'Frontmatter truncated.md': b'---\ntags: [fixture]\nnote: "\xe2\x82"\n---\n\n' + BODY.encode()},
}
for name, files in cases.items():
    base = ROOT / name
    (base / 'input').mkdir(parents=True, exist_ok=True)
    (base / 'expected').mkdir(parents=True, exist_ok=True)
    for path, data in files.items():
        (base / 'input' / path).write_bytes(data)
    hashes = {path: hashlib.sha256(data).hexdigest() for path, data in sorted(files.items())}
    readonly = {path: 'invalid_utf8' for path in sorted(files)} if name == 'encoding-invalid-utf8' else {}
    for filename, value in [('hashes.json', hashes), ('readonly.json', readonly)]:
        (base / 'expected' / filename).write_text(json.dumps(value, indent=2) + '\n')
