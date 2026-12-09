// Replay recorded database probe observations.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { gunzipSync } from 'node:zlib';
import * as core from '../core.ts';

const probes = process.env.DATABASE_PROBES_DIR;
const wasm = process.env.BASA_WASM ?? new URL('../../../../target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm', import.meta.url);
const fixture = async (filename) => {
  const bytes = await readFile(join(probes, filename));
  return JSON.parse((filename.endsWith('.gz') ? gunzipSync(bytes) : bytes).toString());
};
await core.initCore(await readFile(wasm));

const state = { pages: {}, docs: {} };
const scope = { state, databaseId: 'db' };
const prop = (id, type = 'date') => ({ id, type, name: id, options: [] });
const view = (fields = {}) => ({ id: 'v', type: 'table', name: 'V', hidden: [], filters: [], sorts: [], groupBy: null, dateProp: null, ...fields });
let sequence = 0;
const newId = () => `a4probe${String(++sequence).padStart(9, '0')}`;
const stateFor = (database) => ({ pages: { db: { id: 'db', kind: 'database', database } }, docs: {} });
const compact = ({ day, days, label }) => [day, days, label];
const compare = (title, records, evaluate, expectation = ({ r }) => r) => {
  for (const [i, row] of records.entries()) assert.deepEqual(evaluate(row), expectation(row), `${title} case ${i}`);
  console.log(`${title}: ${records.length} matched`);
};

const tzFile = process.argv[2];
if (tzFile) {
  const { rows, near } = await fixture(tzFile);
  const created = prop('created', 'created');
  const database = { properties: [created], views: [] };
  const start = view({ dateProp: created.id });
  const samples = [...rows, ...near];
  for (let i = 0; i < samples.length; i += 250) {
    const sample = samples.slice(i, i + 250);
    const inputs = sample.map(({ ms, off }, n) => {
      assert.equal(0 - new Date(ms).getTimezoneOffset(), typeof off === 'number' ? off : 0, `${process.env.TZ} offset for ${ms}`);
      return { id: `r${n}`, createdAt: ms };
    });
    const { bars, undated } = core.timelineBars(scope, database, start, inputs, '2026-11-10');
    assert.equal(undated.length, 0);
    assert.deepEqual(bars.map(({ span }) => span), sample.map(({ r }) => r), `${process.env.TZ} at sample ${i}`);
    assert.equal(bars.at(-1).row, inputs.at(-1));
  }
  console.log(`${process.env.TZ}: ${samples.length} created timestamps matched`);
  process.exit(0);
}

const timeline = await fixture('p_timeline_rand.json.gz');
compare('unitStart through the first tick', timeline.unitStart, ({ d, z }) => core.axisOf(d, d, z, 'en').ticks[0].day);
compare('axisRange', timeline.axisRange, ({ spans, today, z }) => core.axisRange(spans, today, z));
compare('axisOf', timeline.axisOf, ({ first, last, z }) => {
  const { ticks, groups, truncated } = core.axisOf(first, last, z, 'en');
  return { ticks: ticks.map(compact), groups: groups.map(compact), truncated };
}, ({ ticks, groups, truncated }) => ({ ticks, groups, truncated }));
compare('openingScroll', timeline.opening, ({ spans, today, first, z, visible }) => core.openingScroll(spans, today, first, z, visible));
compare('daysFor', timeline.daysFor, ({ dx, z }) => core.daysFor(dx, z), ({ r }) => r?.$ === '-0' ? 0 : r);
compare('dragSpan', timeline.drag, ({ sp, mode, d }) => core.dragSpan(sp, mode, d));
compare('clampSpan', timeline.clamp, ({ sp, f, l }) => core.clampSpan(sp, f, l));
compare('spanValues through dropCommand', timeline.spanValues, ({ sp, hasEnd }) => core.dropCommand('r', sp, prop('s'), hasEnd ? prop('e') : null, 7).values);
compare('dayKey', timeline.dayKey, ({ d }) => core.dayKey(d));
compare('dayNumber', timeline.dayNumber, ({ k }) => core.dayNumber(k));

