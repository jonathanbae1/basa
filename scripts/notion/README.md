# Capturing Notion databases for `basa import notion --notion-meta`

Notion's "Markdown & CSV" export keeps a database's rows as pages and a CSV, and loses most of the database:
the views, the exact property types, option colours, descriptions, date formats, formulas, year-less dates and the
rows added since the export. Notion's own web API returns all of it. `capture.js` calls that API from a tab you have
open on notion.so and saves one JSON file per database. `basa import notion <export> --workspace <new> --notion-meta
<folder>` then builds the databases from those files (`spec/AGENT-API.md` section 5.1.1).

## What it does

For each database it reads, through `/api/v3/syncRecordValuesMain`, the database block, its collection (name,
description, schema, `template_pages`) and every `collection_view`; through `/api/v3/queryCollection`, every row
with its properties, `created_time` and `last_edited_time`, and the number of rows each view shows (Notion counts
them with the view's own filter, in your time zone); and, through `syncRecordValuesMain` again, each database
template page with every block below it (the walk follows `content` level by level, as `root` does). It writes
`<collection id>.json`:

| Key | Content |
|---|---|
| `format` | `"basa-notion-capture/1"` |
| `capturedAt`, `timeZone` | when, and the zone the counts were made in |
| `block` | the database block: `collection_view` (inline in a page) or `collection_view_page` |
| `collection` | name, description, schema |
| `views` | every view, in the block's order |
| `rows` | `[{ id, properties, created_time, last_edited_time, icon }]` |
| `rowTotal`, `trashedRows`, `unreadableRows` | how many rows Notion listed with no filter, and the ids of those that are not in `rows`: in Notion's trash, or not returned to this tab. The unreadable ones are also in the call's `unreadable` |
| `counts` | `{ <view id>: { name, count } }` |
| `templates` | `[{ id, block, blocks: { <block id>: <block> } }]`, one per id of `collection.template_pages`: the template page and every block below it. A template page that cannot be read fails the database; a block below it that cannot be read is left out and the import reports it. |
| `defaultTemplate` | the id of the database's default template, present only when the collection, the block or a view names one in a `default_template*` key of its `format`. No database captured so far names one, so the key's exact name has not been observed. |

The calls are the ones the Notion page itself makes, with your session cookie; nothing is sent anywhere else. A
page the tab can open is a page the script can read.

## Run it

1. Open notion.so in a browser and sign in. A public page needs no sign-in; a private page (and any other page
   of your workspace) needs the tab to be signed in as someone who can open it.
2. Open any page of notion.so, so that the script runs on that origin (the API is the same origin as the page).
3. Open DevTools, Console. Paste the whole of `scripts/notion/capture.js` and press Return: it defines
   `basaNotionCapture` and prints nothing. (Chrome asks you to type `allow pasting` the first time.)
4. Run it, with database ids or a root page:

   ```js
   // databases by id: the 32 hex characters (or the dashed UUID) of the database block
   await basaNotionCapture({ databases: ['ebc66a074afb464da107e1f5d026878b'] });

   // every database below a page: the page, its child pages, and so on (not the rows of a database)
   await basaNotionCapture({ root: '<page id>' });
   ```

   Each database is downloaded as `<collection id>.json`. Chrome may ask once to allow several downloads from
   notion.so: allow it. The call returns `{ files, failed, unreadable }`; `failed` lists a database that could not
   be read (usually: not signed in, or no access), `unreadable` the blocks of a walked page the tab may not open.
   Nothing is skipped without being listed.
5. Put the downloaded files into one folder and import:

   ```sh
   basa import notion ~/Downloads/notion-export --workspace ~/Notes/notion-vault --notion-meta ~/Downloads/notion-capture
   ```

Options: `download: false` returns the files and saves nothing (for browser automation: read `files[i].data`);
`timeZone` overrides the browser's zone for the view counts.

### Which id

A database id is the 32 hex characters of its block: in a full-page database's address
(`notion.so/<workspace>/<title>-<32 hex>?v=...`), or, for an inline database, "Copy link to block" on its title.
The export names the database's CSV with the same 32 characters, and the import pairs them by it (a capture's
collection id matches as well). `root` finds the ids for you.

## The whole workspace, without an export

Notion's export can leave out pages and databases (one export held a third of a workspace, and a
database's rows without its CSV). `workspace: true` reads the workspace itself:

```js
const result = await basaNotionCapture({ workspace: true });
```

It walks the sidebar's pages (`roots: [...]` names others), captures every database as above and saves one more file,
`pages.json` (`format: "basa-notion-pages/1"`): `roots` in the sidebar's order, `blocks` (every block of every page,
row and template by id) and `files` (each stored file a block shows, with `signed`, an address Notion signs for a short
time). Fetch each file into the capture folder and record it as `path` (`files/<block>/<name>`); a file the signed
address refuses can be fetched from inside the notion.so tab. Then import the folder itself:

```sh
basa import notion ~/Downloads/notion-capture --workspace ~/Notes/notion-vault
```

## Checked against

- The public tracker, `ebc66a074afb464da107e1f5d026878b` (an inline database of 151 rows and 11 views), from a tab on
  notion.so: 151 rows, 11 views and the view counts Notion shows (1, 151, 151, 151, 34, 85, 151, 20, 29, 1, 16).
- `node scripts/notion/capture.test.js`: the same calls against a mocked API (a rate limit retried, a row the
  query leaves out fetched by id, a walk by root page, an unreadable block, a template with nested blocks, a
  default template named in each of the three places).

Not yet checked against a live workspace: walking `root` through a page of more than 100 blocks follows the cursor
Notion returns (`cursors` in the current API), which the public page did not exercise.

## Limits

- Notion's own rate limit answers 429; the script waits and retries a few times before it reports a failure.
- A relation, rollup, person or file property is captured as Notion gives it; the import leaves such a property out
  and reports it.
- Run it again whenever the databases changed: the capture is a snapshot, and so is the counts' `capturedAt`.
