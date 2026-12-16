// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { DRAG } from './Cards';
import { prefsKey, readViewPrefs } from './viewPrefs';
import { act, TEST_VAULT, byLabel, byText, change, click, cleanup, createElement, key, labelled, lastDatabase, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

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
const board = (extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id: 'b', type: 'board', name: 'Board', filters: [], sorts: [], groupBy: 'status', dateProp: null, hidden: [], ...extra }) as ViewDef;
const rows: RowInput[] = [
  { id: 'r1', properties: { status: 'o1' } },
  { id: 'r2', properties: { status: 'o2' } },
  { id: 'r3', properties: { status: 'o2' } },
  { id: 'r4', properties: {} },
];

async function open(view: ViewDef, editable = true) {
  const database: DatabaseDef = { properties: [status], views: [view] };
  const mounted = mountDatabase(database, rows);
  await render(livePage((page) => createElement(DatabaseView, { page, editable })));
  return mounted;
}
const columns = () => [...document.querySelectorAll<HTMLElement>('.db-board > section')];
const labels = () => columns().map((column) => column.getAttribute('aria-label'));
const counts = () => columns().map((column) => column.querySelector('.db-column-count')!.textContent);

describe('board columns', () => {
  it('show how many cards they hold', async () => {
    await open(board());
    expect(labels()).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect(counts()).toEqual(['1', '1', '2', '0']);
    expect(byLabel('2 rows in this column')).toBeTruthy();
  });

  it('follow the order the view gives them', async () => {
    await open(board({ groupOrder: ['o3', 'o2'] }));
    expect(labels()).toEqual(['No status', 'Later', 'Closed', 'Open']);
  });
});

// the one button of the board that lists what it hides, with the count
const hiddenButton = () => document.querySelector<HTMLButtonElement>('.db-hidden-groups');

describe('hiding a column', () => {
  it('writes groupHidden, takes the column off the board and lists it under Hidden groups with its count', async () => {
    const mounted = await open(board());
    expect(hiddenButton()).toBeNull();
    await click(byLabel('Hide Closed'));
    expect(lastDatabase(mounted).views[0]!.groupHidden).toEqual(['o2']);
    expect(labels()).toEqual(['No status', 'Open', 'Later']);
    expect(hiddenButton()!.textContent).toBe('Hidden group · 1');
    await click(hiddenButton()!);
    const hidden = byLabel('Hidden groups');
    expect(hidden.textContent).toContain('Closed');
    expect(hidden.textContent).toContain('2');
    expect(document.querySelector('.db-hidden-columns')).toBe(hidden);
  });

  it('brings it back and leaves groupHidden out when no column is hidden', async () => {
    const mounted = await open(board({ groupHidden: ['o2'] }));
    expect(labels()).toEqual(['No status', 'Open', 'Later']);
    await click(hiddenButton()!);
    await click(byLabel('Show Closed'));
    expect(labels()).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect('groupHidden' in lastDatabase(mounted).views[0]!).toBe(false);
    expect(hiddenButton()).toBeNull();
    expect(labelled('Hidden groups')).toBe(false);
  });

  it('is still there to restore the last visible group when nothing overflows', async () => {
    const mounted = await open(board({ groupHidden: ['', 'o1', 'o2'] }));
    expect(labels()).toEqual(['Later']);
    await click(byLabel('Hide Later'));
    expect(labels()).toEqual([]);
    expect(document.querySelector<HTMLElement>('.db-scroll-hint')!.hidden).toBe(true);
    expect(hiddenButton()!.textContent).toBe('Hidden groups · 4');
    await click(hiddenButton()!);
    expect(document.querySelectorAll('.db-hidden-columns li')).toHaveLength(4);
    await click(byText('button', 'Show all'));
    expect(labels()).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect('groupHidden' in lastDatabase(mounted).views[0]!).toBe(false);
    expect(hiddenButton()).toBeNull();
  });

  it('offers Show all only for two groups or more', async () => {
    await open(board({ groupHidden: ['o2'] }));
    await click(hiddenButton()!);
    expect(() => byText('button', 'Show all')).toThrow();
  });

  it('hides the column of cards without a value as the empty string', async () => {
    const mounted = await open(board());
    await click(byLabel('Hide No status'));
    expect(lastDatabase(mounted).views[0]!.groupHidden).toEqual(['']);
    expect(labels()).toEqual(['Open', 'Closed', 'Later']);
  });

  it('keeps the other columns hidden when one is shown', async () => {
    const mounted = await open(board({ groupHidden: ['o1', 'o2'] }));
    await click(hiddenButton()!);
    await click(byLabel('Show Open'));
    expect(lastDatabase(mounted).views[0]!.groupHidden).toEqual(['o2']);
  });
});