// Use the writer's fitted bounds directly rather than scanning millions of candidate pads.
const padding = await fixture('p_timeline_f.json');
const thresholds = await fixture('p_timeline_g.json');
const caps = await fixture('p_timeline_k.json');
const unit = (d, z) => core.axisOf(d, d, z, 'en').ticks[0];
const window = ({ first, last }) => ({ first, last, days: last - first + 1 });
const one = (d) => ({ start: d, end: d });
for (const zoom of core.ZOOMS) {
  const { padBefore: [before], padAfter: [after] } = padding[zoom];
  for (let d = core.dayNumber('2025-01-01'); d < core.dayNumber('2028-06-01'); d++) {
    const last = unit(d + after, zoom);
    assert.deepEqual(core.axisRange([one(d)], d, zoom), {
      first: unit(d - before, zoom).day, last: last.day + last.days - 1, clamped: false,
    }, `${zoom} padding on day ${d}`);
  }
  for (const c of thresholds[zoom].rows) {
    const today = core.dayNumber(c.today);
    const shorter = core.axisRange([{ start: today - c.firstClampedBefore + 1, end: today }], today, zoom);
    const larger = core.axisRange([{ start: today - c.firstClampedBefore, end: today }], today, zoom);
    const after = core.axisRange([{ start: today, end: today + c.firstClampedAfter - 1 }], today, zoom);
    assert.equal(shorter.clamped, false);
    assert.equal(larger.clamped, true);
    assert.equal(after.clamped, false);
    assert.equal(core.axisRange([{ start: today, end: today + c.firstClampedAfter }], today, zoom).clamped, true);
    assert.deepEqual(window(shorter), c.unclampedMax);
    assert.deepEqual(window(larger), c.clampedWindow);
    assert.deepEqual(window(after), c.unclampedMaxAfter);
  }
  for (const c of caps[zoom]) {
    const first = core.dayNumber(c.first), last = core.dayNumber(c.maxLast);
    const axis = core.axisOf(first, last, zoom, 'en');
    const tick = axis.ticks.at(-1);
    assert.equal(axis.truncated, false);
    assert.equal(last - first + 1, c.rawDays);
    assert.equal(axis.ticks.length, c.ticks);
    assert.deepEqual([core.dayKey(tick.day), tick.days], c.lastTick);
    assert.equal(core.axisOf(first, last + 1, zoom, 'en').truncated, true);
  }
}
console.log('Recorded padding, clamp thresholds and independent tick caps matched');

// PropValue is typed at the boundary. A raw invalid cell becomes null; a list of
// numbers is not a PropValue, but contributes the same first cell as a number.
// The Rust replay covers the untouched, raw inputs to span_of as well.
const typedCell = (cell) => {
  if (Array.isArray(cell)) return cell.every((item) => typeof item === 'string') ? cell : typedCell(cell[0]);
  return ['number', 'string', 'boolean'].includes(typeof cell) ? cell : null;
};
const spanCases = (cases, label, expected) => {
  const database = { properties: [prop('s'), prop('e')], views: [] };
  for (const hasEnd of [false, true]) {
    const config = view({ dateProp: 's', endProp: hasEnd ? 'e' : undefined });
    const group = cases.filter(({ has }) => has === hasEnd);
    for (let i = 0; i < group.length; i += 250) {
      const batch = group.slice(i, i + 250);
      const inputs = batch.map(({ sv, ev, s, e }, n) => ({ id: `r${n}`, properties: { s: typedCell(sv ?? s), e: typedCell(ev ?? e) } }));
      const bars = core.timelineBars(scope, database, config, inputs, '2026-11-10').bars;
      const spans = new Map(bars.map(({ row, span }) => [row.id, span]));
      assert.deepEqual(inputs.map(({ id }) => spans.get(id) ?? null), batch.map(expected), `${label} end=${hasEnd} offset=${i}`);
    }
  }
  console.log(`${label}: ${cases.length} checked`);
};
assert.equal(new Date('2026-11-10T00:00:00Z').getTimezoneOffset(), 0, 'set TZ=UTC for the primary replay');
spanCases(timeline.spanOf, 'random spanOf through timelineBars', ({ r }) => r);
const utc = await fixture('p_timeline_a.UTC.json');
assert.deepEqual(utc.constants, { ZOOMS: core.ZOOMS, DEFAULT_ZOOM: core.DEFAULT_ZOOM, DAY_WIDTH: core.DAY_WIDTH, MAX_TICKS: core.MAX_TICKS });
compare('UTC dayNumber examples', Object.entries(utc.dayNumber), ([k]) => core.dayNumber(k), ([, result]) => result.ok);
for (const [key, result] of Object.entries(utc.dayKey)) {
  const d = Number(key);
  if (!Number.isInteger(d)) assert.throws(() => core.dayKey(d), { message: 'argument 0 must be an integer' });
  else if (result.throws) assert.throws(() => core.dayKey(d), { message: result.throws });
  else assert.equal(core.dayKey(d), result.ok, key);
}
let roundtripMisses = 0;
for (let d = -719162; d <= 2932896; d += 997) if (core.dayNumber(core.dayKey(d)) !== d) roundtripMisses++;
assert.equal(roundtripMisses, utc.roundtripMisses);
spanCases(utc.spanOf, 'UTC spanOf matrix through timelineBars', ({ r }) => r.ok?.start?.$ === 'NaN' ? null : r.ok);
const changedMoments = new Map([
  [8640000000000001, null], [-62135596800000, -719162], [-62135596800001, -719163],
  [-0.5, -1], // the contract's f64 floor, before ECMAScript Date would TimeClip the input
]);
const cases = utc.spanOfMillis.flatMap(({ ms, r, endMs }) => {
  if (!changedMoments.has(ms)) return [{ sv: ms, has: false, r }, { sv: '2026-11-10', ev: ms, has: true, r: endMs }];
  const day = changedMoments.get(ms);
  return [{ sv: ms, has: false, r: { ok: day === null ? null : { start: day, end: day } } },
    { sv: '2026-11-10', ev: ms, has: true, r: { ok: { start: 20767, end: Math.max(day ?? 20767, 20767) } } }];
});
spanCases(cases, 'UTC moment examples through timelineBars', ({ r }) => r.ok);

