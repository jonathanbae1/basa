// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView, findViewByRef } from './DatabaseView';
import { EmbeddedDatabase } from './EmbeddedDatabase';
import {
  act, byLabel, byText, change, choose, cleanup, click, createElement, key, labelled, lastDatabase, livePage, mountDatabase, render,
} from './testkit';
import type { RowInput } from './testkit';
import { preloadOverlays } from '../lazyOverlay';

await preloadOverlays();

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const view = (id: string, extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id, type: 'table', name: id, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const options = [
  { id: 'o1', name: 'Open', color: 'blue' as const },
  { id: 'o2', name: 'Closed', color: 'green' as const },
];
const properties: PropDef[] = [
  { id: 'role', name: 'Role', type: 'text', options: [], description: 'The job title' },
  { id: 'n', name: 'Count', type: 'number', options: [] },
  { id: 'calc', name: 'Double', type: 'formula', formula: 'prop("Count") * 2', result: 'number', options: [] },
  { id: 'bad', name: 'Broken', type: 'formula', formula: 'prop("Nope")', result: 'text', options: [] },
  { id: 'made', name: 'Made', type: 'created', options: [] },
  { id: 'seen', name: 'Seen', type: 'edited', dateFormat: 'MMM d', options: [] },
  { id: 'when', name: 'When', type: 'date', dateFormat: 'MMM d', options: [] },
  { id: 'status', name: 'Status', type: 'select', options },
];
const rows: RowInput[] = [
  { id: 'r1', title: 'One', properties: { role: 'Engineer', n: 2, when: '2026-04-08', status: 'o1' }, createdAt: Date.UTC(2026, 3, 8, 9, 30), updatedAt: Date.UTC(2026, 3, 9, 1, 0) },
  { id: 'r2', title: 'Two', properties: { n: 5, status: 'o2' }, createdAt: Date.UTC(2026, 3, 1), updatedAt: Date.UTC(2026, 3, 2) },
  { id: 'r3', title: 'Three', properties: { status: 'o2' } },
  { id: 'r4', title: 'Four', properties: {} },
];

async function open(views: ViewDef[], extra: Partial<DatabaseDef> = {}, editable = true) {
  const mounted = mountDatabase({ properties, views, ...extra }, rows);
  await render(livePage((page) => createElement(DatabaseView, { page, editable })));
  return mounted;
}
const headers = () => [...document.querySelectorAll<HTMLElement>('thead th')];
const header = (name: string) => headers().find((th) => th.textContent === name)!;
const firstRowCells = () => [...document.querySelectorAll<HTMLElement>('tbody tr:first-child td')];

describe('switching an embedded database', () => {
  it('keeps rows beyond the first screen editable when switching to a large table', async () => {
    const records = Array.from({ length: 80 }, (_, i) => ({ id: `p${i}`, title: `Site ${i}`, properties: { n: i } }));
    const mounted = mountDatabase({ properties, views: [view('Cards', { type: 'gallery', properties: ['role'] }), view('Table', { properties: ['n', 'calc'] })] }, records);
    await render(createElement(EmbeddedDatabase, { pageId: 'db', editable: true }));
    await click(byText('button', 'Table'));
    const last = document.querySelector<HTMLElement>('tr[data-database-row-id="p79"]')!;
    expect(last.querySelector('td:nth-child(3)')!.textContent).toBe('158');
    const title = last.querySelector<HTMLInputElement>('.db-title-input')!;
    await change(title, 'Last location');
    await key(title, 'Enter');
    expect(mounted.page('p79').title).toBe('Last location');
  });

  it('takes focus before the mouse can reveal a distant prose caret and resolves the newly visible columns', async () => {
    mountDatabase({ properties, views: [view('Notes', { properties: ['role'] }), view('Results', { properties: ['calc', 'n'], wrap: true })] }, rows);
    await render(createElement('div', { className: 'page-scroll' },
      createElement('div', { contentEditable: true, suppressContentEditableWarning: true, tabIndex: 0 },
        createElement('div', { contentEditable: false }, createElement(EmbeddedDatabase, { pageId: 'db', editable: true })))));
    const page = document.querySelector<HTMLElement>('.page-scroll')!;
    page.querySelector<HTMLElement>('[contenteditable=true]')!.focus();
    page.scrollTop = 780;
    const tab = byText('button', 'Results');
    const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    tab.querySelector('.db-tab-label')!.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(tab);
    await click(tab);
    expect(page.scrollTop).toBe(780);
    expect(firstRowCells()[1]!.textContent).toBe('4');
    expect(firstRowCells()[2]!.querySelector('input')!.value).toBe('2');
    const field = firstRowCells()[0]!.querySelector('textarea')!;
    expect(field.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))).toBe(true);
  });
});

