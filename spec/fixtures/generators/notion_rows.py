#!/usr/bin/env python3
"""Generate a deterministic Notion Markdown & CSV database export."""
import argparse
import csv
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('target', type=Path)
p.add_argument('rows', type=int, nargs='?', default=1001)
p.add_argument('--schema', choices=['tracker'], help='use the measured 34-column tracker schema')
a = p.parse_args()
if a.rows < 0:
    p.error('rows must be nonnegative')
name = 'Tracker ' + 'a' * 32
folder = a.target / "Tracker"
folder.mkdir(parents=True, exist_ok=True)
headers = ['Name', 'Number', 'Status']
if a.schema == 'tracker':
    headers = ['Company', 'Applied Date', 'Company Tier', 'Compensation Signal', 'Date Found', 'Estimated Salary Range', 'Europe Access Path', 'Evidence Link', 'Evidence Status', 'Fit Score', 'Follow-up Due', 'Geography Fit', 'Job Post Date', 'Last Updated', 'Location', 'Next Action', 'Next Action Date', 'Notes', 'Pipeline Temperature', 'Portfolio Angle', 'Posting URL', 'Priority', 'Rejection Analysis', 'Related Materials', 'Resume Angle', 'Risks', 'Role', 'Role Family', 'Source', 'Stage Detail', 'Status', 'Target Market', 'Visa / Relocation Support', 'Work Mode']
rows = [[f'Row {i}', str(i), 'Done' if i % 2 else 'Open'] for i in range(1, a.rows + 1)]
if a.schema == 'tracker':
    rows = [[f'Row {i}'] + [f'Example {j} for row {i}' for j in range(1, len(headers))] for i in range(1, a.rows + 1)]
for suffix, body in [('', rows), ('_all', rows)]:
    with (a.target / f'{name}{suffix}.csv').open('w', encoding='utf-8', newline='') as f:
        writer = csv.writer(f, lineterminator='\n')
        writer.writerow(headers[:13] if a.schema == 'tracker' and not suffix else headers)
        writer.writerows([row[:13] for row in body] if a.schema == 'tracker' and not suffix else body)
for index, row in enumerate(rows, 1):
    title = row[0]
    ident = f'{index:032x}'
    properties = '\n'.join(f'{key}: {value}' for key, value in zip(headers[1:], row[1:]))
    (folder / f'{title} {ident}.md').write_text(
        f'# {title}\n\n{properties}\n\nRow body {index}.\n', encoding='utf-8')
