# Synthetic Notion database export

`input/` is an invented Markdown and CSV export, also supplied as `input.zip`. It contains Projects, Garden and Tracker pages, five database rows, a Korean-named child page and HTML attachments. The CSV pair provides visible columns and all columns. Expected JSON describes the imported tree and reports, including unreadable dates.

The vault Notion import integration tests and app import-zip tests read this fixture. Run `python3 spec/fixtures/generators/notion_zip.py` to rebuild the zip. The `notion_rows.py` and `oversize.py` generators provide larger boundary inputs.
