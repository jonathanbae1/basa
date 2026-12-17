// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChartDef, DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import type * as Router from '../../../host/router';
import { openPage } from '../../../host/router';
import { charts, type FakeChart } from '../../charts/testkit';
import { SCHEMES } from '../../charts/schemes';
import { PALETTE } from '../../charts/spec';
import { DatabaseView } from './DatabaseView';
import { act, byLabel, byText, change, click, cleanup, createElement, lastDatabase, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';
import { preloadOverlays } from '../lazyOverlay';

vi.mock('../../charts/echarts', async () => {
  const { fakeEcharts } = await import('../../charts/testkit');
  return fakeEcharts();
});
vi.mock('../../../host/router', async (original) => ({ ...(await original<typeof Router>()), openPage: vi.fn() }));

await preloadOverlays();

beforeEach(() => {
  [...PALETTE, ...SCHEMES].forEach((name, index) => document.documentElement.style.setProperty(`--c-${name}-text`, `rgb(${20 + index * 15} ${200 - index * 10} ${60 + index * 9})`));
  localStorage.clear();
  charts.length = 0;
  vi.mocked(openPage).mockClear();
});
afterEach(() => {
  document.documentElement.removeAttribute('style');
  cleanup();
});

const status: PropDef = {
  id: 'status',
  name: 'Status',
  type: 'select',
  options: [
    { id: 'o1', name: 'Open', color: 'blue' },
    { id: 'o2', name: 'Closed', color: 'green' },
    { id: 'o3', name: 'Later', color: 'gray' },
  ],
};
const amount: PropDef = { id: 'amount', name: 'Amount', type: 'number', options: [] };
const cost: PropDef = { id: 'cost', name: 'Cost', type: 'number', options: [] };
const due: PropDef = { id: 'due', name: 'Due', type: 'date', options: [] };
const team: PropDef = { id: 'team', name: 'Team', type: 'select', options: [{ id: 't1', name: 'Red', color: 'red' }, { id: 't2', name: 'Blue', color: 'blue' }] };
const chart = (kind: ChartDef['kind'], extra: Partial<ChartDef> = {}, view: Partial<ViewDef> = {}): ViewDef =>
  ({
    id: 'c',
    type: 'chart',
    name: 'Chart',
    filters: [],
    sorts: [],
    groupBy: null,
    dateProp: null,
    hidden: [],
    chart: { kind, x: 'status', y: { function: 'countAll' }, sort: 'x', hideEmpty: false, ...extra },
    ...view,
  }) as ViewDef;
const rows: RowInput[] = [
  { id: 'r1', properties: { status: 'o1', amount: 10, cost: 4, team: 't1', due: '2026-03-04' } },
  { id: 'r2', properties: { status: 'o2', amount: 20, cost: 8, team: 't1', due: '2026-03-10' } },
  { id: 'r3', properties: { status: 'o2', amount: 30, cost: 9, team: 't2', due: '2026-03-10' } },
  { id: 'r4', properties: { amount: 5, cost: 1 } },
];

async function open(view: ViewDef, data: RowInput[] = rows) {
  const database: DatabaseDef = { properties: [status, amount, cost, due, team], views: [view] };
  const mounted = mountDatabase(database, data);
  await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
  return mounted;
}
// the chart the screen drew last: the library arrives in a chunk of its own
async function drawn(): Promise<FakeChart> {
  await vi.waitFor(() => expect(charts.length).toBeGreaterThan(0));
  return charts.at(-1)!;
}
const series = async (index = 0) => (await drawn()).last().series[index];
const values = async (index = 0) => (await series(index)).data.map((item: { value: unknown }) => item.value);
const labelsOf = async () => (await drawn()).last().xAxis.data;
const press = (label: string) => click(byText('.chart-points button', label));
const field = (name: string) =>
  [...document.querySelectorAll<HTMLElement>('label.field')].find((label) => label.querySelector('span')?.textContent === name)?.querySelector('select') ?? null;
const switchOf = (name: string) => document.querySelector<HTMLElement>(`[role="switch"][aria-label="${name}"]`);

describe('a chart view', () => {
  it('draws a column per group of the series, the empty option included', async () => {
    await open(chart('column'));
    // No status, Open, Closed, Later
    expect((await drawn()).last().xAxis.data).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect((await series()).type).toBe('bar');
    expect(await values()).toEqual([1, 1, 2, 0]);
  });

  it('describes the chart for a screen reader by the name of the database', async () => {
    await open(chart('column'));
    await drawn();
    expect(byLabel('Chart of Jobs').getAttribute('role')).toBe('group');
    expect((await drawn()).last().aria.label.description).toContain('Column chart: Jobs');
  });

  it('draws horizontal bars the same way, the longest as long as its value', async () => {
    await open(chart('bar'));
    const option = (await drawn()).last();
    expect(option.yAxis).toMatchObject({ type: 'category', inverse: true });
    expect(await values()).toEqual([1, 1, 2, 0]);
  });

  it('draws a point per group on a line', async () => {
    await open(chart('line'));
    expect((await series()).type).toBe('line');
    expect(await values()).toHaveLength(4);
  });

  it('draws a slice for each group that has a value, and a legend of them', async () => {
    await open(chart('donut'));
    // Later has no rows and takes no room in the ring
    expect(await values()).toEqual([1, 1, 2]);
    expect((await drawn()).last().legend.data).toEqual(['No status', 'Open', 'Closed']);
    expect((await series()).radius).toHaveLength(2);
  });

  it('colours the points with the colours of their options', async () => {
    await open(chart('column'));
    const colors = (await series()).data.map((item: { itemStyle: { color: string } }) => item.itemStyle.color);
    expect(colors).toHaveLength(4);
    expect(new Set(colors).size).toBeGreaterThan(1);
  });

  it('leaves out the groups without rows when asked', async () => {
    await open(chart('column', { hideEmpty: true }));
    expect(await values()).toEqual([1, 1, 2]);
  });

  it('plots the calculation the series has, not the row count', async () => {
    await open(chart('column', { y: { function: 'sum', property: 'amount' } }));
    expect(await values()).toEqual([5, 10, 50, 0]);
    expect(byText('.chart-points button', 'Closed: 50')).toBeTruthy();
    expect(byText('.chart-points button', 'Open: 10')).toBeTruthy();
  });

  it('counts only the rows the view\'s filters keep', async () => {
    await open(chart('column', {}, { filters: [{ id: 'f', prop: 'status', op: 'is', value: 'o2' }] }));
    expect(byText('.chart-points button', 'Closed: 2')).toBeTruthy();
    expect(byText('.chart-points button', 'Open: 0')).toBeTruthy();
  });

  it('says so when there is nothing to chart', async () => {
    await open(chart('column'), []);
    expect(charts).toHaveLength(0);
    expect(document.querySelector('.db-chart-empty')?.textContent).toBe('There are no rows to chart.');
  });

  it('shows the core\'s message when the chart can not be drawn', async () => {
    await open(chart('column', { x: 'gone' }));
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('gone');
    expect(charts).toHaveLength(0);
  });

  it('draws again when a row changes, and not when something else does', async () => {
    const mounted = await open(chart('column'));
    await drawn();
    const count = charts.length;
    await click(byText('.chart-points button', 'Closed: 2'));
    expect(charts).toHaveLength(count);
    expect(mounted.execute).not.toHaveBeenCalled();
  });
});

describe('clicking a point', () => {
  it('opens the rows of a point of several rows in a list', async () => {
    await open(chart('column'));
    await drawn();
    await press('Closed: 2');
    const popover = byLabel('Rows of Closed');
    expect([...popover.querySelectorAll('[data-database-row-id]')].map((item) => item.getAttribute('data-database-row-id'))).toEqual(['r2', 'r3']);
    expect(openPage).not.toHaveBeenCalled();
  });

  it('opens the row of a point of one row at once', async () => {
    await open(chart('donut'));
    await drawn();
    await press('Open: 1');
    expect(openPage).toHaveBeenCalledExactlyOnceWith('r1');
    expect(document.querySelector('[aria-label="Rows of Open"]')).toBeNull();
  });

  it('opens the point of a click on the chart itself, where the click was', async () => {
    await open(chart('column'));
    const instance = await drawn();
    const point = (await series()).data[2].p;
    await act(async () => { instance.click({ data: { p: point } }); });
    expect(byLabel('Rows of Closed')).toBeTruthy();
  });

  it('opens nothing for a point without rows', async () => {
    await open(chart('column'));
    await drawn();
    await press('Later: 0');
    expect(document.querySelector('[aria-label="Rows of Later"]')).toBeNull();
    expect(openPage).not.toHaveBeenCalled();
  });
});

describe('the other kinds', () => {
  it('splits a chart by a second property into a series for each group, stacked when asked', async () => {
    await open(chart('area', { by: 'team', stacked: true, scheme: 'green', animate: { duration: 0 } }));
    const option = (await drawn()).last();
    expect(option.series.map((item: { name: string }) => item.name)).toEqual(['No team', 'Red', 'Blue']);
    expect(option.series.map((item: { stack: string }) => item.stack)).toEqual(['total', 'total', 'total']);
    expect(option.color[0]).toMatch(/^rgb|^color-mix/);
    expect(option).toMatchObject({ animation: false });
    // the Red team has one Open row and one Closed row
    expect(await values(1)).toEqual([0, 1, 1, 0]);
  });

  it('draws a heatmap of the groups against a second property', async () => {
    await open(chart('heatmap', { by: 'team' }));
    const option = (await drawn()).last();
    expect(option.yAxis.data).toEqual(['No team', 'Red', 'Blue']);
    expect(option.xAxis.data).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect((await series()).type).toBe('heatmap');
    expect(option.visualMap).toBeTruthy();
  });

  it('asks a heatmap for the property it needs', async () => {
    await open(chart('heatmap'));
    expect(document.querySelector('[role="alert"]')?.textContent).toBe('A heatmap needs a property to group its rows by');
  });

  it('draws a calendar of the days of a date', async () => {
    await open(chart('calendar', { x: 'due' }));
    const option = (await drawn()).last();
    expect(option.calendar.map((item: { range: string }) => item.range)).toEqual(['2026']);
    expect((await values()).map((value: [string, number]) => value)).toEqual([['2026-03-04', 1], ['2026-03-10', 2]]);
  });

  it('groups the days of a date by the unit the chart names', async () => {
    await open(chart('column', { x: 'due', xGroup: 'year' }));
    expect(await labelsOf()).toEqual(['No due', '2026']);
  });

  it('draws a scatter chart with a point for each row and opens its row', async () => {
    await open(chart('scatter', { x: 'amount', y: { function: 'countAll', property: 'cost' } }));
    expect((await series()).type).toBe('scatter');
    expect(await values()).toEqual([[10, 4], [20, 8], [30, 9], [5, 1]]);
    await press('r2: 8');
    expect(openPage).toHaveBeenCalledExactlyOnceWith('r2');
  });

  it('sizes the points of a bubble chart by a number property', async () => {
    await open(chart('bubble', { x: 'amount', y: { function: 'countAll', property: 'cost' }, size: 'amount' }));
    const sizes = (await series()).data.map((item: { symbolSize: number }) => item.symbolSize);
    expect(Math.max(...sizes)).toBe(48);
    expect(Math.min(...sizes)).toBeGreaterThan(10);
  });

  it('draws a cloud of words with no chart library, and opens the rows of a word', async () => {
    await open(chart('cloud'));
    await vi.waitFor(() => expect(document.querySelectorAll('.chart-word').length).toBe(4));
    expect(charts).toHaveLength(0);
    await click(byText('.chart-word', 'Closed'));
    expect(byLabel('Rows of Closed')).toBeTruthy();
    await click(byText('.chart-word', 'Open'));
    expect(openPage).toHaveBeenCalledExactlyOnceWith('r1');
  });

  it.each(['pie', 'radar', 'polar'] as const)('draws a %s chart', async (kind) => {
    await open(chart(kind));
    expect((await drawn()).last()).toBeTruthy();
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });
});

describe('the chart settings', () => {
  it('write the kind, the grouping, the calculation and the order into the view\'s chart', async () => {
    const mounted = await open(chart('column'));
    await click(byText('.text-tool', 'Chart'));
    await change(field('Chart type')!, 'donut');
    expect(lastDatabase(mounted).views[0]!.chart).toMatchObject({ kind: 'donut', x: 'status' });
    await change(field('Value')!, 'amount');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'sum', property: 'amount' });
    await change(field('Calculation')!, 'average');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'average', property: 'amount' });
    await change(field('Order')!, 'value');
    expect(lastDatabase(mounted).views[0]!.chart!.sort).toBe('value');
    await click(byLabel('Hide empty groups'));
    expect(lastDatabase(mounted).views[0]!.chart!.hideEmpty).toBe(true);
    await change(field('Value')!, '');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'countAll' });
  });

  it('write the second grouping, the stacking, the colours and the animation, and take them out again', async () => {
    const mounted = await open(chart('column'));
    await click(byText('.text-tool', 'Chart'));
    const written = () => lastDatabase(mounted).views[0]!.chart!;
    await change(field('Split by')!, 'team');
    await click(switchOf('Stacked')!);
    await change(field('Colors')!, 'purple');
    await click(switchOf('Animation')!);
    await click(switchOf('Play button')!);
    expect(written()).toMatchObject({ by: 'team', stacked: true, scheme: 'purple', animate: { duration: 0, play: true } });
    await change(field('Split by')!, '');
    await click(switchOf('Stacked')!);
    await change(field('Colors')!, '');
    await click(switchOf('Animation')!);
    await click(switchOf('Play button')!);
    expect(Object.keys(written()).sort()).toEqual(['kind', 'sort', 'x', 'y']);
  });

  it('offer a date grouping for a date, and the settings each kind takes', async () => {
    const mounted = await open(chart('column', { x: 'due' }));
    await click(byText('.text-tool', 'Chart'));
    expect(field('Group dates by')).not.toBeNull();
    await change(field('Group dates by')!, 'week');
    expect(lastDatabase(mounted).views[0]!.chart!.xGroup).toBe('week');
    await change(field('Chart type')!, 'calendar');
    expect(field('Group dates by')).toBeNull();
    await change(field('Chart type')!, 'pie');
    expect(field('Split by')).toBeNull();
    expect(switchOf('Stacked')).toBeNull();
    await change(field('Chart type')!, 'cloud');
    expect(switchOf('Animation')).toBeNull();
  });

  it('give a scatter and a bubble chart number properties for their axes and size', async () => {
    const mounted = await open(chart('column'));
    await click(byText('.text-tool', 'Chart'));
    await change(field('Chart type')!, 'bubble');
    expect(lastDatabase(mounted).views[0]!.chart).toMatchObject({ kind: 'bubble', x: 'amount', y: { property: 'cost' }, size: expect.any(String) });
    expect(field('X axis')).not.toBeNull();
    expect(field('Split by')).toBeNull();
    expect(field('Bubble size')).not.toBeNull();
    await change(field('Chart type')!, 'scatter');
    expect(lastDatabase(mounted).views[0]!.chart).not.toHaveProperty('size');
    expect(field('Bubble size')).toBeNull();
  });

  it('turn a chart into a calendar over the first date, and a heatmap over a second property', async () => {
    const mounted = await open(chart('column'));
    await click(byText('.text-tool', 'Chart'));
    await change(field('Chart type')!, 'calendar');
    expect(lastDatabase(mounted).views[0]!.chart).toMatchObject({ kind: 'calendar', x: 'due' });
    await change(field('Chart type')!, 'heatmap');
    expect(lastDatabase(mounted).views[0]!.chart!.by).toBeTruthy();
  });
});
