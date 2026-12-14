// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ChartDef, DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { domainOf, slicePath } from './ChartView';
import { DatabaseView } from './DatabaseView';
import { act, byLabel, byText, change, click, cleanup, createElement, lastDatabase, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';
import { preloadOverlays } from '../lazyOverlay';

await preloadOverlays();

beforeEach(() => localStorage.clear());
afterEach(cleanup);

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
  { id: 'r1', properties: { status: 'o1', amount: 10 } },
  { id: 'r2', properties: { status: 'o2', amount: 20 } },
  { id: 'r3', properties: { status: 'o2', amount: 30 } },
  { id: 'r4', properties: { amount: 5 } },
];

async function open(view: ViewDef, data: RowInput[] = rows) {
  const database: DatabaseDef = { properties: [status, amount], views: [view] };
  const mounted = mountDatabase(database, data);
  await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
  return mounted;
}
// an svg element has no click(): the event bubbles from the mark to the point that listens
const press = (element: Element | null) =>
  act(async () => {
    element!.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  });
const count = (selector: string) => document.querySelectorAll(selector).length;

describe('a chart view', () => {
  it('draws a column per group of the series, the empty option included', async () => {
    await open(chart('column'));
    // No status, Open, Closed, Later
    expect(count('.db-chart-bar')).toBe(4);
    const closed = byLabel('Closed: 2');
    expect(closed.querySelector('.db-chart-bar')).toBeTruthy();
  });

  it('draws horizontal bars the same way', async () => {
    await open(chart('bar'));
    expect(count('.db-chart-bar')).toBe(4);
    // a bar is as long as its value: 2 rows against 1
    const widths = ['Open: 1', 'Closed: 2'].map((label) => Number(byLabel(label).querySelector('.db-chart-bar')!.getAttribute('width')));
    expect(widths[1]).toBeCloseTo(widths[0]! * 2, 5);
  });

  it('draws a dot per group on a line', async () => {
    await open(chart('line'));
    expect(count('.db-chart-dot')).toBe(4);
    expect(count('.db-chart-line')).toBe(1);
  });

  it('draws a slice for each group that has a value, and a legend of them', async () => {
    await open(chart('donut'));
    // Later has no rows and takes no room in the ring
    expect(count('.db-chart-slice')).toBe(3);
    expect(count('.db-chart-legend li')).toBe(3);
  });

  it('leaves out the groups without rows when asked', async () => {
    await open(chart('column', { hideEmpty: true }));
    expect(count('.db-chart-bar')).toBe(3);
  });

  it('plots the calculation the series has, not the row count', async () => {
    await open(chart('column', { y: { function: 'sum', property: 'amount' } }));
    expect(byLabel('Closed: 50')).toBeTruthy();
    expect(byLabel('Open: 10')).toBeTruthy();
  });

  it('counts only the rows the view\'s filters keep', async () => {
    await open(chart('column', {}, { filters: [{ id: 'f', prop: 'status', op: 'is', value: 'o2' }] }));
    expect(byLabel('Closed: 2')).toBeTruthy();
    expect(byLabel('Open: 0')).toBeTruthy();
  });

  it('says so when there is nothing to chart', async () => {
    await open(chart('column'), []);
    expect(count('.db-chart-bar')).toBe(0);
    expect(document.querySelector('.db-chart-empty')?.textContent).toBe('There are no rows to chart.');
  });

  it('shows the core\'s message when the chart can not be drawn', async () => {
    await open(chart('column', { x: 'gone' }));
    expect(document.querySelector('[role="alert"]')?.textContent).toContain('gone');
    expect(count('.db-chart-bar')).toBe(0);
  });

  it('opens the rows of a clicked bar', async () => {
    await open(chart('column'));
    await press(byLabel('Closed: 2').querySelector('.db-chart-bar'));
    const popover = byLabel('Rows of Closed');
    expect([...popover.querySelectorAll('[data-database-row-id]')].map((item) => item.getAttribute('data-database-row-id'))).toEqual([
      'r2',
      'r3',
    ]);
  });

  it('opens the rows of a clicked slice', async () => {
    await open(chart('donut'));
    await press(byLabel('Open: 1').querySelector('.db-chart-slice'));
    expect(byLabel('Rows of Open').querySelectorAll('[data-database-row-id]')).toHaveLength(1);
  });
});

describe('the chart settings', () => {
  it('write the kind, the grouping, the calculation and the order into the view\'s chart', async () => {
    const mounted = await open(chart('column'));
    await click(byText('.text-tool', 'Chart'));
    const field = (name: string) =>
      [...document.querySelectorAll<HTMLElement>('label.field')].find((label) => label.querySelector('span')?.textContent === name)!.querySelector('select')!;
    await change(field('Chart type'), 'donut');
    expect(lastDatabase(mounted).views[0]!.chart).toMatchObject({ kind: 'donut', x: 'status' });
    await change(field('Value'), 'amount');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'sum', property: 'amount' });
    await change(field('Calculation'), 'average');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'average', property: 'amount' });
    await change(field('Order'), 'value');
    expect(lastDatabase(mounted).views[0]!.chart!.sort).toBe('value');
    await click(byLabel('Hide empty groups'));
    expect(lastDatabase(mounted).views[0]!.chart!.hideEmpty).toBe(true);
    await change(field('Value'), '');
    expect(lastDatabase(mounted).views[0]!.chart!.y).toEqual({ function: 'countAll' });
  });
});

describe('the drawing arithmetic', () => {
  it('always puts zero in the range a chart plots', () => {
    expect(domainOf([3, 5])).toEqual([0, 5]);
    expect(domainOf([-2, 4])).toEqual([-2, 4]);
    expect(domainOf([0, 0])).toEqual([0, 1]);
  });

  it('draws a whole turn as two rings and a part as one arc path', () => {
    expect(slicePath(50, 50, 40, 20, 0, 2 * Math.PI).match(/A /g)).toHaveLength(4);
    const part = slicePath(50, 50, 40, 20, 0, Math.PI / 2);
    expect(part.match(/A /g)).toHaveLength(2);
    expect(part.startsWith('M 50.00 10.00')).toBe(true);
  });
});