describe('moving a column', () => {
  const grips = () => [...document.querySelectorAll<HTMLButtonElement>('.db-column-grip')];

  it('writes groupOrder with every column key, the one without a value as the empty string', async () => {
    const mounted = await open(board());
    // the grips are in column order: No status, Open, Closed, Later
    await key(grips()[1]!, 'ArrowRight');
    expect(lastDatabase(mounted).views[0]!.groupOrder).toEqual(['', 'o2', 'o1', 'o3']);
    expect(labels()).toEqual(['No status', 'Closed', 'Open', 'Later']);
  });

  it('moves a column to the front with the left arrow', async () => {
    const mounted = await open(board());
    await key(grips()[1]!, 'ArrowLeft');
    expect(lastDatabase(mounted).views[0]!.groupOrder).toEqual(['o1', '', 'o2', 'o3']);
    expect(labels()).toEqual(['Open', 'No status', 'Closed', 'Later']);
  });

  it('does nothing at either end', async () => {
    const mounted = await open(board());
    await key(grips()[0]!, 'ArrowLeft');
    await key(grips()[3]!, 'ArrowRight');
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('keeps hidden columns in the order it writes', async () => {
    const mounted = await open(board({ groupHidden: ['o2'] }));
    // visible: No status, Open, Later. moving Later left of Open writes the hidden column too
    await key(grips()[2]!, 'ArrowLeft');
    expect(lastDatabase(mounted).views[0]!.groupOrder).toEqual(['', 'o3', 'o1', 'o2']);
  });
});

describe('a board that can not be edited', () => {
  it('has no grips and no hide buttons, and a hidden column can not be shown', async () => {
    await open(board({ groupHidden: ['o2'] }), false);
    expect(document.querySelectorAll('.db-column-grip, .db-column-hide')).toHaveLength(0);
    await click(hiddenButton()!);
    expect(byLabel<HTMLButtonElement>('Show Closed').disabled).toBe(true);
    expect(counts()).toEqual(['1', '1', '0']);
  });
});

describe('sub-groups', () => {
  const priority: PropDef = {
    id: 'priority',
    name: 'Priority',
    type: 'select',
    options: [
      { id: 'p1', name: 'High', color: 'red' },
      { id: 'p2', name: 'Low', color: 'gray' },
    ],
  };
  const laneRows: RowInput[] = [
    { id: 'r1', properties: { status: 'o1', priority: 'p1' } },
    { id: 'r2', properties: { status: 'o2', priority: 'p1' } },
    { id: 'r3', properties: { status: 'o2', priority: 'p2' } },
    { id: 'r4', properties: { status: 'o1' } },
  ];
  async function openLanes(view: ViewDef) {
    const database: DatabaseDef = { properties: [status, priority], views: [view] };
    const mounted = mountDatabase(database, laneRows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    return mounted;
  }
  const lanes = () => [...document.querySelectorAll<HTMLElement>('.db-lane')];
  const cardsIn = (lane: HTMLElement, column: string) =>
    [...(lane.querySelector(`section[aria-label="${column}"]`)?.querySelectorAll('[draggable="true"]') ?? [])].length;

  it('has a lane for each option of the sub-group property, the cards without one first', async () => {
    await openLanes(board({ subGroupBy: 'priority' }));
    expect(lanes().map((lane) => lane.getAttribute('aria-label'))).toEqual(['No priority', 'High', 'Low']);
  });

  it('cuts every lane into the same columns and puts each card in the lane of its value', async () => {
    await openLanes(board({ subGroupBy: 'priority' }));
    const [none, high, low] = lanes();
    for (const lane of lanes()) {
      expect([...lane.querySelectorAll('.db-board > section')].map((column) => column.getAttribute('aria-label'))).toEqual(['Open', 'Closed', 'Later']);
    }
    expect([cardsIn(none!, 'Open'), cardsIn(none!, 'Closed')]).toEqual([1, 0]);
    expect([cardsIn(high!, 'Open'), cardsIn(high!, 'Closed')]).toEqual([1, 1]);
    expect([cardsIn(low!, 'Open'), cardsIn(low!, 'Closed')]).toEqual([0, 1]);
  });

  it('is a plain board when no sub-group is set', async () => {
    await openLanes(board());
    expect(lanes()).toHaveLength(0);
    expect(document.querySelectorAll('.db-board > section').length).toBeGreaterThan(0);
  });

  it('sets the column property and the lane property of a card dropped in another lane, in one command', async () => {
    const mounted = await openLanes(board({ subGroupBy: 'priority' }));
    const target = lanes()[2]!.querySelector<HTMLElement>('section[aria-label="Open"]')!;
    // the dom's drag event takes no data transfer here, so the event carries a stand-in
    const drop = new Event('drop', { bubbles: true });
    Object.defineProperty(drop, 'dataTransfer', { value: { types: [DRAG], getData: (type: string) => (type === DRAG ? 'r1' : '') } });
    await act(async () => {
      target.dispatchEvent(drop);
    });
    const written = mounted.execute.mock.calls.flatMap(([commands]) => commands);
    expect(written).toHaveLength(1);
    expect(written[0]).toMatchObject({ type: 'page.setProperties', id: 'r1', values: { status: 'o1', priority: 'p2' } });
    expect(cardsIn(lanes()[2]!, 'Open')).toBe(1);
  });

  it('writes the sub-group property from the layout panel, and clears it with None', async () => {
    const mounted = await openLanes(board());
    await click(byText('button', 'Group'));
    const select = [...document.querySelectorAll<HTMLElement>('label.field')].find((label) => label.querySelector('span')?.textContent === 'Sub-group by')!.querySelector('select')!;
    await change(select, 'priority');
    expect(lastDatabase(mounted).views[0]!.subGroupBy).toBe('priority');
    await change(select, '');
    expect('subGroupBy' in lastDatabase(mounted).views[0]!).toBe(false);
  });
});

describe('the head of a column', () => {
  it('puts the count right after the name, in the one button that collapses the column', async () => {
    await open(board());
    const toggle = document.querySelector<HTMLElement>('section[aria-label="Closed"] .db-column-toggle')!;
    expect([...toggle.children].map((child) => child.className.split(' ')[0])).toEqual(['db-column-dot', 'chip', 'db-column-count']);
    expect(toggle.textContent).toBe('Closed2');
  });
});

describe('collapsing a column', () => {
  const column = (name: string) => document.querySelector<HTMLElement>(`section[aria-label="${name}"]`)!;
  const toggle = (name: string) => column(name).querySelector<HTMLElement>('.db-column-toggle, .db-column-strip')!;

  it('turns it into a strip with its name and count, drops its cards, and writes nothing to the page', async () => {
    const mounted = await open(board());
    await click(toggle('Closed'));
    expect(column('Closed').classList.contains('is-collapsed')).toBe(true);
    const strip = column('Closed').querySelector('.db-column-strip')!;
    expect(strip.textContent).toContain('Closed');
    expect(strip.textContent).toContain('2');
    expect(column('Closed').querySelectorAll('.db-card')).toHaveLength(0);
    expect(column('Open').querySelectorAll('.db-card')).toHaveLength(1);
    expect(readViewPrefs('db', 'b').collapsed).toEqual(['o2']);
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('opens again from the strip, and forgets the column', async () => {
    await open(board());
    await click(toggle('Closed'));
    await click(toggle('Closed'));
    expect(column('Closed').classList.contains('is-collapsed')).toBe(false);
    expect(column('Closed').querySelectorAll('.db-card')).toHaveLength(2);
    expect(localStorage.getItem(prefsKey(TEST_VAULT, 'db', 'b'))).toBeNull();
  });

  it('is remembered by the view, and the column of cards without a value collapses as the empty string', async () => {
    await open(board());
    await click(toggle('No status'));
    cleanup();
    await open(board());
    expect(column('No status').classList.contains('is-collapsed')).toBe(true);
    expect(readViewPrefs('db', 'b').collapsed).toEqual(['']);
  });

  it('still takes a card dropped on it', async () => {
    const mounted = await open(board());
    await click(toggle('Later'));
    const drop = new Event('drop', { bubbles: true });
    Object.defineProperty(drop, 'dataTransfer', { value: { types: [DRAG], getData: (type: string) => (type === DRAG ? 'r1' : '') } });
    await act(async () => {
      column('Later').dispatchEvent(drop);
    });
    const written = mounted.execute.mock.calls.flatMap(([commands]) => commands);
    expect(written[0]).toMatchObject({ type: 'page.setProperties', id: 'r1' });
  });
});

describe('column width', () => {
  const handle = () => document.querySelector<HTMLElement>('.db-column-resize')!;
  const width = () => document.querySelector<HTMLElement>('.db-board')!.style.getPropertyValue('--db-column-w');

  it('is the same default for every column, and a drag handle on a column changes it for all of them', async () => {
    await open(board());
    expect(width()).toBe('270px');
    expect(document.querySelectorAll('.db-column-resize')).toHaveLength(4);
    await key(handle(), 'ArrowRight');
    expect(width()).toBe('286px');
    expect(readViewPrefs('db', 'b').columnWidth).toBe(286);
    await key(handle(), 'ArrowLeft');
    await key(handle(), 'ArrowLeft');
    expect(width()).toBe('254px');
  });

  it('stays within the limits, and goes back to the default with Home', async () => {
    await open(board());
    for (let i = 0; i < 30; i++) await key(handle(), 'ArrowLeft');
    expect(width()).toBe('180px');
    await key(handle(), 'Home');
    expect(width()).toBe('270px');
    expect(localStorage.getItem(prefsKey(TEST_VAULT, 'db', 'b'))).toBeNull();
  });

  it('is not written to the database', async () => {
    const mounted = await open(board());
    await key(handle(), 'ArrowRight');
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('is kept for the view that was changed only', async () => {
    await open(board());
    await key(handle(), 'ArrowRight');
    expect(readViewPrefs('db', 'other').columnWidth).toBe(270);
  });
});

describe('card options in the layout panel', () => {
  const owner: PropDef = { id: 'owner', name: 'Owner', type: 'text', options: [] };
  const plan: PropDef = { id: 'plan', name: 'Plan', type: 'url', options: [] };
  const cardRows: RowInput[] = [
    { id: 'r1', title: 'Card one', properties: { status: 'o1', owner: 'Ann', plan: 'https://github.com/example/basa/blob/main/PLAN.md#top' } },
    { id: 'r2', title: 'Card two', properties: { status: 'o1' } },
  ];
  async function openCards() {
    const mounted = mountDatabase({ properties: [status, owner, plan], views: [board()] }, cardRows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    return mounted;
  }
  const card = (id: string) => document.querySelector<HTMLElement>(`.db-card[data-database-row-id="${id}"]`)!;
  const layout = async () => { await click(byText('button', 'Group')); };

  it('hide a property with no value on a card, and show no names by default', async () => {
    await openCards();
    expect(card('r1').querySelector('.db-card-label')).toBeNull();
    expect(card('r1').querySelector('.db-card-props')!.textContent).toContain('Ann');
    expect(card('r2').querySelector('.db-card-props')).not.toBeNull();
    expect(card('r2').querySelector('.db-card-props')!.childElementCount).toBe(0);
  });

  it('show the url as a chip that opens the address, with the full address as its tooltip', async () => {
    await openCards();
    const chip = card('r1').querySelector<HTMLElement>('.url-chip')!;
    expect(chip.textContent).toBe('github.com/…/PLAN.md#top');
    expect(chip.title).toBe('https://github.com/example/basa/blob/main/PLAN.md#top');
  });

  it('label the properties that have a value when asked, and write nothing to the page', async () => {
    const mounted = await openCards();
    await layout();
    await click(byLabel('Show property names on cards'));
    expect([...card('r1').querySelectorAll('.db-card-label')].map((label) => label.textContent)).toEqual(['Owner', 'Plan']);
    expect(card('r2').querySelector('.db-card-label')).toBeNull();
    expect(readViewPrefs('db', 'b').propertyNames).toBe(true);
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('change the card size', async () => {
    await openCards();
    await layout();
    expect(document.querySelector('.db-board')!.classList.contains('card-medium')).toBe(true);
    await click(byText('button', 'Large'));
    expect(document.querySelector('.db-board')!.classList.contains('card-large')).toBe(true);
    expect(byText('button', 'Large').getAttribute('aria-checked')).toBe('true');
    expect(readViewPrefs('db', 'b').cardSize).toBe('large');
  });

  it('hide the groups without a card, and bring them back', async () => {
    const mounted = await open(board());
    await layout();
    await click(byLabel('Hide empty groups'));
    expect(labels()).toEqual(['No status', 'Open', 'Closed']);
    await click(byLabel('Hide empty groups'));
    expect(labels()).toEqual(['No status', 'Open', 'Closed', 'Later']);
    expect(mounted.execute).not.toHaveBeenCalled();
  });
});

describe('long columns on a board inside a page', () => {
  const many: RowInput[] = Array.from({ length: 90 }, (_, i) => ({ id: `m${i}`, properties: { status: i < 30 ? 'o1' : 'o2' } }));
  async function openMany(embedded: boolean, editable = true) {
    const mounted = mountDatabase({ properties: [status], views: [board()] }, many);
    await render(livePage((page) => createElement(DatabaseView, { page, editable, embedded })));
    return mounted;
  }
  const cardsOf = (name: string) => document.querySelectorAll(`section[aria-label="${name}"] .db-card`).length;
  const moreButton = (name: string) => document.querySelector<HTMLElement>(`section[aria-label="${name}"] .db-show-more`);

  it('shows 25 cards a column and the rest 25 at a time, each column on its own', async () => {
    await openMany(true);
    expect(cardsOf('Open')).toBe(25);
    expect(moreButton('Open')!.textContent).toBe('Show 5 more');
    expect(moreButton('Closed')!.textContent).toBe('Show 25 more (35 more)');
    await click(moreButton('Closed')!);
    expect(cardsOf('Closed')).toBe(50);
    expect(moreButton('Closed')!.textContent).toBe('Show 10 more');
    expect(cardsOf('Open')).toBe(25);
    await click(moreButton('Open')!);
    expect(cardsOf('Open')).toBe(30);
    expect(moreButton('Open')).toBeNull();
  });

  it('counts every card of the column in its head, shown or not', async () => {
    await openMany(true);
    expect(byLabel('30 rows in this column', document.querySelector('section[aria-label="Open"]')!)).toBeTruthy();
  });

  it('shows every card on the page of the database', async () => {
    await openMany(false);
    expect(cardsOf('Open')).toBe(30);
    expect(document.querySelector('.db-show-more')).toBeNull();
  });

  it('still takes a card dropped on a column that shows only part of its cards', async () => {
    const mounted = await openMany(true);
    const drop = new Event('drop', { bubbles: true });
    Object.defineProperty(drop, 'dataTransfer', { value: { types: [DRAG], getData: (type: string) => (type === DRAG ? 'm40' : '') } });
    await act(async () => {
      document.querySelector('section[aria-label="Open"]')!.dispatchEvent(drop);
    });
    expect(mounted.execute.mock.calls.flatMap(([commands]) => commands)[0]).toMatchObject({ type: 'page.setProperties', id: 'm40' });
  });
});

describe('collapsing from the head of a column', () => {
  it('has a button that does what the name of the column does', async () => {
    await open(board());
    await click(byLabel('Collapse Closed'));
    expect(document.querySelector('section[aria-label="Closed"]')!.classList.contains('is-collapsed')).toBe(true);
    expect(readViewPrefs('db', 'b').collapsed).toEqual(['o2']);
  });

  it('is there for a board that can not be edited too', async () => {
    await open(board(), false);
    expect(byLabel('Collapse Closed')).toBeTruthy();
  });
});

describe('scrolling a board sideways without a trackpad', () => {
  const scrollers = () => [...document.querySelectorAll<HTMLElement>('.db-scroll-frame > .db-board')];
  const hint = () => document.querySelector<HTMLElement>('.db-scroll-hint')!;
  // happy-dom lays nothing out: give a scroller the sizes a browser would
  function size(scroller: HTMLElement, scrollWidth: number, clientWidth: number) {
    Object.defineProperty(scroller, 'scrollWidth', { configurable: true, value: scrollWidth });
    Object.defineProperty(scroller, 'clientWidth', { configurable: true, value: clientWidth });
    scroller.scrollTo = ((options: ScrollToOptions) => { scroller.scrollLeft = options.left ?? 0; scroller.dispatchEvent(new Event('scroll')); }) as typeof scroller.scrollTo;
  }
  const scrolled = (scroller: HTMLElement) => act(async () => { scroller.dispatchEvent(new Event('scroll')); });

  it('shows the arrows only while the board overflows, each disabled at its edge', async () => {
    await open(board());
    const [region] = scrollers();
    expect(hint().hidden).toBe(true);
    size(region!, 1000, 400);
    await scrolled(region!);
    expect(hint().hidden).toBe(false);
    expect(byLabel<HTMLButtonElement>('Scroll left').disabled).toBe(true);
    expect(byLabel<HTMLButtonElement>('Scroll right').disabled).toBe(false);
    expect(region!.parentElement!.hasAttribute('data-shade-end')).toBe(true);
    expect(region!.parentElement!.hasAttribute('data-shade-start')).toBe(false);
    region!.scrollLeft = 600;
    await scrolled(region!);
    expect(byLabel<HTMLButtonElement>('Scroll right').disabled).toBe(true);
    expect(byLabel<HTMLButtonElement>('Scroll left').disabled).toBe(false);
    expect(region!.parentElement!.hasAttribute('data-shade-start')).toBe(true);
    expect(region!.parentElement!.hasAttribute('data-shade-end')).toBe(false);
  });

  it('moves by 80% of the width with a press, and stops at the ends', async () => {
    await open(board());
    const [region] = scrollers();
    size(region!, 1000, 400);
    await scrolled(region!);
    await click(byLabel('Scroll right'));
    expect(region!.scrollLeft).toBe(320);
    await click(byLabel('Scroll right'));
    expect(region!.scrollLeft).toBe(600);
    await click(byLabel('Scroll left'));
    expect(region!.scrollLeft).toBe(280);
  });

  it('moves every lane together', async () => {
    const priority: PropDef = { id: 'priority', name: 'Priority', type: 'select', options: [{ id: 'p1', name: 'High', color: 'red' }, { id: 'p2', name: 'Low', color: 'gray' }] };
    mountDatabase({ properties: [status, priority], views: [board({ subGroupBy: 'priority' })] }, [
      { id: 'r1', properties: { status: 'o1', priority: 'p1' } }, { id: 'r2', properties: { status: 'o2', priority: 'p2' } },
    ]);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    const lanes = scrollers();
    expect(lanes.length).toBeGreaterThan(1);
    for (const lane of lanes) size(lane, 1000, 400);
    await scrolled(lanes[0]!);
    await click(byLabel('Scroll right'));
    expect(lanes.map((lane) => lane.scrollLeft)).toEqual(lanes.map(() => 320));
    // a lane moved by hand takes the others with it
    lanes[1]!.scrollLeft = 100;
    await scrolled(lanes[1]!);
    expect(lanes.map((lane) => lane.scrollLeft)).toEqual(lanes.map(() => 100));
  });

  it('answers the arrow keys, Home and End when the board itself has the focus, and only then', async () => {
    await open(board());
    const [region] = scrollers();
    size(region!, 1000, 400);
    await key(region!, 'ArrowRight');
    expect(region!.scrollLeft).toBe(64);
    await key(region!, 'ArrowLeft');
    expect(region!.scrollLeft).toBe(0);
    await key(region!, 'End');
    expect(region!.scrollLeft).toBe(600);
    await key(region!, 'Home');
    expect(region!.scrollLeft).toBe(0);
    await key(document.querySelector<HTMLElement>('.db-column-grip')!, 'ArrowRight');
    expect(region!.scrollLeft).toBe(0);
  });
});
