#!/usr/bin/env python3
"""Build the synthetic export zip with both Notion filename flag variants."""
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

base = Path(__file__).resolve().parents[1] / 'vaults' / 'notion-db'
class NotionName(ZipInfo):
    def __init__(self, name, flagged):
        super().__init__(name, (2020, 1, 1, 0, 0, 0))
        self.flagged = flagged
    def _encodeFilenameFlags(self):
        return self.filename.encode('utf-8'), self.flag_bits | (0x800 if self.flagged else 0)

with ZipFile(base / 'input.zip', 'w', compression=ZIP_DEFLATED) as archive:
    for index, path in enumerate(sorted((base / 'input').rglob('*'))):
        if path.is_file():
            name = path.relative_to(base / 'input').as_posix()
            info = NotionName(name, '대시보드' in name or ('하위 문서' not in name and index % 3 == 0))
            info.compress_type = ZIP_DEFLATED
            archive.writestr(info, path.read_bytes())
