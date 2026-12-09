#!/usr/bin/env python3
"""Generate the writeback probes from pinned round-trip inputs.

The inputs, a JSON object of named Markdown documents, are not part of this repository: pass their path as the only
argument.
"""
import json
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent
if len(sys.argv) != 2:
    sys.exit('usage: make.py <round-trip inputs JSON>')
SOURCE = Path(sys.argv[1])

# One unambiguous edit per case, in source order. Preserve syntax under test.
FINDS = [
    'one', 'one', 'some', 'Title', 'Title', 'Acme', 'b', 'one',
    'five', 'one', 'one', 'one', 'text', 'Press', 'a', 'a.png',
    'example.com', 'clip.mp4', 'docs', 'claim', 'print(1)', 'code line',
    'Applied', 'cost', 'claim', 'item', 'Head', 'hidden', 'word', 'half',
    'alt|300', 'alt', 'b', 'inline', '문단', 'body', 'a', 'a',
    'x.com', 'see', 'Title', 'a', 'a', 'b', '**z**',
    'left', 'body', 'definition', 'alias', 'text',
]
LOSSY = {
    'aligned padded table': 'Both column alignment markers :-------- and ----: survive.',
    'inline html kbd/sub': 'The inline <kbd> and <sub> HTML tags survive as HTML.',
    'video tag': 'The video tag and its controls, width, and src attributes survive.',
    'reference link': 'The reference link and its definition, including the Docs title, survive.',
    'footnote': 'The footnote reference and its definition survive.',
    'custom task status': 'The [/] task status and its list relationship to [x] and [ ] survive.',
    'image with title': 'The image title "caption" survives.',
    'link with title': 'The link title "t" survives.',
}
FRONT = '---\nid: "probe00000000001"\n---\n\n'


def dump(name, value):
    (OUT / name).write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


def main():
    cases = dict(list(json.loads(SOURCE.read_text(encoding='utf-8')).items())[:50])
    assert len(cases) == len(FINDS) == 50
    assert set(LOSSY) <= cases.keys() and len(LOSSY) == 8
    edits = []
    variants = {
        'lf': ('\n', False, True),
        'crlf': ('\r\n', False, True),
        'bom': ('\n', True, True),
        'noeol': ('\n', False, False),
    }
    for variant, (newline, bom, final_eol) in variants.items():
        data = bytearray(b'\xef\xbb\xbf' if bom else b'')
        data.extend(FRONT.replace('\n', newline).encode('utf-8'))
        index = []
        for n, ((name, case), find) in enumerate(zip(cases.items(), FINDS), 1):
            text = case['input']
            assert text.count(find) == 1, (name, find, text.count(find))
            if n == len(cases) and not final_eol:
                text = text.removesuffix('\n')
            encoded = text.replace('\n', newline).encode('utf-8')
            start = len(data)
            data.extend(encoded)
            end = len(data)
            index.append({'id': n, 'start': start, 'end': end, 'name': name,
                          'lossy': name in LOSSY, 'feature': LOSSY.get(name)})
            assert data[start:end] == encoded
            if n != len(cases):
                data.extend(newline.encode('ascii'))
            if variant == 'lf':
                edits.append({'case_id': n, 'find': find, 'replace': 'EDITED'})
        (OUT / f'probe-{variant}.md').write_bytes(data)
        dump(f'probe-{variant}-index.json', index)
        if variant == 'lf':
            (OUT / 'probe.md').write_bytes(data)
            dump('probe-index.json', index)
    dump('edits.json', edits)
    print('Generated 50 cases in 4 variants; all 200 byte ranges match their source text.')


if __name__ == '__main__':
    main()
