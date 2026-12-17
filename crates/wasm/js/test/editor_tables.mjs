// Run with BASA_WASM set to the release-wasm build, or use the default target path.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import * as core from '../core.ts';

const root = new URL('../../../../', import.meta.url);
const fixture = async (name) => JSON.parse(await readFile(new URL(`spec/cases/editor/${name}.json`, root), 'utf8'));
await core.initCore(await readFile(process.env.BASA_WASM ?? new URL('target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm', root)));

const [catalog, texts] = await Promise.all([fixture('slash-items'), fixture('slash-texts')]);
const { titles, keywords } = texts;
const items = core.slashItems();
assert.deepEqual(items, catalog.items.map(({ blankOrder: _, ...item }) => item));
assert.equal(core.slashItems(), items);
assert.deepEqual(core.slashSearch('heading 2', titles, keywords), [
  { id: 'h2', section: null }, { id: 'toggleH2', section: null },
]);
assert.deepEqual(core.slashSearch('', titles, keywords), catalog.items
  .filter((item) => item.blankOrder != null)
  .sort((a, b) => a.blankOrder - b.blankOrder)
  .map(({ id, section }) => ({ id, section })));
assert.deepEqual(core.turnTargets()[4], {
  slashId: 'h4', titleKey: 'slash.items.h4.title', target: { kind: 'heading', level: 4 }, icon: 'Heading4',
});
assert.deepEqual(core.isTurnTarget({ kind: 'heading', level: 2 }), { kind: 'heading', level: 2 });
assert.deepEqual(core.isTurnTarget({ kind: 'toggle', level: 2 }), { kind: 'toggle' });
for (const input of [null, 'heading', { kind: 'heading', level: '2' }, { kind: 'heading', level: 2.1 }, { kind: 'callout' }]) {
  assert.equal(core.isTurnTarget(input), null);
}
assert.deepEqual(core.blockKind('listItem', 'orderedList', null), { kind: 'orderedList', level: null });
assert.deepEqual(core.blockKind('details', null, 3), { kind: 'toggle', level: 3 });
const menu = core.blockMenu({ nodeType: 'heading', level: 2, text: 'Title', counts: { words: 1, characters: 5 }, editedKnown: true });
assert.deepEqual(menu.surface.search, { key: 'editor.searchActions', params: null });
assert.equal(menu.entries[0].label.key, 'slash.items.h2.title');
assert.deepEqual(menu.entries[1].submenu.filter((entry) => entry.checked).map((entry) => entry.id), ['turnInto:h2']);
assert.deepEqual(menu.entries[2].submenu[2].label, { key: 'editor.colourText', params: { colour: 'colors.gray' } });
assert.deepEqual(menu.entries.at(-1), { edited: true, counts: { words: 1, characters: 5 } });
const grip = core.tableGripMenu('row', 0, 1, 1, false);
assert.equal(grip.surface.placement, 'right-start');
assert.deepEqual(grip.entries.filter((entry) => entry.disabled).map((entry) => entry.id), ['row:moveUp', 'row:moveDown', 'row:delete']);
assert.deepEqual(core.inlineToolbar()[9], { divider: true });
assert.deepEqual(core.inlineToolbar()[13].pressed, { heading: 2 });
assert.deepEqual(core.linkMenu().map((item) => item.id), ['preview', 'open', 'copy', 'edit', 'remove']);
assert.deepEqual(core.blockCounts(['한국어 문장 😀', 'two words']), { words: 5, characters: 17 });
assert.equal(core.resolveMediaPath('../a.png', 'Work/Notes/Plan.md', 'dotPrefixed'), 'Work/a.png');
assert.equal(core.vaultFileUrl('한글/파일.pdf'), 'basa://files/%ED%95%9C%EA%B8%80/%ED%8C%8C%EC%9D%BC.pdf');
assert.equal(core.mediaKind('a.Mp4'), 'video');
assert.equal(core.youtubeId('https://www.youtube.com/watch?v=aaaaaaaaaaa&v=bbbbbbbbbbb'), 'bbbbbbbbbbb');

