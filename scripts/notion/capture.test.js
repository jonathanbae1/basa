/* Tests capture.js against a mocked Notion API: `node scripts/notion/capture.test.js`. */
'use strict';
const assert = require('node:assert/strict');
const { basaNotionCapture, uuid, unwrap } = require('./capture.js');

const SPACE = '11111111-1111-4111-8111-111111111111';
const DB = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
const COLL = 'cccccccc-cccc-4ccc-8ccc-cccccccccccc';
const V1 = 'v1111111-1111-4111-8111-111111111111'.replace('v', '1');
const V2 = '22222222-2222-4222-8222-222222222222';
const ROOT = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';
const CHILD = 'dddddddd-dddd-4ddd-8ddd-dddddddddddd';
const PRIVATE = 'eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee';
const COLUMN = '99999999-9999-4999-8999-999999999999';
const TEXT = '88888888-8888-4888-8888-888888888888';
const TPL = '77777777-7777-4777-8777-777777777777';
const TPL_TOGGLE = '66666666-6666-4666-8666-666666666666';
const TPL_TEXT = '55555555-5555-4555-8555-555555555555';
const TPL_INNER = '44444444-4444-4444-8444-444444444444';
const TPL_PRIVATE = '33333333-3333-4333-8333-333333333333';
const ROW_IDS = ['r0000001-0000-4000-8000-000000000001', 'r0000002-0000-4000-8000-000000000002', 'r0000003-0000-4000-8000-000000000003'].map((s) => s.replace('r', '3'));

const wrap = (value) => ({ spaceId: SPACE, value: { value, role: 'reader' } });
const blockDb = { id: DB, type: 'collection_view', collection_id: COLL, view_ids: [V1, V2], parent_table: 'block', alive: true };
const rowBlock = (id, title) => ({ id, type: 'page', parent_table: 'collection', alive: true, properties: { title: [[title]] }, created_time: 1, last_edited_time: 2 });
const views = {
  [V1]: { id: V1, type: 'table', name: 'All', query2: { sort: [{ property: 'title', direction: 'ascending' }] } },
  [V2]: { id: V2, type: 'board', name: 'Only A', query2: { filter: { operator: 'and', filters: [{ property: 'title', filter: { operator: 'string_is', value: { type: 'exact', value: 'A' } } }] } } },
};
const titles = ['A', 'B', 'C'];
const TRASHED = '34343434-3434-4434-8434-343434343434';

