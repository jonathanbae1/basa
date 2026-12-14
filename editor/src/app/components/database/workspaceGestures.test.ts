// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { getHost } from '../../../host/EditorHost';
import { run } from '../../../host/workspace';
import { DRAG } from './Cards';
import { DatabaseView } from './DatabaseView';
import { act, byLabel, byText, change, choose, cleanup, click, createElement, key, lastDatabase, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

const fields: PropDef[] = [
  { id: 'role', name: 'Role', type: 'text', options: [] },
  { id: 'status', name: 'Status', type: 'select', options: [{ id: 'o1', name: 'Open', color: 'blue' }, { id: 'o2', name: 'Closed', color: 'green' }] },
  { id: 'when', name: 'When', type: 'date', options: [] },
];
const rows: RowInput[] = [
  { id: 'r1', title: 'One', properties: { role: 'Engineer', status: 'o1', when: '2026-11-10' } },
  { id: 'r2', title: 'Two', properties: { role: 'Writer', status: 'o2', when: '2026-11-12/2026-11-14' } },
  { id: 'r3', title: 'Three', properties: { status: 'o2' } },
];
const table: ViewDef = { id: 't', name: 'All', type: 'table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] };
const list: ViewDef = { ...table, id: 'list', name: 'List', type: 'list' };
const mount = (extra: Partial<DatabaseDef> = {}, fixture = rows) => mountDatabase({ properties: fields, views: [table, list], ...extra }, fixture);
const show = (editable = true) => render(livePage((page) => createElement(DatabaseView, { page, editable })));

beforeEach(() => { localStorage.clear(); vi.useFakeTimers({ toFake: ['Date'] }); vi.setSystemTime(new Date('2026-11-12T12:00:00Z')); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe('database gestures over the workspace reducer', () => {
  it('materializes the first editable view on mount, not when opening Sort, and updates that id', async () => {
    const model = mount({ views: [] });
    expect(model.execute).not.toHaveBeenCalled();
    await show();
    expect(model.execute).toHaveBeenCalledTimes(1);
    expect(model.execute.mock.calls[0]?.[0]).toEqual([expect.objectContaining({ type: 'database.set' })]);
    const [first] = lastDatabase(model).views;
    expect(first).toMatchObject({ name: 'Table', type: 'table', filters: [], sorts: [] });
    await click(byText('button', 'Sort'));
    expect(model.execute).toHaveBeenCalledTimes(1);
    await click(byText('button', 'Add a sort'));
    expect(model.execute).toHaveBeenCalledTimes(2);
    expect(lastDatabase(model).views).toEqual([{ ...first, sorts: [{ prop: 'title', dir: 'asc' }] }]);
  });

  it('draws a read-only fallback table without storing a view', async () => {
    const model = mount({ views: [] });
    await show(false);
    expect(byText('[role="tab"]', 'Table').getAttribute('aria-selected')).toBe('true');
    expect(model.execute).not.toHaveBeenCalled();
    expect(model.database().views).toEqual([]);
  });

  it('switches a tab locally and does not give ArrowRight another meaning', async () => {
    const model = mount();
    await show();
    const tab = byText('[role="tab"]', 'List');
    await click(tab);
    await key(tab, 'ArrowRight');
    expect(tab.getAttribute('aria-selected')).toBe('true');
    expect(localStorage.getItem('basa.view.db')).toBe('list');
    expect(model.execute).not.toHaveBeenCalled();
  });

  it('duplicates the opening snapshot and deletes the active view separately', async () => {
    const model = mount();
    await show();
    await act(async () => byText('[role="tab"]', 'All').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })));
    const name = byLabel<HTMLInputElement>('View name');
    await change(name, 'Everything');
    await key(name, 'Enter');
    await click(byText('button', 'Duplicate'));
    expect(model.database().views.map((view) => view.name)).toEqual(['Everything', 'List', 'All copy']);
    expect(byText('[role="tab"]', 'Everything').getAttribute('aria-selected')).toBe('true');
    await act(async () => byText('[role="tab"]', 'Everything').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true })));
    await click(byText('button', 'Delete view'));
    expect(model.database().views.map((view) => view.name)).toEqual(['List', 'All copy']);
    expect(byText('[role="tab"]', 'List').getAttribute('aria-selected')).toBe('true');
  });

  it('sorts by the edited rule and restores database order when removed', async () => {
    const model = mount();
    const root = await show();
    const ids = () => [...root.querySelectorAll('tr[data-database-row-id]')].map((row) => row.getAttribute('data-database-row-id'));
    const order = ids();
    await click(byText('button', 'Sort'));
    await click(byText('button', 'Add a sort'));
    await change(byLabel<HTMLSelectElement>('Direction'), 'desc');
    expect(ids()).toEqual(['r2', 'r3', 'r1']);
    await change(byLabel<HTMLSelectElement>('Sort by'), 'status');
    expect(lastDatabase(model).views[0]?.sorts).toEqual([{ prop: 'status', dir: 'desc' }]);
    await click(byLabel('Remove sort'));
    expect(ids()).toEqual(order);
  });

  it('commits a title only on Enter or focused blur and keeps whitespace', async () => {
    const model = mount();
    const root = await show();
    const field = root.querySelector<HTMLInputElement>('tr[data-database-row-id="r1"] input.db-title-input')!;
    await change(field, 'discard');
    await key(field, 'Escape');
    expect(field.value).toBe('One');
    expect(model.execute).not.toHaveBeenCalled();
    await change(field, 'Uno');
    await key(field, 'Enter');
    await key(field, 'Enter');
    expect(model.execute).toHaveBeenCalledTimes(1);
    // a field reached with the keyboard opens the editor over its cell, which is typed into and saves on blur
    await act(async () => field.focus());
    const editor = root.querySelector<HTMLTextAreaElement>('.cell-editor')!;
    expect(document.activeElement).toBe(editor);
    await change(editor, '   ');
    await act(async () => editor.blur());
    expect(model.execute.mock.calls[1]?.[0]).toEqual([{ type: 'page.rename', id: 'r1', title: '   ', now: Date.now() }]);
  });

  it('clears an unsaved draft before stepping recorded property history', async () => {
    const model = mount();
    await show();
    const cell = byLabel<HTMLInputElement>('Role of Three');
    await change(cell, 'Dev');
    await key(cell, 'Enter');
    await change(cell, 'draft');
    await key(cell, 'z', { metaKey: true });
    expect(cell.value).toBe('Dev');
    expect(model.execute).toHaveBeenCalledTimes(1);
    await key(cell, 'z', { metaKey: true });
    expect(model.execute.mock.calls[1]?.[0]).toEqual([{ type: 'page.setFields', id: 'r3', properties: { status: 'o2' }, extra: {}, now: Date.now() }]);
  });

  it('creates the typed option instead of taking a substring match', async () => {
    const model = mount();
    await show();
    await click(byLabel('Status of Three'));
    const search = byLabel<HTMLInputElement>('Option');
    await change(search, 'clo');
    await key(search, 'Enter');
    const [definition, write] = model.execute.mock.calls[0]![0];
    const option = lastDatabase(model).properties.find((item) => item.id === 'status')!.options.at(-1)!;
    expect(option).toMatchObject({ name: 'clo', color: 'orange' });
    expect(definition?.type).toBe('database.set');
    expect(write).toEqual({ type: 'page.setProperties', id: 'r3', values: { status: option.id }, now: Date.now() });
    await click(byLabel('Status of Three'));
    await click(byText('[role="option"]', 'clo'));
    expect(model.page('r3').properties.status ?? null).toBe(null);
  });

  it('takes the option the arrow keys highlighted on Enter, and creates nothing', async () => {
    const model = mount();
    await show();
    await click(byLabel('Status of Three'));
    const search = byLabel<HTMLInputElement>('Option');
    await change(search, 'clo');
    await key(search, 'ArrowDown');
    expect(byText('[role="option"]', 'Closed').hasAttribute('data-highlighted')).toBe(true);
    await key(search, 'Enter');
    // Three has Closed already, which choosing it again clears; no option is added to the definition
    expect(model.execute.mock.calls.flatMap((call) => call[0]).some((command) => command.type === 'database.set')).toBe(false);
    expect(model.page('r3').properties.status ?? null).toBe(null);
  });

  it('opens all rows of a crowded day without exposing create in reading mode', async () => {
    const items = Array.from({ length: 6 }, (_, i) => ({ id: `r${i}`, title: `Row ${i}`, properties: { when: '2026-11-10' } }));
    mount({ views: [{ ...table, type: 'calendar', dateProp: 'when' }] }, items);
    const root = await show(false);
    expect(root.querySelectorAll('.db-day .db-event')).toHaveLength(2);
    await click(byLabel('11/10/2026, 6 rows'));
    expect([...document.querySelectorAll('.db-day-detail .db-event')].map((node) => node.textContent)).toEqual(items.map((item) => item.title));
    expect(document.querySelector('.db-day-detail .link-button')).toBeNull();
  });

  it('keeps range rows out of days and writes a drop on the exact day', async () => {
    const model = mount({ views: [{ ...table, type: 'calendar', dateProp: 'when' }] });
    const root = await show();
    expect([...root.querySelectorAll('.db-event')].map((event) => event.textContent)).toEqual(['One']);
    const date = byLabel('New row on 11/18/2026').closest<HTMLElement>('.db-day')!;
    const transfer = new DataTransfer();
    const drag = (type: string, target: Element) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'dataTransfer', { value: transfer });
      return act(async () => target.dispatchEvent(event));
    };
    await drag('dragstart', root.querySelector('.db-event')!);
    expect(transfer.getData(DRAG)).toBe('r1');
    await drag('dragover', date);
    expect(date.classList.contains('is-over')).toBe(true);
    await drag('drop', date);
    expect(date.classList.contains('is-over')).toBe(false);
    expect(model.execute.mock.calls[0]?.[0]).toEqual([{ type: 'page.setProperties', id: 'r1', values: { when: '2026-11-18' }, now: Date.now() }]);
  });

  it('migrates each stored select to its name in the same type-change batch', async () => {
    const model = mount();
    await show();
    await click(byText('.db-header', 'Status'));
    await click(byLabel('Type'));
    await click(byText('[role="option"]', 'Text'));
    expect(model.execute).toHaveBeenCalledTimes(1);
    const [definition, ...values] = model.execute.mock.calls[0]![0];
    expect(definition?.type).toBe('database.set');
    expect(values).toEqual(rows.map((row, index) => ({ type: 'page.setProperties', id: row.id, values: { status: index === 0 ? 'Open' : 'Closed' }, now: Date.now() })));
  });

  it('remembers the exact dismissed frontmatter keys, not a blanket dismissal', async () => {
    const extra = { K1: 'a', K2: 'b', K3: 'c', K4: 'd', K5: 'e' };
    const model = mount({}, [{ id: 'r1', title: 'One', extra }]);
    const root = await show();
    expect(root.querySelector('.db-suggest span')?.textContent).toBe('Your pages have 5 properties that are not columns yet: K1, K2, K3, K4 and 1 more.');
    await click(byLabel('Dismiss'));
    expect(root.querySelector('.db-suggest')).toBeNull();
    expect(model.execute).not.toHaveBeenCalled();
    expect(localStorage.getItem('basa.columns-dismissed.db')).toBe('K1\nK2\nK3\nK4\nK5');
    await act(async () => { run({ type: 'page.setFields', id: 'r1', extra: { ...extra, K6: 'f' }, now: Date.now() }); });
    expect(root.querySelector('.db-suggest span')?.textContent).toBe('Your pages have 6 properties that are not columns yet: K1, K2, K3, K4 and 2 more.');
  });

  it('refuses duplicate names but accepts Title as a custom property', async () => {
    const model = mount();
    await show();
    await click(byLabel('Add a property'));
    const name = byLabel<HTMLInputElement>('New property name');
    const submit = byText<HTMLButtonElement>('button[type="submit"]', 'Add');
    expect(submit.disabled).toBe(true);
    await change(name, ' role ');
    await click(submit);
    expect(model.execute).not.toHaveBeenCalled();
    expect(getHost().toast).toHaveBeenCalledExactlyOnceWith('“role” is already used, choose another name.', { tone: 'error' });
    expect(document.body.contains(name)).toBe(true);
    await change(name, ' Title ');
    await click(submit);
    expect(model.database().properties.at(-1)).toMatchObject({ name: 'Title', type: 'text' });
  });

  it('updates an option colour and removes its definition without rewriting row values', async () => {
    const model = mount();
    await show();
    await click(byText('.db-header', 'Status'));
    await choose('Colour', 'Red');
    expect(model.database().properties.find((prop) => prop.id === 'status')?.options[0]).toMatchObject({ id: 'o1', color: 'red' });
    await click(byLabel('Delete option Closed'));
    expect(model.database().properties.find((prop) => prop.id === 'status')?.options.map((option) => option.id)).toEqual(['o1']);
    expect(model.page('r2').properties.status).toBe('o2');
    expect(model.execute.mock.calls.map(([batch]) => batch.map((command) => command.type))).toEqual([['database.set'], ['database.set']]);
  });

  it('keeps the cell unchanged and reports one error when the host refuses', async () => {
    const model = mount();
    const error = 'Status has no option "zzz"';
    model.execute.mockReturnValueOnce({ ok: false, error });
    await show();
    const cell = byLabel<HTMLInputElement>('Role of Three');
    await change(cell, 'Dev');
    await key(cell, 'Enter');
    expect(cell.value).toBe('');
    expect(getHost().toast).toHaveBeenCalledExactlyOnceWith(error, { tone: 'error' });
  });
});