function throws(call, prefix) {
  assert.throws(call, (error) => error instanceof core.CoreError && error.message.startsWith(prefix), prefix);
}
throws(() => core.slashSearch('', titles.slice(1), keywords), 'slashSearch: titles has 58 entries and keywords has 59; expected 59');
throws(() => core.blockCounts({}), 'argument 0 must be an array');
throws(() => core.mediaKind(null), 'argument 0 must be a string');
throws(() => core.tableGripMenu('other', 0, 1, 1, false), 'argument 0: unknown variant');
throws(() => core.tableGripMenu('row', -1, 1, 1, false), 'argument 1 must be a non-negative integer');
throws(() => core.resolveMediaPath('a', null, 'other'), 'argument 2: unknown variant');
throws(() => core.blockMenu({}), 'argument 0: missing field `nodeType`');
throws(() => core.vaultFileUrl('\ud800'), 'arguments are not JSON:');
console.log('editor exports: 14 exercised; JSON tables and boundary errors match');

// Exercise 1,905 observations through Rust itself, including twelve malformed-string
// rows whose lone surrogates can only be represented and rejected at the JS boundary.
const [media, extra, kinds] = await Promise.all([fixture('media-resolve'), fixture('media-resolve-extra'), fixture('media-kinds')]);
const mediaPages = { ...media.pages, ...extra.pages };
let checked = 0;
const path = (src, page, mode) => core.resolveMediaPath(src, mediaPages[page], mode);
function url(src, page, mode) {
  const resolved = path(src, page, mode);
  return resolved === null ? null : core.vaultFileUrl(resolved);
}
function checkUrl(src, page, mode, want) {
  if (want && typeof want === 'object') throws(() => url(src, page, mode), 'arguments are not JSON:');
  else assert.equal(url(src, page, mode), want, `${page} ${mode} ${JSON.stringify(src)}`);
}
for (const corpus of [media.audioUrl, extra.audioUrl.audio]) {
  for (const [page, rows] of Object.entries(corpus)) {
    for (const [src, want] of Object.entries(rows)) {
      checkUrl(src, page, 'any', want);
      checked++;
    }
  }
}
for (const [page, rows] of Object.entries(media.image)) {
  for (const [src, want] of Object.entries(rows)) {
    const resolved = path(src, page, 'dotPrefixed');
    if (src === '') {
      assert.equal(resolved, null);
      assert.equal(core.vaultFileUrl(''), want.img);
    } else if (want.html) {
      assert.equal(core.mediaKind(src), 'html');
      assert.equal(resolved, want.openPath);
    } else if (want.img !== null) {
      assert.notEqual(resolved, null);
      assert.ok(!['audio', 'video', 'html'].includes(core.mediaKind(src)));
      assert.equal(core.vaultFileUrl(resolved), want.img);
    } else if (want.remote === null) {
      // These observations report an A/V element instead of an image.
      assert.notEqual(resolved, null);
      assert.ok(['audio', 'video'].includes(core.mediaKind(src)));
    } else {
      assert.equal(resolved, null);
      assert.equal(want.loadButton, /^https:\/\//i.test(src));
    }
    checked++;
  }
}
for (const [page, rows] of Object.entries(extra.image)) {
  for (const [src, output] of Object.entries(rows)) {
    const want = output && (typeof output !== 'string' || output.startsWith('basa://files/')) ? output : null;
    checkUrl(src, page, 'dotPrefixed', want);
    checked++;
  }
}
for (const [src, want] of Object.entries(extra.edge)) {
  checkUrl(src, 'nested', 'dotPrefixed', want.img);
  checkUrl(src, 'nested', 'any', want.audio);
  checked++;
}
for (const [name, kind] of Object.entries(kinds.mediaKind)) {
  assert.equal(core.mediaKind(name), kind, name);
  checked++;
}
for (const [name, want] of Object.entries(extra.audioUrl.fileUrl)) {
  assert.equal(core.vaultFileUrl(name), want, name);
  checked++;
}
assert.equal(checked, 1905);
console.log(`media: checked ${checked}, mismatches 0`);
