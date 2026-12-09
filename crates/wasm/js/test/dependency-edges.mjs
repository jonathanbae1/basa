import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { dependencyEdges, initCore } from '../core.ts';

test('dependencyEdges preserves detached and modified rows, duplicates and caller order', async () => {
  const wasm = process.env.BASA_WASM ?? new URL('../../../../target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm', import.meta.url);
  await initCore(await readFile(wasm));
  const database = {
    properties: [{ id: 'links', name: 'Blocked by', type: 'relation', relation: { database: 'db' } }],
    views: [], dependencies: 'links',
  };
  const a = { id: 'a', title: 'Alpha', parentId: 'db' };
  const b = { id: 'b', title: 'Beta', parentId: 'db', properties: { links: ['Alpha'] } };
  const state = { pages: { db: { id: 'db', kind: 'database', database }, a, b }, docs: {} };
  const detached = { id: 'z', properties: { links: ['Beta', 'Alpha', 'Alpha'] } };
  const modified = { ...b, properties: { links: ['Beta'] } };

  assert.deepEqual(dependencyEdges(state, database, [detached, b, a, modified, b]), [
    { from: 'b', to: 'z' }, { from: 'a', to: 'z' }, { from: 'a', to: 'z' },
    { from: 'a', to: 'b' }, { from: 'b', to: 'b' }, { from: 'a', to: 'b' },
  ]);
});
