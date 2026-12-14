// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { DAY_WIDTH } from '../../../core/database';
import { act, byLabel, byText, change, click, cleanup, createElement, lastDatabase, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';
import { preloadOverlays } from '../lazyOverlay';

await preloadOverlays();

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const start: PropDef = { id: 'start', name: 'Start', type: 'date', options: [] };
const finish: PropDef = { id: 'end', name: 'End', type: 'date', options: [] };
const computed: PropDef = { id: 'due', name: 'Due', type: 'formula', options: [], formula: 'prop("Start")', result: 'date' };
const blockedBy: PropDef = { id: 'blockedBy', name: 'Blocked by', type: 'relation', options: [], relation: { database: 'db' } };
const timeline = (extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id: 'tl', type: 'timeline', name: 'Timeline', filters: [], sorts: [], groupBy: null, dateProp: 'start', hidden: [], zoom: 'day', ...extra }) as ViewDef;
const rows: RowInput[] = [
  { id: 'r1', properties: { start: '2026-11-10', end: '2026-11-14' } },
  { id: 'r2', properties: { start: '2026-11-12/2026-11-13' } },
  { id: 'r3', properties: {} },
];

async function open(view: ViewDef, database: Partial<DatabaseDef> = {}, data: RowInput[] = rows, editable = true) {
  const mounted = mountDatabase({ properties: [start, finish, computed, blockedBy], views: [view], ...database }, data);
  await render(livePage((page) => createElement(DatabaseView, { page, editable })));
  return mounted;
}
const bar = (id: string) => document.querySelector<HTMLElement>(`.db-tl-bar[data-database-row-id="${id}"]`);

// a pointer drag of a bar: down, move, up, on the element that has the pointer
async function drag(element: HTMLElement, dx: number) {
  const init = { pointerId: 1, button: 0, bubbles: true };
  await act(async () => {
    element.dispatchEvent(new PointerEvent('pointerdown', { ...init, clientX: 100 }));
    element.dispatchEvent(new PointerEvent('pointermove', { ...init, clientX: 100 + dx }));
  });
  await act(async () => {
    element.dispatchEvent(new PointerEvent('pointerup', { ...init, clientX: 100 + dx }));
  });
}

describe('a timeline view', () => {
  it('places a bar for each row with a date, from the day of the start to the day of the end', async () => {
    await open(timeline({ endProp: 'end' }));
    const first = bar('r1')!;
    // 2026-11-10 to 2026-11-14 is five days; r2 has no end in its end property and is one day
    expect(first.dataset.start).toBe('2026-11-10');
    expect(first.dataset.end).toBe('2026-11-14');
    expect(parseFloat(first.style.width)).toBe(5 * DAY_WIDTH.day);
    expect(bar('r2')!.dataset.end).toBe('2026-11-12');
    expect(document.querySelectorAll('.db-tl-bar')).toHaveLength(2);
  });

  it('shows both dates in the fixed corner when a range receives focus', async () => {
    await open(timeline());
    await act(async () => bar('r2')!.focus());
    const corner = document.querySelector('.db-tl-corner')!;
    expect(corner.textContent).toContain('2026-11-12');
    expect(corner.textContent).toContain('2026-11-13');
  });

  it('reads a range in the start property when the view has no end property', async () => {
    await open(timeline());
    expect(bar('r1')!.dataset.end).toBe('2026-11-10');
    expect(bar('r2')!.dataset.start).toBe('2026-11-12');
    expect(bar('r2')!.dataset.end).toBe('2026-11-13');
  });

  it('lists the rows with no date below, under No date, and draws a line for today', async () => {
    await open(timeline());
    const undated = byLabel('No date');
    expect([...undated.querySelectorAll('[data-database-row-id]')].map((item) => item.getAttribute('data-database-row-id'))).toEqual(['r3']);
    expect(document.querySelectorAll('.db-tl-today')).toHaveLength(1);
  });

  it('keeps the bars of a day apart from the left column of titles', async () => {
    await open(timeline());
    expect(document.querySelectorAll('.db-tl-title')).toHaveLength(2);
  });

  it('asks for a date property when the view has none', async () => {
    await open(timeline({ dateProp: null }));
    expect(document.querySelector('.db-hint')?.textContent).toContain('date property');
  });

  it('can not move the bars of a formula or of a page that can not be edited', async () => {
    await open(timeline({ dateProp: 'due' }));
    expect(bar('r1')).toBeTruthy();
    expect(document.querySelectorAll('.db-tl-handle')).toHaveLength(0);
    expect(bar('r1')!.classList.contains('is-movable')).toBe(false);
    cleanup();
    await open(timeline(), {}, rows, false);
    expect(document.querySelectorAll('.db-tl-handle')).toHaveLength(0);
  });

  it('draws an arrow from each Blocked by row to the row it blocks when dependencies are on', async () => {
    await open(timeline(), { dependencies: 'blockedBy' }, [
      { id: 'r1', properties: { start: '2026-11-10' } },
      { id: 'r2', properties: { start: '2026-11-12', blockedBy: ['[[r1]]'] } },
    ]);
    const arrows = [...document.querySelectorAll<SVGPathElement>('.db-tl-arrow')];
    expect(arrows.map((arrow) => [arrow.getAttribute('data-from'), arrow.getAttribute('data-to')])).toEqual([['r1', 'r2']]);
  });

  it('draws no arrows when dependencies are off', async () => {
    await open(timeline(), {}, [
      { id: 'r1', properties: { start: '2026-11-10' } },
      { id: 'r2', properties: { start: '2026-11-12', blockedBy: ['[[r1]]'] } },
    ]);
    expect(document.querySelectorAll('.db-tl-arrow')).toHaveLength(0);
  });
});

