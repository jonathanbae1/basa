/*
 * Basa: capture Notion databases for `basa import notion --notion-meta`.
 *
 * Run it inside a tab on notion.so (the DevTools console, or a browser automation tool that
 * evaluates a script in the page): it calls Notion's own web API (`/api/v3/...`) with the tab's
 * session, so a page the tab can open is a page it can capture. A download is the only way out of
 * the page, so every database leaves as one file, `<collection id>.json`.
 *
 *   await basaNotionCapture({ databases: ['ebc66a074afb464da107e1f5d026878b'] });
 *   await basaNotionCapture({ root: '<page id>' });      // every database below that page
 *
 * File layout (`format: "basa-notion-capture/1"`):
 *   block       the database block (`collection_view` inline, `collection_view_page` full page)
 *   collection  the collection: name, description, schema
 *   views       every collection_view of the block, in the block's `view_ids` order
 *   rows        every row: { id, properties, created_time, last_edited_time, icon }
 *   rowTotal    how many rows Notion listed with no filter: `rows`, `trashedRows` and `unreadableRows` add up to it
 *   trashedRows, unreadableRows   the ids Notion listed that are not in `rows`: in its trash, or not returned to this tab
 *   counts      { <view id>: { name, count } }, the rows each view shows, counted by Notion
 *   templates   one per id of `collection.template_pages`: { id, block, blocks: { <id>: <block> } }, the template page
 *               and every block below it (read level by level through `content`, as `discover` reads a page)
 *   defaultTemplate  the id of the database's default template, when the collection, the block or a view names one in
 *               a `default_template*` key of its `format`; absent otherwise
 *
 * See scripts/notion/README.md.
 */