const cols = await fixture('p_viewcols_rand.json.gz');
const clean = (v) => {
  if (!v || v.groupHidden?.length !== 0) return v;
  const { groupHidden, ...rest } = v;
  return rest;
};
compare('shown and hidden', cols.shown, ({ db, view }) => [core.shownIds(db, view), core.hiddenProps(db, view).map((p) => p.id)], ({ ids, hidden }) => [ids, hidden]);
compare('toggleShown', cols.toggle, ({ db, view, pid }) => core.toggleShown(db, view, pid), ({ r }) => clean(r));
compare('moveShown', cols.move, ({ db, view, pid, anchor }) => core.moveShown(db, view, pid, anchor), ({ r }) => clean(r));
compare('withAdded through insertion plan', cols.added, ({ view, pid, anchor }) => {
  const state = stateFor({ properties: [], views: [view] });
  return core.planInsertProperty(state, 'db', prop(pid, 'text'), anchor ?? { id: '\0', side: 'before' }, 'v', newId, 7).commands[0].database.views[0];
}, ({ r }) => clean(r));
compare('withoutProp through removal plan', cols.without, ({ view, pid }) => {
  const state = stateFor({ properties: [prop(pid, 'text')], views: [view] });
  return core.planRemoveProperty(state, 'db', pid, newId, 7).commands[0].database.views[0];
}, ({ r }) => clean(r));
compare('reorderGroups', cols.reorder, ({ keys, key, anchor }) => core.reorderGroups(keys, key, anchor));
compare('toggleGroupHidden', cols.group, ({ view, key }) => core.toggleGroupHidden(view, key));
compare('frozenCount', cols.frozen, ({ frozen, shown }) => core.frozenCount({ frozen }, shown));

const fixtureState = stateFor({ properties: [], views: [] });
fixtureState.pages.tpl = { id: 'tpl', extra: { templateFor: 'db' } };
const created = [
  core.planCreateRow(fixtureState, 'db', {}, '', newId, 7),
  core.planCreateRowFromTemplate(fixtureState, 'db', 'tpl', {}, newId, 7, 0),
  core.planCreateTemplate(fixtureState, 'db', newId, 7),
];
for (const { id, commands } of created) {
  assert.match(id, /^[A-Za-z0-9_-]{16}$/);
  assert.equal(commands[0].id, id);
}
assert.equal(new Set(created.map(({ id }) => id)).size, 3);
assert.equal(core.dateKey(new Date(2026, 10, 5, 23, 59)), '2026-11-05');
assert.equal(core.dateKey(new Date(2026, 0, 1, 0, 0)), '2026-01-01');
for (const TZ of ['America/New_York', 'Asia/Seoul', 'Europe/London', 'Australia/Lord_Howe']) {
  const file = `p_timeline_tz.${TZ.replace('/', '_')}.json`;
  const result = spawnSync(process.execPath, [import.meta.filename, file], { env: { ...process.env, TZ }, stdio: 'inherit' });
  assert.equal(result.status, 0, `${TZ} replay: ${result.error ?? result.signal ?? ''}`);
}