describe('a date far from the others', () => {
  it('draws a window round today with a note, and a bar cut to it that can not be moved', async () => {
    await open(timeline(), {}, [
      { id: 'r1', properties: { start: '2026-11-10' } },
      { id: 'r2', properties: { start: '9999-01-01' } },
    ]);
    expect(document.querySelector('.db-tl-wide')?.textContent).toContain('too wide');
    expect(document.querySelectorAll('.db-tl-bar')).toHaveLength(2);
    expect(document.querySelectorAll('.db-tl-tick').length).toBeLessThanOrEqual(2000);
    expect(document.querySelectorAll('.db-tl-handle')).toHaveLength(0);
    const plane = document.querySelector<HTMLElement>('.db-tl-plane')!;
    expect(parseFloat(plane.style.width)).toBeLessThanOrEqual(2000 * DAY_WIDTH.day);
    // the far bar sits inside the window, at its edge
    expect(parseFloat(bar('r2')!.style.left)).toBeLessThanOrEqual(parseFloat(plane.style.width));
  });

  it('shows no note for dates that fit', async () => {
    await open(timeline());
    expect(document.querySelector('.db-tl-wide')).toBeNull();
  });
});

describe('dragging a bar', () => {
  it('moves it by whole days, keeping its length, and writes both properties in one command', async () => {
    const mounted = await open(timeline({ endProp: 'end' }));
    await drag(bar('r1')!, DAY_WIDTH.day * 2 + 5);
    const written = mounted.execute.mock.calls.flatMap(([commands]) => commands);
    expect(written).toHaveLength(1);
    expect(written[0]).toMatchObject({
      type: 'page.setProperties',
      id: 'r1',
      values: { start: '2026-11-12', end: '2026-11-16' },
    });
    expect(bar('r1')!.dataset.start).toBe('2026-11-12');
  });

  it('resizes by an edge, and writes nothing when the pointer did not travel a whole day', async () => {
    const mounted = await open(timeline({ endProp: 'end' }));
    await drag(bar('r1')!.querySelector<HTMLElement>('.db-tl-handle.is-end')!, DAY_WIDTH.day);
    expect(mounted.execute).toHaveBeenCalledTimes(1);
    expect(mounted.execute.mock.calls[0]![0]![0]).toMatchObject({ values: { start: '2026-11-10', end: '2026-11-15' } });
    await drag(bar('r1')!.querySelector<HTMLElement>('.db-tl-handle.is-end')!, 3);
    expect(mounted.execute).toHaveBeenCalledTimes(1);
  });

  it('shrinks a range to a single day when the end edge meets the start, and never crosses it', async () => {
    const mounted = await open(timeline());
    await drag(bar('r2')!.querySelector<HTMLElement>('.db-tl-handle.is-end')!, -DAY_WIDTH.day * 5);
    expect(mounted.execute.mock.calls[0]![0]![0]).toMatchObject({ id: 'r2', values: { start: '2026-11-12' } });
  });
});

describe('the timeline settings', () => {
  it('write the date properties and the zoom into the view', async () => {
    const mounted = await open(timeline());
    await click(byText('.text-tool', 'Timeline'));
    const field = (name: string) =>
      [...document.querySelectorAll<HTMLElement>('label.field')].find((label) => label.querySelector('span')?.textContent === name)!.querySelector('select')!;
    await change(field('End date'), 'end');
    expect(lastDatabase(mounted).views[0]!.endProp).toBe('end');
    await change(field('Zoom'), 'quarter');
    expect(lastDatabase(mounted).views[0]!.zoom).toBe('quarter');
    await change(field('End date'), '');
    expect('endProp' in lastDatabase(mounted).views[0]!).toBe(false);
  });
});