(function () {
  'use strict';

  const FORMAT = 'basa-notion-capture/1';
  const PAGES_FORMAT = 'basa-notion-pages/1';
  const BLOCK_DATABASE_TYPES = ['collection_view', 'collection_view_page'];
  /** Blocks whose `properties.source` may name a file Notion stores (an embed of an uploaded HTML file does). */
  const FILE_BLOCK_TYPES = ['image', 'file', 'pdf', 'video', 'audio', 'embed'];
  /** Rows asked for in the first query; a collection with more is asked again with a larger limit. */
  const FIRST_ROW_LIMIT = 500;
  const MAX_ROW_LIMIT = 100000;

  /** `ebc66a07…` (32 hex) or a dashed UUID, as the dashed lower-case UUID Notion's API uses. */
  function uuid(id) {
    const hex = String(id).replace(/-/g, '').toLowerCase();
    if (!/^[0-9a-f]{32}$/.test(hex)) throw new Error('not a Notion id: ' + id);
    return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-');
  }

  /** The record's value: the newer API wraps it twice (`{ value: { value, role } }`), the older once. */
  function unwrap(record) {
    if (!record || !record.value) return null;
    const inner = record.value.value !== undefined ? record.value.value : record.value;
    return inner && typeof inner === 'object' && inner.id ? inner : null;
  }

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  function makeApi(fetchFn) {
    /** POST to `/api/v3/<name>`; a rate limit (429) or a server error is retried a few times. */
    return async function api(name, body) {
      let last;
      for (let attempt = 0; attempt < 4; attempt++) {
        const response = await fetchFn('/api/v3/' + name, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(body),
        });
        if (response.status === 429 || response.status >= 500) {
          last = name + ': HTTP ' + response.status;
          await sleep(1000 * (attempt + 1));
          continue;
        }
        if (response.status !== 200) {
          let detail = '';
          try {
            detail = ' ' + JSON.stringify(await response.json());
          } catch (_) {
            /* no body */
          }
          throw new Error(name + ': HTTP ' + response.status + detail);
        }
        return response.json();
      }
      throw new Error(last);
    };
  }

  /** One page or database block and what its chunk holds, as plain values by id. */
  async function loadPageChunks(api, pageId) {
    const blocks = {};
    let spaceId = null;
    let cursor = { stack: [] };
    for (let chunk = 0; chunk < 200; chunk++) {
      const data = await api('loadCachedPageChunkV2', {
        page: { id: pageId },
        limit: 100,
        cursor,
        chunkNumber: chunk,
        verticalColumns: false,
      });
      spaceId = spaceId || data.spaceId || null;
      const map = (data.recordMap && data.recordMap.block) || {};
      for (const [id, record] of Object.entries(map)) {
        const value = unwrap(record);
        blocks[id] = value;
        spaceId = spaceId || record.spaceId || null;
      }
      const more =
        (data.cursor && data.cursor.stack && data.cursor.stack.length && data.cursor) ||
        (data.cursors && data.cursors.length && { stack: data.cursors });
      if (!more) break;
      cursor = more;
    }
    return { blocks, spaceId };
  }

  /**
   * A template page and every block below it, read level by level through syncRecordValuesMain by following `content`
   * (the same call and walk as `discover`). A block that cannot be read is left out of `blocks`; the importer finds its
   * id in a parent's `content` and reports it. The template page itself must be readable.
   */
  async function captureTemplate(api, templateId, spaceId) {
    const root = uuid(templateId);
    const seen = new Set([root]);
    const blocks = {};
    let block = null;
    let level = [root];
    while (level.length) {
      const next = [];
      for (let i = 0; i < level.length; i += 100) {
        const batch = level.slice(i, i + 100);
        const records = await syncRecords(api, 'block', batch, spaceId);
        for (const id of batch) {
          const record = records[id];
          if (!record) continue;
          if (id === root) block = record.value;
          else blocks[id] = record.value;
          if (record.value.alive === false) continue;
          for (const child of record.value.content || []) {
            if (!seen.has(child)) {
              seen.add(child);
              next.push(child);
            }
          }
        }
      }
      level = next;
    }
    if (!block) throw new Error(root + ': the template page is not readable');
    return { id: root, block, blocks };
  }

  /**
   * The default template a database names: a `default_template*` key in the `format` of its collection, its block or one
   * of its views, as an id or a pointer `{ id }`. Only an id among the captured templates counts. The key's name is a
   * guess: no captured database names one, so no capture has shown the real key.
   */
  function findDefaultTemplate(collection, block, views, templateIds) {
    const formats = [collection.format, block.format].concat(views.map((v) => v.format));
    for (const format of formats) {
      for (const [key, value] of Object.entries(format || {})) {
        if (!/^default_template/i.test(key)) continue;
        const raw = typeof value === 'string' ? value : value && value.id;
        let id;
        try {
          id = raw && uuid(raw);
        } catch (_) {
          continue;
        }
        if (id && templateIds.includes(id)) return id;
      }
    }
    return null;
  }

  /**
   * Every database block at or below `rootId`: the blocks are read level by level through syncRecordValuesMain and
   * every block's `content` is followed (pages, columns, toggles), so inline databases are found wherever they sit.
   * A database is not entered, and rows are never in `content`, so they are not walked. This is the same call the
   * capture makes for the databases, so it works for a signed-in desktop app and for a public page alike
   * (loadCachedPageChunkV2 refused the signed-in app's requests with "Invalid input", 2026-11-15).
   */
  async function discover(api, rootId, log) {
    const root = uuid(rootId);
    const seen = new Set([root]);
    const found = [];
    const unreadable = [];
    let spaceId = null;
    let level = [root];
    while (level.length) {
      const next = [];
      for (let i = 0; i < level.length; i += 100) {
        const batch = level.slice(i, i + 100);
        const records = await syncRecords(api, 'block', batch, spaceId);
        for (const id of batch) {
          const record = records[id];
          if (!record) {
            if (id !== root) unreadable.push(id);
            continue;
          }
          spaceId = spaceId || record.spaceId || null;
          const block = record.value;
          if (block.alive === false) continue;
          if (BLOCK_DATABASE_TYPES.includes(block.type)) {
            if (!found.includes(id)) found.push(id);
            continue;
          }
          for (const child of block.content || []) {
            if (!seen.has(child)) {
              seen.add(child);
              next.push(child);
            }
          }
        }
      }
      level = next;
      log('walked ' + seen.size + ' block(s): ' + found.length + ' database(s) so far');
    }
    return { found, unreadable };
  }

  async function syncRecords(api, table, ids, spaceId) {
    if (!ids.length) return {};
    const data = await api('syncRecordValuesMain', {
      requests: ids.map((id) => ({ pointer: spaceId ? { table, id, spaceId } : { table, id }, version: -1 })),
    });
    const map = (data.recordMap && data.recordMap[table]) || {};
    const out = {};
    for (const [id, record] of Object.entries(map)) {
      const value = unwrap(record);
      if (value) out[id] = { value, spaceId: record.spaceId || spaceId || null };
    }
    return out;
  }

  /** The block's record, and the space it lives in (read from a page chunk when the first try is empty). */
  async function readBlock(api, blockId) {
    let records = await syncRecords(api, 'block', [blockId], null);
    if (!records[blockId]) {
      // a public page answers without a space id; a page chunk tells the space when it does not
      let spaceId = null;
      try {
        spaceId = (await loadPageChunks(api, blockId)).spaceId;
      } catch (_) {
        /* the chunk call is refused by some sessions; then the block stays unread */
      }
      if (spaceId) records = await syncRecords(api, 'block', [blockId], spaceId);
    }
    return records[blockId] || null;
  }

  /** The rows the loader returns for `view`, with `filter` and `sort` as the view's `query2` has them. */
  async function queryRows(api, collectionId, viewId, spaceId, query, timeZone) {
    for (let limit = FIRST_ROW_LIMIT; limit <= MAX_ROW_LIMIT; limit *= 10) {
      const data = await api('queryCollection', {
        source: { type: 'collection', id: collectionId, spaceId },
        collectionView: { id: viewId, spaceId },
        loader: {
          type: 'reducer',
          reducers: { collection_group_results: { type: 'results', limit } },
          filter: query.filter,
          sort: query.sort,
          searchQuery: '',
          userTimeZone: timeZone,
        },
      });
      const result = data.result.reducerResults.collection_group_results;
      if (result.hasMore && limit * 10 <= MAX_ROW_LIMIT) continue;
      if (result.hasMore) throw new Error('more than ' + limit + ' rows in ' + collectionId);
      return { ids: result.blockIds || [], recordMap: data.recordMap || {} };
    }
    throw new Error('unreachable');
  }

  async function captureDatabase(api, blockId, timeZone, log) {
    const record = await readBlock(api, blockId);
    if (!record) throw new Error(blockId + ': the block is not readable (sign in to Notion in this browser?)');
    const block = record.value;
    if (!BLOCK_DATABASE_TYPES.includes(block.type)) {
      throw new Error(blockId + ': a ' + block.type + ' block, not a database');
    }
    const spaceId = record.spaceId || block.space_id;
    const collectionId = block.collection_id || (block.format && block.format.collection_pointer && block.format.collection_pointer.id);
    if (!collectionId) throw new Error(blockId + ': the block has no collection');
    const viewIds = block.view_ids || [];

    const collections = await syncRecords(api, 'collection', [collectionId], spaceId);
    const collection = collections[collectionId] && collections[collectionId].value;
    if (!collection) throw new Error(collectionId + ': the collection is not readable');
    const viewRecords = await syncRecords(api, 'collection_view', viewIds, spaceId);
    const views = viewIds.map((id) => viewRecords[id] && viewRecords[id].value).filter(Boolean);
    if (views.length !== viewIds.length) {
      throw new Error(blockId + ': ' + (viewIds.length - views.length) + ' of ' + viewIds.length + ' views not readable');
    }

    // every row: the first view with the filter and sort cleared
    const all = await queryRows(api, collectionId, viewIds[0], spaceId, { filter: { operator: 'and', filters: [] }, sort: [] }, timeZone);
    const rowMap = (all.recordMap && all.recordMap.block) || {};
    const missing = all.ids.filter((id) => !unwrap(rowMap[id]));
    if (missing.length) {
      for (let i = 0; i < missing.length; i += 100) {
        Object.assign(rowMap, ...Object.entries(await syncRecords(api, 'block', missing.slice(i, i + 100), spaceId)).map(([id, r]) => ({ [id]: { value: { value: r.value } } })));
      }
    }
    const rows = [];
    const trashedRows = [];
    const unreadableRows = [];
    for (const id of all.ids) {
      const row = unwrap(rowMap[id]);
      if (!row) {
        unreadableRows.push(id);
        continue;
      }
      if (row.alive === false) {
        trashedRows.push(id);
        continue;
      }
      const entry = { id, properties: row.properties || {}, created_time: row.created_time, last_edited_time: row.last_edited_time };
      if (row.icon) entry.icon = row.icon;
      rows.push(entry);
    }

    // the rows each view shows, counted by Notion with the view's own filter, in this time zone
    const counts = {};
    for (const view of views) {
      const query = view.query2 || view.query || {};
      const shown = await queryRows(api, collectionId, view.id, spaceId, { filter: query.filter, sort: query.sort }, timeZone);
      counts[view.id] = { name: view.name || '', count: shown.ids.length };
    }

    const templateIds = (collection.template_pages || []).map(uuid);
    const templates = [];
    for (const id of templateIds) templates.push(await captureTemplate(api, id, spaceId));
    const defaultTemplate = findDefaultTemplate(collection, block, views, templateIds);

    log(blockId + ': ' + rows.length + ' rows' + (unreadableRows.length ? ' (' + unreadableRows.length + ' more not readable)' : '') + ', ' + views.length + ' views, ' + templates.length + ' template(s)' + (defaultTemplate ? ', default ' + defaultTemplate : ''));
    return {
      name: collectionId + '.json',
      data: {
        format: FORMAT,
        capturedAt: new Date().toISOString(),
        timeZone,
        block,
        collection,
        views,
        rows,
        rowTotal: all.ids.length,
        trashedRows,
        unreadableRows,
        counts,
        templates,
        ...(defaultTemplate ? { defaultTemplate } : {}),
      },
    };
  }

  /**
   * Every block reachable from `roots` through `content`, added to `blocks` by id, and the database blocks among them.
   * Unlike `discover`, nothing is skipped: pages, their blocks, child pages and database blocks are all kept (a database
   * block has no `content`; its rows are read by `captureDatabase`). A block that cannot be read is listed in `unreadable`.
   */
  async function walkBlocks(api, roots, spaceId, blocks, log) {
    const databases = [];
    const unreadable = [];
    let level = roots.map(uuid).filter((id) => !blocks[id]);
    const seen = new Set(level);
    while (level.length) {
      const next = [];
      for (let i = 0; i < level.length; i += 100) {
        const batch = level.slice(i, i + 100);
        const records = await syncRecords(api, 'block', batch, spaceId);
        for (const id of batch) {
          const record = records[id];
          if (!record) {
            unreadable.push(id);
            continue;
          }
          const block = record.value;
          blocks[id] = block;
          if (block.alive === false) continue;
          if (BLOCK_DATABASE_TYPES.includes(block.type)) databases.push(id);
          for (const child of block.content || []) {
            if (!seen.has(child) && !blocks[child]) {
              seen.add(child);
              next.push(child);
            }
          }
        }
      }
      level = next;
      log('read ' + Object.keys(blocks).length + ' block(s)');
    }
    return { databases, unreadable };
  }

  /**
   * The pages of the sidebar's Private and workspace sections of the signed-in user's space: `space.pages` and the
   * space view's `private_pages`, alive, without Notion's own Home page, in the order the sidebar sorts them by hand
   * (`shared_pages_manual_sort`, seen 2026-11-19 to match the sidebar), then any other in the order Notion lists them.
   * `spaceId` picks the space when the user has several; otherwise the one space whose record `getSpaces` returns.
   */
  async function workspaceRoots(api, spaceId) {
    const answer = await api('getSpaces', {});
    const recordMap = Object.values(answer)[0] || {};
    const spaces = Object.values(recordMap.space || {}).map(unwrap).filter(Boolean);
    const space = spaceId ? spaces.find((s) => s.id === spaceId) : spaces[0];
    if (!space) throw new Error('no readable space' + (spaceId ? ' ' + spaceId : ''));
    const view = Object.values(recordMap.space_view || {}).map(unwrap).find((v) => v && v.space_id === space.id && v.private_pages);
    const listed = (space.pages || []).concat((view && view.private_pages) || []);
    const sorted = ((view && view.shared_pages_manual_sort) || []).filter((id) => listed.includes(id));
    const ids = [];
    for (const id of sorted.concat(listed)) if (!ids.includes(id)) ids.push(id);
    const records = await syncRecords(api, 'block', ids, space.id);
    const roots = ids.filter((id) => records[id] && records[id].value.alive !== false && records[id].value.type !== 'personal_home_page');
    // a sidebar page Notion does not answer for is reported, never dropped in silence
    const unreadable = ids.filter((id) => !records[id]);
    return { spaceId: space.id, spaceName: space.name || '', roots, unreadable };
  }

  /** The file a block or a page shows, as Notion stores it: an `attachment:` id or an `https://` address of its own. */
  function fileSources(blocks) {
    const out = [];
    for (const [id, block] of Object.entries(blocks)) {
      if (block.alive === false) continue;
      const sources = [];
      if (FILE_BLOCK_TYPES.includes(block.type)) {
        const source = block.properties && block.properties.source && block.properties.source[0] && block.properties.source[0][0];
        if (source) sources.push(source);
      }
      const format = block.format || {};
      for (const key of ['page_cover', 'page_icon']) {
        const value = format[key];
        if (typeof value === 'string' && /^(attachment:|https:\/\/(prod-files-secure|s3[.-]|file\.notion\.so))/.test(value)) sources.push(value);
      }
      for (const url of sources) if (/^attachment:|^https:\/\/(prod-files-secure|s3[.-]|file\.notion\.so)/.test(url)) out.push({ block: id, url });
    }
    return out;
  }

  /**
   * Signed, short-lived addresses for `files` (`getSignedFileUrls`), in batches. A batch Notion refuses is asked again
   * one file at a time; a file it will not sign gets `error` and no `signed`, and the importer reports it.
   */
  async function signFiles(api, files, spaceId) {
    const ask = (batch) =>
      api('getSignedFileUrls', { urls: batch.map((f) => ({ url: f.url, permissionRecord: { table: 'block', id: f.block, spaceId } })) });
    for (let i = 0; i < files.length; i += 50) {
      const batch = files.slice(i, i + 50);
      try {
        (await ask(batch)).signedUrls.forEach((signed, n) => {
          if (signed) batch[n].signed = signed;
        });
      } catch (_) {
        for (const file of batch) {
          try {
            const signed = (await ask([file])).signedUrls[0];
            if (signed) file.signed = signed;
          } catch (error) {
            file.error = String(error && error.message ? error.message : error).slice(0, 300);
          }
        }
      }
    }
    return files;
  }

  /**
   * The whole workspace, for an import that needs no export: every database (as `captureDatabase` gives it) and one
   * `pages.json` with every block of every page, database row and template below the roots, the roots in sidebar
   * order, the ids of pages, rows and blocks Notion would not return (`unreadable`, sidebar pages among them), and each
   * stored file with a signed address to fetch it by (valid for a short time).
   */
  async function captureWorkspace(api, opts, timeZone, log) {
    const found = opts.roots && opts.roots.length ? { spaceId: opts.spaceId || null, spaceName: '', roots: opts.roots.map(uuid) } : await workspaceRoots(api, opts.spaceId);
    const blocks = {};
    const files = [];
    const failed = [];
    const unreadable = (found.unreadable || []).slice();
    const done = new Set();
    let pending = found.roots.slice();
    while (pending.length) {
      const walked = await walkBlocks(api, pending, found.spaceId, blocks, log);
      unreadable.push(...walked.unreadable);
      pending = [];
      for (const id of walked.databases) {
        if (done.has(id)) continue;
        done.add(id);
        try {
          const file = await captureDatabase(api, id, timeZone, log);
          files.push(file);
          unreadable.push(...file.data.unreadableRows);
          // a row is a page: its blocks, child pages and inline databases are walked like any other page's
          pending.push(...file.data.rows.map((row) => row.id));
          for (const template of file.data.templates) Object.assign(blocks, { [template.id]: template.block }, template.blocks);
        } catch (error) {
          failed.push({ id, error: String(error && error.message ? error.message : error) });
          log('FAILED ' + id + ': ' + failed[failed.length - 1].error);
        }
      }
    }
    const spaceId = found.spaceId || (Object.values(blocks)[0] || {}).space_id || null;
    const stored = await signFiles(api, fileSources(blocks), spaceId);
    files.push({
      name: 'pages.json',
      data: { format: PAGES_FORMAT, capturedAt: new Date().toISOString(), timeZone, spaceId, spaceName: found.spaceName, roots: found.roots, unreadable, blocks, files: stored },
    });
    log('workspace: ' + found.roots.length + ' root(s), ' + Object.keys(blocks).length + ' block(s), ' + (files.length - 1) + ' database(s), ' + stored.length + ' file(s)');
    return { files, failed, unreadable };
  }

  /** Saves `text` as a file through a Blob anchor, the one way a page hands a file to the user. */
  function downloadFile(name, text) {
    const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = name;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  }

  /**
   * @param {object} options
   * @param {string[]} [options.databases]  block ids of databases
   * @param {string} [options.root]         a page id: every database below it is captured
   * @param {boolean} [options.workspace]   every page of the workspace with its blocks, and every database (pages.json)
   * @param {string[]} [options.roots]      with `workspace`: these pages instead of the sidebar's
   * @param {string} [options.spaceId]      with `workspace`: the space, when the user has several
   * @param {boolean} [options.download]    default true; false returns the files without saving them
   * @param {function} [options.fetch]      for tests
   * @param {function} [options.save]       for tests: (name, text) => void
   * @param {string} [options.timeZone]     default: this browser's
   * @returns {Promise<{files: {name: string, data: object}[], failed: {id: string, error: string}[], unreadable: string[]}>}
   */
  async function basaNotionCapture(options) {
    const opts = options || {};
    const log = (message) => console.log('[basa capture] ' + message);
    const api = makeApi(opts.fetch || ((url, init) => fetch(url, init)));
    const timeZone = opts.timeZone || Intl.DateTimeFormat().resolvedOptions().timeZone;
    const save = opts.save || downloadFile;
    if (opts.workspace) {
      const result = await captureWorkspace(api, opts, timeZone, log);
      if (opts.download !== false) {
        for (const file of result.files) {
          save(file.name, JSON.stringify(file.data));
          await sleep(400);
        }
      }
      return result;
    }
    let ids = (opts.databases || []).map(uuid);
    let unreadable = [];
    if (opts.root) {
      const walked = await discover(api, opts.root, log);
      unreadable = walked.unreadable;
      for (const id of walked.found) if (!ids.includes(id)) ids.push(id);
    }
    if (!ids.length) throw new Error('give databases: [block ids], root: page id, or workspace: true (and found none)');

    const files = [];
    const failed = [];
    for (const id of ids) {
      try {
        const file = await captureDatabase(api, id, timeZone, log);
        files.push(file);
        unreadable.push(...file.data.unreadableRows);
        if (opts.download !== false) {
          save(file.name, JSON.stringify(file.data));
          await sleep(400); // a browser asks before it saves several files at once; give it a beat each
        }
      } catch (error) {
        failed.push({ id, error: String(error && error.message ? error.message : error) });
        log('FAILED ' + id + ': ' + failed[failed.length - 1].error);
      }
    }
    log('done: ' + files.length + ' file(s), ' + failed.length + ' failed, ' + unreadable.length + ' block(s) or row(s) not readable');
    return { files, failed, unreadable };
  }

  if (typeof module !== 'undefined' && module.exports) module.exports = { basaNotionCapture, uuid, unwrap };
  if (typeof window !== 'undefined') window.basaNotionCapture = basaNotionCapture;
})();
