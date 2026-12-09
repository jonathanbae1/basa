// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { byLabel, click, cleanup, createElement, lastDatabase, livePage, menuItem, menuLabels, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const amount: PropDef = { id: 'amount', name: 'Amount', type: 'number', options: [] };
const status: PropDef = {
  id: 'status',
  name: 'Status',
  type: 'select',
  options: [
    { id: 'o1', name: 'Open', color: 'blue' },
    { id: 'o2', name: 'Closed', color: 'green' },
  ],
};
const table = (extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id: 't', type: 'table', name: 'Table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const rows: RowInput[] = [
  { id: 'r1', properties: { amount: 1, status: 'o1' } },
  { id: 'r2', properties: { amount: 2, status: 'o2' } },
  { id: 'r3', properties: { amount: 3, status: 'o1' } },
];

async function open(view: ViewDef, editable = true) {
  const database: DatabaseDef = { properties: [amount, status], views: [view] };
  const mounted = mountDatabase(database, rows);
  await render(livePage((page) => createElement(DatabaseView, { page, editable })));
  return mounted;
}
const footer = () => [...document.querySelectorAll<HTMLElement>('tfoot .db-calc')].map((cell) => cell.textContent);

const menuEntries = () => [...document.querySelectorAll('.menu .menu-section, .menu .menu-item .menu-label')].map((node) => (node.classList.contains('menu-section') ? `# ${node.textContent}` : node.textContent));

describe('the footer of a table', () => {
  it('puts the name of the function before the value, so a count and an average differ', async () => {
    await open(table({ calcs: { amount: 'average', status: 'countUnique' } }));
    expect(footer()).toEqual(['Calculate', 'Average 2', 'Count unique values 2']);
    expect([...document.querySelectorAll('tfoot .db-calc-name')].map((name) => name.textContent)).toEqual(['Average', 'Count unique values']);
  });

  it('shows each column\'s calculation as the core words it, the Name column included', async () => {
    await open(table({ calcs: { amount: 'sum', title: 'countAll' } }));
    // columns: Name, Amount, Status
    expect(footer()).toEqual(['Count all 3', 'Sum 6', 'Calculate']);
  });

  it('computes over the rows the view\'s filters keep', async () => {
    await open(
      table({
        calcs: { amount: 'sum' },
        filters: [{ id: 'f', prop: 'status', op: 'is', value: 'o1' }],
      }),
    );
    expect(footer()[1]).toBe('Sum 4');
  });

  it('offers the calculations of the column\'s type and writes the choice to the view\'s calcs', async () => {
    const mounted = await open(table());
    await click(byLabel('Calculation for Amount'));
    expect(menuLabels()).toContain('Sum');
    expect(menuLabels()).toContain('Median');
    await click(menuItem('Sum'));
    expect(lastDatabase(mounted).views[0]!.calcs).toEqual({ amount: 'sum' });
    expect(footer()[1]).toBe('Sum 6');
  });

  it('offers no sum for a select and counts its values', async () => {
    await open(table());
    await click(byLabel('Calculation for Status'));
    expect(menuLabels()).not.toContain('Sum');
    expect(menuLabels()).toContain('Count unique values');
  });

  it('is read-only on a page that can not be edited, and empty where nothing is calculated', async () => {
    await open(table({ calcs: { amount: 'sum' } }), false);
    expect(footer()).toEqual(['', 'Sum 6', '']);
    expect(byLabel<HTMLButtonElement>('Calculation for Amount').disabled).toBe(true);
  });

  it('groups the calculations of a number under Count, Percent and Math, with None and Show original above them', async () => {
    await open(table());
    await click(byLabel('Calculation for Amount'));
    expect(menuEntries()).toEqual([
      'None', 'Show original',
      '# Count', 'Count all', 'Count values', 'Count unique values', 'Count empty', 'Count not empty',
      '# Percent', 'Percent empty', 'Percent not empty',
      '# Math', 'Sum', 'Average', 'Median', 'Min', 'Max', 'Range',
    ]);
  });

  it('keeps Checked and Unchecked of a checkbox under Count', async () => {
    const database: DatabaseDef = { properties: [{ id: 'done', name: 'Done', type: 'checkbox', options: [] }], views: [table()] };
    mountDatabase(database, [{ id: 'r1', properties: { done: true } }]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    await click(byLabel('Calculation for Done'));
    expect(menuEntries()).toEqual([
      'None', 'Show original', '# Count', 'Count all', 'Checked', 'Unchecked', '# Percent', 'Percent checked', 'Percent unchecked',
    ]);
  });
});
