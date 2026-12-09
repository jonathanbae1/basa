// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { dateKey } from '../../core/daily';
import type { PropDef, ViewDef } from '../../core/model';
import { DatabaseView } from './database/DatabaseView';
import { act, cleanup, click, createElement, key, livePage, mountDatabase, render } from './database/testkit';
import type { Mounted } from './database/testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const when: PropDef = { id: 'when', name: 'When', type: 'date', options: [] };
const table = { id: 't', type: 'table', name: 't', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], properties: ['when'] } as unknown as ViewDef;

async function open(property: PropDef = when) {
  const mounted = mountDatabase({ properties: [property], views: [table] }, [
    { id: 'r1', title: 'Day', properties: { when: '2026-04-08' } },
    { id: 'r2', title: 'None' },
  ]);
  await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
  return mounted;
}

const trigger = (row: 1 | 2) => document.querySelectorAll<HTMLElement>(`tbody tr:nth-child(${row}) td`)[1]!.querySelector<HTMLElement>('button')!;
const popover = () => document.querySelector<HTMLElement>('.date-popover');
const day = (key: string) => document.querySelector<HTMLElement>(`.date-popover [data-day="${key}"]`)!;
const title = () => document.querySelector('.date-title')!.textContent;
const button = (text: string) => [...document.querySelectorAll<HTMLElement>('.date-popover button')].find((node) => node.textContent === text || node.getAttribute('aria-label') === text)!;
const focused = () => (document.activeElement as HTMLElement | null)?.dataset['day'];
const writes = (mounted: Mounted) => mounted.execute.mock.calls.length;
const stored = (mounted: Mounted, row: string) => mounted.page(row).properties['when'];
const press = (name: string, init?: KeyboardEventInit) => key(document.activeElement as HTMLElement, name, init);

describe('the calendar of a date cell', () => {
  it('shows the day the cell holds as the button that opens it, and no native date field', async () => {
    await open();
    expect(trigger(1).textContent).toBe('Apr 8, 2026');
    expect(trigger(1).getAttribute('aria-haspopup')).toBe('dialog');
    expect(document.querySelector('input[type="date"]')).toBeNull();
    expect(popover()).toBeNull();
    await click(trigger(1));
    expect(popover()).not.toBeNull();
    expect(trigger(1).getAttribute('aria-expanded')).toBe('true');
  });

  it('draws the month of the day from the Monday before it to the Sunday after, with the day chosen', async () => {
    await open();
    await click(trigger(1));
    expect(title()).toBe('April 2026');
    const days = [...document.querySelectorAll<HTMLElement>('.date-popover [data-day]')];
    expect(days).toHaveLength(42);
    expect(days[0]!.dataset['day']).toBe('2026-03-30');
    expect(days[41]!.dataset['day']).toBe('2026-05-10');
    expect([...document.querySelectorAll('.date-weekday')].map((cell) => cell.textContent)).toEqual(['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']);
    expect(document.querySelectorAll('.date-popover .is-chosen')).toHaveLength(1);
    expect(day('2026-04-08').classList.contains('is-chosen')).toBe(true);
    expect(day('2026-04-08').closest('[role="gridcell"]')!.getAttribute('aria-selected')).toBe('true');
  });

  it('opens an empty cell on the month of today and has nothing chosen or to clear', async () => {
    await open();
    expect(trigger(2).textContent).toBe('Empty');
    await click(trigger(2));
    expect(title()).toBe(new Date().toLocaleDateString('en', { month: 'long', year: 'numeric' }));
    expect(document.querySelector('.date-popover .is-chosen')).toBeNull();
    expect(day(dateKey(new Date())).getAttribute('aria-current')).toBe('date');
    expect(button('Clear')).toBeUndefined();
  });
});