describe('table: property descriptions', () => {
  it('shows a property description as the tooltip of its header, and the name when there is none', async () => {
    await open([view('t')]);
    expect(header('Role').querySelector('.db-header')!.getAttribute('title')).toBe('The job title');
    expect(header('Count').querySelector('.db-header')!.getAttribute('title')).toBe('Count');
  });
});

describe('table: columns of the view', () => {
  it('shows the listed properties in the listed order', async () => {
    await open([view('t', { properties: ['status', 'role'] })], {}, true);
    expect(headers().map((th) => th.textContent).filter(Boolean)).toEqual(['Name', 'Status', 'Role']);
  });

  it('shows every property but the hidden ones when the view lists none', async () => {
    await open([view('t', { hidden: ['calc', 'bad', 'made', 'seen', 'when', 'status', 'n'] })]);
    expect(headers().map((th) => th.textContent).filter(Boolean)).toEqual(['Name', 'Role']);
  });
});

describe('table: frozen columns', () => {
  it('keeps the first columns in place, each after the width of those before it', async () => {
    await open([view('t', { properties: ['role', 'n', 'calc'], frozen: 2 })]);
    const [name, role, count] = headers();
    expect(name!.classList.contains('is-frozen')).toBe(true);
    expect(name!.style.left).toBe('0px');
    expect(role!.classList.contains('is-frozen')).toBe(true);
    expect(role!.style.left).toBe('260px');
    expect(role!.classList.contains('is-frozen-last')).toBe(true);
    expect(name!.classList.contains('is-frozen-last')).toBe(false);
    expect(count!.classList.contains('is-frozen')).toBe(false);
    const cells = firstRowCells();
    expect(cells[0]!.classList.contains('is-frozen')).toBe(true);
    expect(cells[1]!.style.left).toBe('260px');
    expect(cells[2]!.classList.contains('is-frozen')).toBe(false);
  });

  it('uses a saved column width in the offset', async () => {
    await open([view('t', { properties: ['role', 'n'], frozen: 3, widths: { role: 220 } })]);
    const [, role, count] = headers();
    expect(role!.style.left).toBe('260px');
    expect(count!.style.left).toBe('480px');
  });

  it('freezes nothing without `frozen`', async () => {
    await open([view('t', { properties: ['role'] })]);
    expect(document.querySelectorAll('.is-frozen')).toHaveLength(0);
  });
});