function server({ rateLimitFirst = false, pageSize = 2, templates = [TPL], collectionFormat, extraRows = [] } = {}) {
  const calls = [];
  let limited = rateLimitFirst;
  const json = (status, body) => ({ status, json: async () => body });
  const fetch = async (url, init) => {
    const name = url.replace('/api/v3/', '');
    const body = JSON.parse(init.body);
    calls.push({ name, body });
    if (limited) {
      limited = false;
      return json(429, {});
    }
    if (name === 'syncRecordValuesMain') {
      const recordMap = { __version__: 3 };
      for (const { pointer } of body.requests) {
        const table = pointer.table;
        const id = pointer.id;
        if (table === 'block' && id === DB) (recordMap.block ||= {})[id] = pointer.spaceId ? wrap(blockDb) : wrap(blockDb);
        else if (table === 'block' && id === PRIVATE) (recordMap.block ||= {})[id] = { spaceId: SPACE, value: { role: 'none' } };
        else if (table === 'block' && id === ROOT) (recordMap.block ||= {})[id] = wrap({ id: ROOT, type: 'page', parent_table: 'space', alive: true, content: [CHILD, PRIVATE, TEXT] });
        else if (table === 'block' && id === CHILD) (recordMap.block ||= {})[id] = wrap({ id: CHILD, type: 'page', parent_table: 'block', alive: true, content: [COLUMN] });
        else if (table === 'block' && id === COLUMN) (recordMap.block ||= {})[id] = wrap({ id: COLUMN, type: 'column_list', parent_table: 'block', alive: true, content: [DB] });
        else if (table === 'block' && id === TEXT) (recordMap.block ||= {})[id] = wrap({ id: TEXT, type: 'text', parent_table: 'block', alive: true });
        else if (table === 'collection' && id === COLL) (recordMap.collection ||= {})[id] = wrap({ id: COLL, name: [['Things']], schema: { title: { name: 'Name', type: 'title' } }, template_pages: templates, ...(collectionFormat ? { format: collectionFormat } : {}) });
        else if (table === 'block' && id === TPL) (recordMap.block ||= {})[id] = wrap({ id: TPL, type: 'page', parent_table: 'collection', alive: true, properties: { title: [['Weekly']] }, content: [TPL_TEXT, TPL_TOGGLE, TPL_PRIVATE] });
        else if (table === 'block' && id === TPL_TEXT) (recordMap.block ||= {})[id] = wrap({ id: TPL_TEXT, type: 'text', parent_table: 'block', alive: true, properties: { title: [['Plan the week']] } });
        else if (table === 'block' && id === TPL_TOGGLE) (recordMap.block ||= {})[id] = wrap({ id: TPL_TOGGLE, type: 'toggle', parent_table: 'block', alive: true, properties: { title: [['More']] }, content: [TPL_INNER] });
        else if (table === 'block' && id === TPL_INNER) (recordMap.block ||= {})[id] = wrap({ id: TPL_INNER, type: 'to_do', parent_table: 'block', alive: true, properties: { title: [['Inbox zero']], checked: [['Yes']] } });
        else if (table === 'block' && id === TPL_PRIVATE) (recordMap.block ||= {})[id] = { spaceId: SPACE, value: { role: 'none' } };
        else if (table === 'collection_view' && views[id]) (recordMap.collection_view ||= {})[id] = wrap(views[id]);
        else if (table === 'block' && titles[ROW_IDS.indexOf(id)]) (recordMap.block ||= {})[id] = wrap(rowBlock(id, titles[ROW_IDS.indexOf(id)]));
      }
      return json(200, { recordMap });
    }
    if (name === 'loadCachedPageChunkV2') {
      const id = body.page.id;
      const block = {};
      if (id === ROOT) {
        block[ROOT] = wrap({ id: ROOT, type: 'page', parent_table: 'space', alive: true });
        block[CHILD] = wrap({ id: CHILD, type: 'page', parent_table: 'block', alive: true });
        block[PRIVATE] = { spaceId: SPACE, value: { role: 'none' } };
        block['ffffffff-ffff-4fff-8fff-ffffffffffff'] = wrap({ id: 'ffffffff-ffff-4fff-8fff-ffffffffffff', type: 'page', parent_table: 'collection', alive: true });
      } else if (id === CHILD) {
        block[CHILD] = wrap({ id: CHILD, type: 'page', parent_table: 'block', alive: true });
        block[DB] = wrap(blockDb);
      }
      return json(200, { cursors: [], spaceId: SPACE, recordMap: { block } });
    }
    if (name === 'queryCollection') {
      const view = views[body.collectionView.id];
      const filtered = body.loader.filter && body.loader.filter.filters.length ? ['A'] : titles;
      const limit = body.loader.reducers.collection_group_results.limit;
      const ids = ROW_IDS.filter((_, i) => filtered.includes(titles[i])).slice(0, limit);
      const block = {};
      if (filtered === titles) {
        ids.push(...extraRows);
        if (extraRows.includes(TRASHED)) block[TRASHED] = wrap({ ...rowBlock(TRASHED, 'Gone'), alive: false });
      }
      // the rows come back in the recordMap, except one that has to be fetched by id
      for (const id of ids.slice(0, 2)) block[id] = wrap(rowBlock(id, titles[ROW_IDS.indexOf(id)]));
      assert.equal(body.loader.userTimeZone, 'Asia/Seoul');
      assert.ok(view);
      return json(200, { result: { reducerResults: { collection_group_results: { type: 'results', blockIds: ids, hasMore: false } } }, recordMap: { block } });
    }
    if (name === 'getSpaces') {
      // the sidebar lists ROOT and a page only the sidebar names, which Notion will not return
      const LOST = '12121212-1212-4212-8212-121212121212';
      return json(200, { user: {
        space: { [SPACE]: wrap({ id: SPACE, name: 'Mine', pages: [ROOT] }) },
        space_view: { sv: wrap({ id: 'sv', space_id: SPACE, private_pages: [LOST], shared_pages_manual_sort: [] }) },
      } });
    }
    return json(404, {});
  };
  return { fetch, calls };
}