describe('what picking writes', () => {
  it('writes the day with a click as YYYY-MM-DD, the text the native field wrote, and closes', async () => {
    const mounted = await open();
    await click(trigger(1));
    await click(day('2026-04-21'));
    expect(stored(mounted, 'r1')).toBe('2026-04-21');
    expect(mounted.execute.mock.calls[0]![0]).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 'r1', values: { when: '2026-04-21' } })]);
    expect(writes(mounted)).toBe(1);
    expect(popover()).toBeNull();
    expect(trigger(1).textContent).toBe('Apr 21, 2026');
  });

  it('writes a day of the next month that the grid shows after the month, as a day of that month', async () => {
    const mounted = await open();
    await click(trigger(1));
    await click(day('2026-05-02'));
    expect(stored(mounted, 'r1')).toBe('2026-05-02');
  });

  it('writes the day of the empty cell it was opened on, and today for Today', async () => {
    const mounted = await open();
    await click(trigger(2));
    await click(button('Today'));
    expect(stored(mounted, 'r2')).toBe(dateKey(new Date()));
  });

  it('writes nothing for the day the cell holds, as the native field fired no change for it', async () => {
    const mounted = await open();
    await click(trigger(1));
    await click(day('2026-04-08'));
    expect(writes(mounted)).toBe(0);
    expect(popover()).toBeNull();
    expect(stored(mounted, 'r1')).toBe('2026-04-08');
  });

  it('writes null, what emptying the native field wrote, for Clear', async () => {
    const mounted = await open();
    await click(trigger(1));
    await click(button('Clear'));
    expect(writes(mounted)).toBe(1);
    expect(stored(mounted, 'r1')).toBeUndefined();
    expect(mounted.execute.mock.calls[0]![0]).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 'r1', values: { when: null } })]);
    expect(popover()).toBeNull();
    expect(trigger(1).textContent).toBe('Empty');
  });
});

describe('closing without a choice', () => {
  it('writes nothing for Escape and gives focus back to the button, also when a press that does not focus it opened the calendar', async () => {
    const mounted = await open();
    expect(document.activeElement).not.toBe(trigger(1));
    await click(trigger(1));
    await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
    expect(popover()).toBeNull();
    expect(writes(mounted)).toBe(0);
    expect(stored(mounted, 'r1')).toBe('2026-04-08');
    expect(document.activeElement).toBe(trigger(1));
  });

  it('writes nothing for the month buttons or the keys that only move', async () => {
    const mounted = await open();
    await click(trigger(1));
    await click(button('Next month'));
    expect(title()).toBe('May 2026');
    await click(button('Previous month'));
    await click(button('Previous month'));
    expect(title()).toBe('March 2026');
    await press('ArrowRight');
    expect(writes(mounted)).toBe(0);
    expect(popover()).not.toBeNull();
  });
});

describe('the keys of the calendar', () => {
  it('starts on the day the cell holds, and the arrows move it by a day and by a week', async () => {
    await open();
    await click(trigger(1));
    expect(focused()).toBe('2026-04-08');
    await press('ArrowRight');
    expect(focused()).toBe('2026-04-09');
    await press('ArrowDown');
    expect(focused()).toBe('2026-04-16');
    await press('ArrowLeft');
    await press('ArrowUp');
    expect(focused()).toBe('2026-04-08');
  });

  it('carries a day across the end of the month, and Home and End go to the ends of its week', async () => {
    await open();
    await click(trigger(1));
    await press('ArrowDown');
    await press('ArrowDown');
    await press('ArrowDown');
    await press('ArrowDown');
    expect(focused()).toBe('2026-05-06');
    expect(title()).toBe('May 2026');
    await press('End');
    expect(focused()).toBe('2026-05-10');
    await press('Home');
    expect(focused()).toBe('2026-05-04');
  });

  it('moves a month with Page Up and Page Down, to the last day of a shorter month, and a year with Shift', async () => {
    await open();
    await click(trigger(1));
    await press('PageDown');
    expect([title(), focused()]).toEqual(['May 2026', '2026-05-08']);
    await press('ArrowDown');
    await press('ArrowDown');
    await press('ArrowDown');
    expect(focused()).toBe('2026-05-29');
    await press('PageDown');
    expect([title(), focused()]).toEqual(['June 2026', '2026-06-29']);
    await press('PageUp');
    await press('PageUp');
    await press('PageUp');
    expect([title(), focused()]).toEqual(['March 2026', '2026-03-29']);
    await press('PageDown', { shiftKey: true });
    expect([title(), focused()]).toEqual(['March 2027', '2027-03-29']);
  });

  it('picks the day that has focus with Enter, once, and writes it as YYYY-MM-DD', async () => {
    const mounted = await open();
    await click(trigger(1));
    await press('PageDown');
    await press('ArrowRight');
    expect(writes(mounted)).toBe(0);
    await press('Enter');
    expect(stored(mounted, 'r1')).toBe('2026-05-09');
    expect(writes(mounted)).toBe(1);
    expect(popover()).toBeNull();
  });

  it('keeps one day in the tab order, the one that has focus', async () => {
    await open();
    await click(trigger(1));
    expect([...document.querySelectorAll('.date-popover [data-day][tabindex="0"]')].map((node) => (node as HTMLElement).dataset['day'])).toEqual(['2026-04-08']);
    await press('ArrowDown');
    expect([...document.querySelectorAll('.date-popover [data-day][tabindex="0"]')].map((node) => (node as HTMLElement).dataset['day'])).toEqual(['2026-04-15']);
  });
});