describe('table: scrolling sideways without a trackpad', () => {
  const scroller = () => document.querySelector<HTMLElement>('.db-scroll-frame > .db-table-wrap')!;
  const hint = () => document.querySelector<HTMLElement>('.db-scroll-hint')!;
  // happy-dom lays nothing out: give the scroller the sizes a browser would
  async function overflow(width: number, scrollWidth: number) {
    const wrap = scroller();
    Object.defineProperty(wrap, 'clientWidth', { configurable: true, value: width });
    Object.defineProperty(wrap, 'scrollWidth', { configurable: true, value: scrollWidth });
    wrap.scrollTo = ((options: ScrollToOptions) => { wrap.scrollLeft = options.left ?? 0; wrap.dispatchEvent(new Event('scroll')); }) as typeof wrap.scrollTo;
    await act(async () => { wrap.dispatchEvent(new Event('scroll')); });
  }

  it('leaves trackpad movement native over a cell and only translates a vertical Shift-wheel', async () => {
    await open([view('t', { properties: ['role'], wrap: true })]);
    await overflow(500, 1300);
    const cell = scroller().querySelector<HTMLElement>('tbody .prop-input')!;
    const wheel = (dx: number, dy: number, shiftKey: boolean) => {
      const event = new WheelEvent('wheel', { deltaX: dx, deltaY: dy, bubbles: true, cancelable: true });
      // happy-dom's WheelEvent constructor doesn't copy mouse modifiers.
      Object.defineProperty(event, 'shiftKey', { value: shiftKey });
      cell.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(wheel(20, 0, false)).toBe(false);
    expect(wheel(0, 20, false)).toBe(false);
    expect(scroller().scrollLeft).toBe(0);
    cell.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift', shiftKey: true, bubbles: true }));
    expect(wheel(20, 0, true)).toBe(false);
    expect(wheel(0, 20, true)).toBe(true);
    expect(scroller().scrollLeft).toBe(20);
    cell.dispatchEvent(new KeyboardEvent('keyup', { key: 'Shift', bubbles: true }));
    expect(wheel(20, 0, false)).toBe(false);
    expect(scroller().scrollLeft).toBe(20);
  });

  it('shows the hint and the arrows only while the table overflows, and the arrows move it', async () => {
    await open([view('t', { properties: ['role', 'n'] })]);
    expect(hint().hidden).toBe(true);
    expect(document.querySelector<HTMLElement>('.db-scroll-row')!.querySelector('.db-hidden-groups')).toBeNull();
    await overflow(500, 1300);
    expect(hint().hidden).toBe(false);
    await click(byLabel('Scroll right'));
    expect(scroller().scrollLeft).toBe(400);
    expect(scroller().parentElement!.hasAttribute('data-shade-start')).toBe(true);
    await click(byLabel('Scroll right'));
    await click(byLabel('Scroll right'));
    expect(scroller().scrollLeft).toBe(800);
    expect(byLabel<HTMLButtonElement>('Scroll right').disabled).toBe(true);
    expect(scroller().parentElement!.hasAttribute('data-shade-end')).toBe(false);
  });

  it('starts the left shade after the frozen columns', async () => {
    await open([view('t', { properties: ['role', 'n'], frozen: 2 })]);
    expect(scroller().parentElement!.style.getPropertyValue('--db-shade-start')).toBe('440px');
  });
});

describe('table: wrapping', () => {
  it('wraps text cells into text areas when the view says wrap, and keeps one-line inputs otherwise', async () => {
    await open([view('t', { properties: ['role'], wrap: true })]);
    expect(document.querySelector('.db-table')!.classList.contains('is-wrap')).toBe(true);
    expect(firstRowCells()[1]!.querySelector('textarea')).not.toBeNull();
    expect(firstRowCells()[0]!.querySelector('textarea')).not.toBeNull();
    cleanup();
    await open([view('t', { properties: ['role'] })]);
    expect(document.querySelector('.db-table')!.classList.contains('is-wrap')).toBe(false);
    expect(firstRowCells()[1]!.querySelector('textarea')).toBeNull();
    expect(firstRowCells()[1]!.querySelector('input')).not.toBeNull();
  });

  it('a wrapped cell still saves what was typed', async () => {
    const mounted = await open([view('t', { properties: ['role'], wrap: true })]);
    const area = firstRowCells()[1]!.querySelector('textarea')!;
    await change(area, 'Designer');
    await key(area, 'Enter');
    expect(mounted.page('r1').properties['role']).toBe('Designer');
  });
});

describe('table: cells that are never typed', () => {
  it('shows stored IDs as read-only badges, with or without a prefix', async () => {
    mountDatabase({ properties: [
      { id: 'ticket', name: 'Ticket', type: 'id', options: [], prefix: 'BUG' },
      { id: 'seq', name: 'Sequence', type: 'id', options: [] },
    ], views: [view('t')] }, [{ id: 'a', title: 'Issue', properties: { ticket: 'BUG-12', seq: '7' } }]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const cells = firstRowCells().slice(1, 3);
    expect(cells.map((cell) => cell.querySelector('.prop-id')?.textContent)).toEqual(['BUG-12', '7']);
    for (const cell of cells) expect(cell.querySelector('input, textarea, button')).toBeNull();
  });

  beforeEach(() => undefined);

  it('shows a formula worked out from the row', async () => {
    mountDatabase({ properties, views: [view('t', { properties: ['n', 'calc'] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const first = firstRowCells();
    expect(first[2]!.textContent).toBe('4');
    expect(first[2]!.querySelector('input')).toBeNull();
  });

  it('shows the error of a failing formula in its cell', async () => {
    mountDatabase({ properties, views: [view('t', { properties: ['bad'] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const cell = firstRowCells()[1]!;
    expect(cell.querySelector('.prop-error')).not.toBeNull();
    expect(cell.textContent).toMatch(/^Error: ./);
  });

  it('shows the creation time of the row page and its last edit, in the property format', async () => {
    mountDatabase({ properties, views: [view('t', { properties: ['made', 'seen'] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const first = firstRowCells();
    expect(first[1]!.textContent).toBe('2026-04-08 09:30');
    expect(first[2]!.textContent).toBe('Apr 9');
    expect(first[1]!.querySelector('input')).toBeNull();
  });
});

describe('table: date format', () => {
  it('shows a date in the format of its property and opens the picker when it is clicked', async () => {
    mountDatabase({ properties, views: [view('t', { properties: ['when'] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const cell = firstRowCells()[1]!;
    expect(cell.textContent).toBe('Apr 8');
    expect(cell.querySelector('input')).toBeNull();
    await click(cell.querySelector('button')!);
    expect(document.querySelector<HTMLElement>('.date-popover .is-chosen')!.dataset.day).toBe('2026-04-08');
  });
});

describe('the database description', () => {
  // a full page shows it under its title (App); a linked or inline view shows it at its top
  const openEmbedded = async (extra: Partial<DatabaseDef> = {}, editable = true) => {
    const mounted = mountDatabase({ properties, views: [view('t')], ...extra }, rows);
    await render(createElement(EmbeddedDatabase, { pageId: 'db', editable, view: null }));
    return mounted;
  };

  it('is not drawn by the database view of a full page, whose title it sits under', async () => {
    await open([view('t')], { description: 'Where I apply' });
    expect(labelled('Description')).toBe(false);
  });

  it('shows at the top of an embedded view and is typed in place', async () => {
    const mounted = await openEmbedded({ description: 'Where I apply' });
    const field = byLabel<HTMLTextAreaElement>('Description');
    expect(field.value).toBe('Where I apply');
    expect(document.querySelector('.database')!.firstElementChild).toBe(field);
    await change(field, 'Jobs and leads');
    await key(field, 'Enter');
    expect(lastDatabase(mounted).description).toBe('Jobs and leads');
    expect(mounted.database().properties).toHaveLength(properties.length);
  });

  it('can be emptied, which leaves the key out', async () => {
    const mounted = await openEmbedded({ description: 'Where I apply' });
    const field = byLabel<HTMLTextAreaElement>('Description');
    await change(field, '');
    await key(field, 'Enter');
    expect('description' in lastDatabase(mounted)).toBe(false);
  });

  it('offers an empty field to type in only where the database can be edited', async () => {
    await openEmbedded();
    expect(byLabel<HTMLTextAreaElement>('Description').placeholder).toBe('Add a description');
    cleanup();
    await openEmbedded({}, false);
    expect(labelled('Description')).toBe(false);
  });

  it('shows read-only text for a database that can not be edited', async () => {
    await openEmbedded({ description: 'Where I apply' }, false);
    expect(byLabel<HTMLTextAreaElement>('Description').readOnly).toBe(true);
  });
});

describe('page icons in list and timeline views', () => {
  it('shows list rows without plain page icons until enabled, while keeping their own icons', async () => {
    const mounted = mountDatabase({ properties, views: [view('l', { type: 'list' })] }, rows.slice(0, 2), [
      { id: 'r5', path: 'r5.md', title: 'Five', icon: '🍎', parent: 'db', properties: {} },
    ]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const icons = () => [...document.querySelectorAll('.db-list .tree-icon')].map((icon) => icon.textContent);
    expect(icons()).toEqual(['🍎']);
    await click(byText('button', 'Layout'));
    await click(byLabel('Show page icons'));
    expect(lastDatabase(mounted).views[0]!.pageIcons).toBe(true);
    expect(icons()).toHaveLength(3);
  });

  it('shows timeline dated and undated rows without plain page icons until enabled, while keeping their own icons', async () => {
    const mounted = mountDatabase({ properties, views: [view('t', { type: 'timeline', dateProp: 'when' })] }, rows.slice(0, 2), [
      { id: 'r5', path: 'r5.md', title: 'Five', icon: '🍎', parent: 'db', properties: { when: '2026-04-09' } },
      { id: 'r6', path: 'r6.md', title: 'Six', icon: '🍊', parent: 'db', properties: {} },
    ]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const icons = (selector: string) => [...document.querySelectorAll(`${selector} .tree-icon`)].map((icon) => icon.textContent);
    expect(icons('.db-tl-titles')).toEqual(['🍎']);
    expect(icons('.db-tl-nodate')).toEqual(['🍊']);
    await click(byText('button', 'Timeline'));
    await click(byLabel('Show page icons'));
    expect(lastDatabase(mounted).views[0]!.pageIcons).toBe(true);
    expect(icons('.db-tl-titles')).toHaveLength(2);
    expect(icons('.db-tl-nodate')).toHaveLength(2);
  });
});

describe('the Layout panel of a table', () => {
  const layout = () => click(byText('button', 'Layout'));

  it('toggles wrapping', async () => {
    const mounted = await open([view('t', { properties: ['role'] })]);
    await layout();
    const toggle = byLabel('Wrap cells');
    expect(toggle.getAttribute('aria-checked')).toBe('false');
    await click(toggle);
    expect(lastDatabase(mounted).views[0]!.wrap).toBe(true);
    expect(byLabel('Wrap cells').getAttribute('aria-checked')).toBe('true');
    await click(byLabel('Wrap cells'));
    expect(lastDatabase(mounted).views[0]!.wrap).toBeFalsy();
  });

  it('shows rows without page icons unless the view turns them on; a row keeps an icon of its own', async () => {
    const mounted = mountDatabase({ properties, views: [view('t')] }, rows.slice(0, 2), [
      { id: 'r5', path: 'r5.md', title: 'Five', icon: '🍎', parent: 'db', properties: {} },
    ]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const icons = () => [...document.querySelectorAll('.db-title .tree-icon')].map((icon) => icon.textContent);
    expect(icons()).toEqual(['🍎']);
    await layout();
    await click(byLabel('Show page icons'));
    expect(lastDatabase(mounted).views[0]!.pageIcons).toBe(true);
    expect(icons()).toHaveLength(3);
  });

  it('freezes the Name column or more, and takes the freeze away', async () => {
    const mounted = await open([view('t', { properties: ['role', 'n'] })]);
    await layout();
    await click(byLabel('Frozen columns'));
    expect([...document.querySelectorAll('[role="option"]')].map((option) => option.textContent)).toEqual(['None', 'Name column', 'First 2 columns', 'First 3 columns']);
    await click(byText('[role="option"]', 'First 2 columns'));
    expect(lastDatabase(mounted).views[0]!.frozen).toBe(2);
    expect(header('Role').classList.contains('is-frozen')).toBe(true);
    await choose('Frozen columns', 'None');
    expect('frozen' in lastDatabase(mounted).views[0]!).toBe(false);
    expect(document.querySelectorAll('.is-frozen')).toHaveLength(0);
  });
});

describe('relative dates reach the engine with the local day', () => {
  it('a filter on or after today hides a day in the past, one on or before shows it', async () => {
    const rule = (op: 'lte' | 'gte') => ({ id: 'f', prop: 'when', op, value: null, relative: 'today' as const });
    mountDatabase({ properties, views: [view('t', { filters: [rule('gte')] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    expect(document.querySelector('.db-count')!.textContent).toBe('0 of 4 rows');
    cleanup();
    mountDatabase({ properties, views: [view('t', { filters: [rule('lte')] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    expect(document.querySelector('.db-count')!.textContent).toBe('1 of 4 rows');
  });

  it('any of keeps a row that matches one filter', async () => {
    const filters = [
      { id: 'a', prop: 'status', op: 'is' as const, value: 'o1' },
      { id: 'b', prop: 'status', op: 'is' as const, value: 'o2' },
    ];
    mountDatabase({ properties, views: [view('t', { filters })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    expect(document.querySelector('.db-count')!.textContent).toBe('0 of 4 rows');
    cleanup();
    mountDatabase({ properties, views: [view('t', { filters, filterMode: 'or' })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    expect(document.querySelector('.db-count')!.textContent).toBe('3 of 4 rows');
  });
});

describe('findViewByRef', () => {
  const database: DatabaseDef = { properties: [], views: [view('v1', { name: 'Board' }), view('v2', { name: 'Table' })] };
  it('finds a view by id, then by name regardless of case', () => {
    expect(findViewByRef(database, 'v2')!.id).toBe('v2');
    expect(findViewByRef(database, 'board')!.id).toBe('v1');
    expect(findViewByRef(database, ' Table ')!.id).toBe('v2');
  });
  it('returns null for nothing and for a view that is not there', () => {
    expect(findViewByRef(database, null)).toBeNull();
    expect(findViewByRef(database, '')).toBeNull();
    expect(findViewByRef(database, 'Gallery')).toBeNull();
  });
});
