// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { byLabel, byText, change, click, cleanup, createElement, labelled, lastDatabase, livePage, menuItem, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const parent: PropDef = { id: 'parent', name: 'Parent item', type: 'relation', options: [], relation: { database: 'db', limit: 1 } };
const children: PropDef = {
  id: 'children',
  name: 'Sub-items',
  type: 'relation',
  options: [],
  relation: { database: 'db', reverseOf: 'parent' },
};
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

// the page order puts a child before its parent, which a nested table must undo
const rows: RowInput[] = [
  { id: 'c', properties: { parent: ['[[a]]'], status: 'o1' } },
  { id: 'a', properties: { status: 'o2' } },
  { id: 'b', properties: { parent: ['[[a]]'], status: 'o1' } },
  { id: 'd', properties: { parent: ['[[b]]'], status: 'o1' } },
  { id: 'e', properties: { status: 'o1' } },
];

async function open(view: ViewDef, database: Partial<DatabaseDef> = {}, data: RowInput[] = rows) {
  const full: DatabaseDef = { properties: [parent, children, status], views: [view], subItems: 'parent', ...database };
  const mounted = mountDatabase(full, data);
  await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
  return mounted;
}
const order = () => [...document.querySelectorAll<HTMLElement>('tbody tr')].map((row) => row.dataset.databaseRowId);
const indent = (id: string) =>
  document.querySelector<HTMLElement>(`tbody tr[data-database-row-id="${id}"] .db-title`)!.style.paddingLeft;

describe('a table of a database with sub-items', () => {
  it('lists each row under its parent with its children in the view\'s order, and indents by depth', async () => {
    await open(table());
    expect(order()).toEqual(['a', 'c', 'b', 'd', 'e']);
    expect(['a', 'c', 'b', 'd', 'e'].map(indent)).toEqual(['8px', '28px', '28px', '48px', '8px']);
  });

  it('lists the rows flat, in the view\'s order, when the view says so', async () => {
    await open(table({ subItems: 'flat' }));
    expect(order()).toEqual(['c', 'a', 'b', 'd', 'e']);
    expect(document.querySelectorAll('.db-fold')).toHaveLength(0);
  });

  it('shows a sub-item at the top level when its parent is filtered out', async () => {
    // a is closed, so a filter on open rows drops it while its sub-items stay
    await open(table({ filters: [{ id: 'f', prop: 'status', op: 'is', value: 'o1' }] }));
    expect(order()).toEqual(['c', 'b', 'd', 'e']);
    expect(indent('c')).toBe('8px');
    expect(indent('b')).toBe('8px');
    expect(indent('d')).toBe('28px');
  });

  it('folds the sub-items of a row away and back with its toggle', async () => {
    await open(table());
    await click(byLabel('Hide the sub-items of a'));
    expect(order()).toEqual(['a', 'e']);
    await click(byLabel('Show the sub-items of a'));
    expect(order()).toEqual(['a', 'c', 'b', 'd', 'e']);
  });

  it('shows the rows of a cycle flat with a warning, and the rows under them nested', async () => {
    await open(
      table(),
      {},
      [
        { id: 'x', properties: { parent: ['[[y]]'] } },
        { id: 'y', properties: { parent: ['[[x]]'] } },
        { id: 'z', properties: { parent: ['[[x]]'] } },
      ],
    );
    expect(order()).toEqual(['x', 'z', 'y']);
    expect(indent('x')).toBe('8px');
    expect(indent('y')).toBe('8px');
    expect(indent('z')).toBe('28px');
    expect(document.querySelectorAll('tbody .db-cyclic')).toHaveLength(2);
  });

  it('filters by a reverse relation, read from the workspace', async () => {
    // the rows that have sub-items: a (c and b under it) and b (d under it)
    await open(table({ filters: [{ id: 'f', prop: 'children', op: 'notEmpty', value: null }] }));
    expect(order()).toEqual(['a', 'b']);
    expect(indent('b')).toBe('28px');
  });

  it('is a plain table when the database has no sub-items', async () => {
    await open(table(), { subItems: undefined });
    expect(order()).toEqual(['c', 'a', 'b', 'd', 'e']);
  });
});

const field = (name: string) =>
  [...document.querySelectorAll<HTMLElement>('label.field')].find((label) => label.querySelector('span')?.textContent === name);

describe('the nested/flat setting', () => {
  it('is offered where the database has sub-items, and writes the view\'s subItems', async () => {
    const mounted = await open(table());
    await click(byText('button', 'Layout'));
    const select = field('Sub-items')!.querySelector('select')!;
    expect(select.value).toBe('nested');
    await change(select, 'flat');
    expect(lastDatabase(mounted).views[0]!.subItems).toBe('flat');
    expect(order()).toEqual(['c', 'a', 'b', 'd', 'e']);
  });

  it('is not offered where the database has none', async () => {
    await open(table(), { subItems: undefined });
    await click(byText('button', 'Layout'));
    expect(field('Sub-items')).toBeUndefined();
  });
});

describe('turning sub-items and dependencies on', () => {
  it('is one database.set from the database menu, and the entry goes once it is on', async () => {
    const mounted = await open(table(), { properties: [status], subItems: undefined }, []);
    await click(byLabel('Database options'));
    await click(menuItem('Turn on sub-items'));
    const sets = mounted.execute.mock.calls.flatMap(([commands]) => commands.filter((command) => command.type === 'database.set'));
    expect(sets).toHaveLength(1);
    const written = lastDatabase(mounted);
    expect(written.subItems).toBe(written.properties.find((prop) => prop.name === 'Parent item')!.id);
    expect(written.properties.map((prop) => prop.name)).toEqual(['Status', 'Parent item', 'Sub-items']);
    await click(byLabel('Database options'));
    expect(labelled('Turn on sub-items')).toBe(false);
    await click(menuItem('Turn on dependencies'));
    const after = lastDatabase(mounted);
    expect(after.dependencies).toBe(after.properties.find((prop) => prop.name === 'Blocked by')!.id);
    expect(after.properties.map((prop) => prop.name)).toEqual(['Status', 'Parent item', 'Sub-items', 'Blocked by', 'Blocking']);
    // both are on: the menu has nothing left to offer
    expect(labelled('Database options')).toBe(false);
  });
});