async function main() {
  assert.equal(uuid('EBC66A074AFB464DA107E1F5D026878B'), 'ebc66a07-4afb-464d-a107-e1f5d026878b');
  assert.throws(() => uuid('nope'));
  assert.equal(unwrap({ value: { value: { id: 'x' }, role: 'r' } }).id, 'x');
  assert.equal(unwrap({ value: { role: 'none' } }), null);

  // by database id, a rate limit on the first call is retried
  const saved = [];
  let s = server({ rateLimitFirst: true });
  let r = await basaNotionCapture({ databases: [DB.replace(/-/g, '')], fetch: s.fetch, timeZone: 'Asia/Seoul', save: (n, t) => saved.push([n, t]) });
  assert.deepEqual(r.failed, []);
  assert.equal(r.files.length, 1);
  assert.equal(r.files[0].name, COLL + '.json');
  const data = r.files[0].data;
  assert.equal(data.format, 'basa-notion-capture/1');
  assert.equal(data.block.type, 'collection_view');
  assert.equal(data.collection.id, COLL);
  assert.deepEqual(data.views.map((v) => v.id), [V1, V2]);
  assert.deepEqual(data.rows.map((x) => x.properties.title[0][0]), ['A', 'B', 'C']);
  assert.equal(data.rowTotal, 3);
  assert.deepEqual([data.trashedRows, data.unreadableRows], [[], []]);
  assert.equal(data.rows[0].created_time, 1);
  assert.equal(data.rows[0].last_edited_time, 2);
  assert.deepEqual(data.counts, { [V1]: { name: 'All', count: 3 }, [V2]: { name: 'Only A', count: 1 } });
  assert.equal(saved.length, 1, 'one download per database');
  assert.equal(saved[0][0], COLL + '.json');
  assert.deepEqual(JSON.parse(saved[0][1]).counts, data.counts);

  // the filter that counts a view is the view's own, and the rows are asked with the filter cleared
  const queries = s.calls.filter((c) => c.name === 'queryCollection').map((c) => c.body.loader.filter);
  assert.deepEqual(queries[0], { operator: 'and', filters: [] });
  assert.equal(queries[2].filters[0].filter.operator, 'string_is');

  // download: false saves nothing
  s = server();
  const quiet = [];
  r = await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul', save: () => quiet.push(1) });
  assert.equal(quiet.length, 0);
  assert.equal(r.files.length, 1);

  // a row Notion lists and does not return, and one in its trash, are accounted for and never dropped in silence
  for (const how of [{ databases: [DB] }, { workspace: true }]) {
    s = server({ extraRows: [PRIVATE, TRASHED] });
    r = await basaNotionCapture({ ...how, download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
    const partial = r.files[0].data;
    assert.equal(partial.rowTotal, 5);
    assert.equal(partial.rows.length, 3);
    assert.deepEqual([partial.trashedRows, partial.unreadableRows], [[TRASHED], [PRIVATE]]);
    assert.ok(r.unreadable.includes(PRIVATE));
    if (how.workspace) assert.ok(r.files.find((f) => f.name === 'pages.json').data.unreadable.includes(PRIVATE));
  }

  // by root page: the database below the child page is found, an unreadable block and a row page are not followed
  s = server();
  r = await basaNotionCapture({ root: ROOT, fetch: s.fetch, timeZone: 'Asia/Seoul', save: () => {} });
  assert.deepEqual(r.failed, []);
  assert.equal(r.files.length, 1);
  assert.ok(r.unreadable.includes(PRIVATE));
  // the walk reads blocks level by level and follows content: the database sits inside a column of the child page
  const walked = s.calls.filter((c) => c.name === 'syncRecordValuesMain' && c.body.requests.some((q) => q.pointer.id === ROOT || q.pointer.id === CHILD || q.pointer.id === COLUMN)).length;
  assert.ok(walked >= 3, 'root, child page and column were read');
  assert.equal(s.calls.filter((c) => c.name === 'loadCachedPageChunkV2').length, 0, 'no page chunk call');

  // a block that is not readable fails by itself and does not stop the others
  s = server();
  r = await basaNotionCapture({ databases: [PRIVATE, DB], fetch: s.fetch, timeZone: 'Asia/Seoul', save: () => {} });
  assert.equal(r.failed.length, 1);
  assert.equal(r.failed[0].id, PRIVATE);
  assert.equal(r.files.length, 1);

  // templates: the page and every block below it, level by level through `content`; an unreadable descendant is left out
  assert.equal(data.templates.length, 1);
  const tpl = data.templates[0];
  assert.equal(tpl.id, TPL);
  assert.equal(tpl.block.properties.title[0][0], 'Weekly');
  assert.deepEqual(Object.keys(tpl.blocks).sort(), [TPL_INNER, TPL_TEXT, TPL_TOGGLE].sort());
  assert.equal(tpl.blocks[TPL_INNER].type, 'to_do', 'a block inside a toggle is reached');
  assert.equal(data.defaultTemplate, undefined, 'no default template named');
  s = server();
  await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
  const tplCalls = s.calls.filter((c) => c.name === 'syncRecordValuesMain' && c.body.requests.some((q) => q.pointer.id === TPL_INNER));
  assert.equal(tplCalls.length, 1);
  assert.ok(tplCalls[0].body.requests.every((q) => q.pointer.spaceId === SPACE), 'template blocks are asked in the database space');

  // a database without templates has an empty list
  s = server({ templates: [] });
  r = await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
  assert.deepEqual(r.files[0].data.templates, []);

  // a default template named in the collection's, the block's or a view's format is recorded, a stranger is not
  for (const place of ['collection', 'block', 'view']) {
    s = server({ collectionFormat: place === 'collection' ? { default_template: { id: TPL, table: 'block' } } : undefined });
    const viewsBefore = JSON.stringify(views);
    if (place === 'block') blockDb.format = { default_template: TPL.replace(/-/g, '') };
    if (place === 'view') views[V2].format = { default_template_id: TPL };
    r = await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
    assert.equal(r.files[0].data.defaultTemplate, TPL, 'default template from the ' + place);
    delete blockDb.format;
    delete views[V2].format;
    assert.equal(JSON.stringify(views), viewsBefore);
  }
  s = server({ collectionFormat: { default_template: ROOT } });
  r = await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
  assert.equal(r.files[0].data.defaultTemplate, undefined, 'a default that is not a captured template is ignored');

  // a template page that cannot be read fails its database, never a partial capture
  s = server({ templates: [PRIVATE] });
  r = await basaNotionCapture({ databases: [DB], download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
  assert.equal(r.files.length, 0);
  assert.match(r.failed[0].error, /template page is not readable/);

  // the whole workspace: a sidebar page Notion does not return is listed as unreadable, in the result and in pages.json
  s = server();
  r = await basaNotionCapture({ workspace: true, download: false, fetch: s.fetch, timeZone: 'Asia/Seoul' });
  const pagesFile = r.files.find((f) => f.name === 'pages.json').data;
  assert.deepEqual(pagesFile.roots, [ROOT]);
  const LOST = '12121212-1212-4212-8212-121212121212';
  assert.ok(r.unreadable.includes(LOST), JSON.stringify(r.unreadable));
  assert.ok(pagesFile.unreadable.includes(LOST));

  await assert.rejects(() => basaNotionCapture({}), /give databases/);
  console.log('capture.js: all checks passed');
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
