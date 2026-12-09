// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { dateStart, formatDate, hasDisplay, isDateRange, showsDomain, urlChipLabel, urlChipParts } from './PropertyValue';
import { act, change, cleanup, click, createElement, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const view = (id: string, extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id, type: 'table', name: id, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const plain: PropDef = { id: 'when', name: 'When', type: 'date', options: [] };
const formatted: PropDef = { ...plain, dateFormat: 'MMM d' };

describe('a date range, stored as start/end (DB-1)', () => {
  it('is told from a single day, and its start is the day the picker holds', () => {
    expect(isDateRange('2017-11-18/2017-12-02')).toBe(true);
    expect(isDateRange('2017-11-18')).toBe(false);
    expect(dateStart('2017-11-18/2017-12-02')).toBe('2017-11-18');
    expect(dateStart('2017-11-18')).toBe('2017-11-18');
  });

  it('shows both days, in the property format when it has one', () => {
    expect(formatDate(formatted, '2026-04-08/2026-04-20')).toBe('Apr 8 \u2192 Apr 20');
    expect(formatDate(formatted, '2026-04-08')).toBe('Apr 8');
    // without a format the days follow the locale: two days, an arrow between them, never the stored slash
    const text = formatDate(plain, '2026-04-08/2026-04-20');
    expect(text).toContain(' \u2192 ');
    expect(text).not.toContain('/2026');
    expect(formatDate(plain, '2026-04-08')).not.toContain('\u2192');
  });
});

const chosenDay = () => document.querySelector<HTMLElement>('.date-popover .is-chosen')?.dataset.day;

describe('table: a date range cell', () => {
  const rows: RowInput[] = [
    { id: 'r1', title: 'Span', properties: { when: '2026-04-08/2026-04-20' } },
    { id: 'r2', title: 'Day', properties: { when: '2026-04-08' } },
  ];
  const open = async (property: PropDef) => {
    const mounted = mountDatabase({ properties: [property], views: [view('t', { properties: ['when'] })] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
    return mounted;
  };
  const cell = (row: number) => document.querySelectorAll<HTMLElement>(`tbody tr:nth-child(${row}) td`)[1]!;

  it('shows the range with the property format, and the picker that opens holds the start', async () => {
    await open(formatted);
    expect(cell(1).textContent).toBe('Apr 8 \u2192 Apr 20');
    await click(cell(1).querySelector('button')!);
    expect(chosenDay()).toBe('2026-04-08');
  });

  it('shows the range as text even when the property has no format, and a single day as the button that opens the calendar', async () => {
    await open(plain);
    expect(cell(1).querySelector('input')).toBeNull();
    expect(cell(1).textContent).toContain(' \u2192 ');
    expect(cell(2).querySelector('input')).toBeNull();
    expect(cell(2).textContent).toBe(formatDate(plain, '2026-04-08'));
    await click(cell(2).querySelector('button')!);
    expect(chosenDay()).toBe('2026-04-08');
  });

  it('keeps the range when the picker is opened and closed, and replaces it when a day is chosen', async () => {
    const mounted = await open(formatted);
    await click(cell(1).querySelector('button')!);
    expect(mounted.page('r1').properties['when']).toBe('2026-04-08/2026-04-20');
    await click(document.querySelector<HTMLElement>('.date-popover [data-day="2026-05-02"]')!);
    expect(mounted.page('r1').properties['when']).toBe('2026-05-02');
  });
});

describe('the label of a link chip', () => {
  it.each([
    ['https://github.com/example/basa/blob/main/docs/GUIDE.md#3-setup', 'github.com/…/GUIDE.md#3-setup'],
    ['https://github.com/example/basa/pull/11', 'github.com/…/11'],
    ['https://github.com/example/basa/pull/11/', 'github.com/…/11'],
    ['https://example.com', 'example.com'],
    ['https://example.com/', 'example.com'],
    ['https://www.example.com/docs', 'example.com/docs'],
    ['https://example.com/docs?page=2&sort=asc', 'example.com/docs'],
    ['https://example.com/?q=1', 'example.com'],
    ['https://example.com/#intro', 'example.com#intro'],
    ['https://example.com/a/b%20c#d%20e', 'example.com/…/b c#d e'],
    ['http://localhost:3000/app/', 'localhost:3000/app'],
    ['example.com/docs/guide', 'example.com/…/guide'],
  ])('shortens %s to %s', (url, label) => {
    expect(urlChipLabel(url)).toBe(label);
  });

  it('keeps the end of the address apart, so a narrow chip can give up the domain first', () => {
    expect(urlChipParts('https://github.com/example/basa/blob/main/docs/GUIDE.md#3-setup')).toEqual({ lead: 'github.com/…/', tail: 'GUIDE.md#3-setup' });
    expect(urlChipParts('https://example.com/docs')).toEqual({ lead: 'example.com/', tail: 'docs' });
    expect(urlChipParts('https://example.com')).toEqual({ lead: '', tail: 'example.com' });
  });

  it('leaves text that is not a web address as it is', () => {
    expect(urlChipLabel('mailto:ann@example.com')).toBe('mailto:ann@example.com');
    expect(urlChipLabel('not a link at all')).toBe('not a link at all');
    expect(urlChipLabel('ftp://files.example.com/a/b.txt')).toBe('ftp://files.example.com/a/b.txt');
  });
});

describe('what a property shows on a card', () => {
  const select: PropDef = { id: 's', name: 'S', type: 'select', options: [{ id: 'o1', name: 'Open', color: 'blue' }] };
  it('is nothing for an empty value, an unchecked box and an option that no longer exists', () => {
    expect(hasDisplay({ ...plain, type: 'text' }, '')).toBe(false);
    expect(hasDisplay({ ...plain, type: 'text' }, null)).toBe(false);
    expect(hasDisplay({ ...plain, type: 'checkbox' }, false)).toBe(false);
    expect(hasDisplay(select, 'gone')).toBe(false);
    expect(hasDisplay({ ...select, type: 'multiSelect' }, [])).toBe(false);
  });

  it('is something for text, zero, a chosen option and a checked box', () => {
    expect(hasDisplay({ ...plain, type: 'text' }, 'x')).toBe(true);
    expect(hasDisplay({ ...plain, type: 'number' }, 0)).toBe(true);
    expect(hasDisplay(select, 'o1')).toBe(true);
    expect(hasDisplay({ ...plain, type: 'checkbox' }, true)).toBe(true);
  });
});

describe('table: a url cell', () => {
  const site: PropDef = { id: 'site', name: 'Site', type: 'url', options: [] };
  const url = 'https://github.com/example/basa/blob/main/docs/GUIDE.md#3-setup';
  const rows: RowInput[] = [{ id: 'r1', title: 'Plan', properties: { site: url } }, { id: 'r2', title: 'None', properties: {} }];
  async function open(editable = true) {
    const mounted = mountDatabase({ properties: [site], views: [view('t')] }, rows);
    await render(livePage((page) => createElement(DatabaseView, { page, editable })));
    return mounted;
  }

  it('shows a chip with the short label and the full address as its tooltip', async () => {
    await open();
    const chip = document.querySelector<HTMLElement>('.url-chip')!;
    expect(chip.textContent).toBe('github.com/…/GUIDE.md#3-setup');
    expect(chip.title).toBe(url);
    expect(document.querySelectorAll('.url-chip')).toHaveLength(1);
  });

  it('opens the full text for editing and writes what is typed, not the label', async () => {
    const mounted = await open();
    await click(document.querySelector<HTMLElement>('button[aria-label="Edit the link"]')!);
    const input = document.querySelector<HTMLInputElement>('input[type="url"][aria-label*="Site"]')!;
    expect(input.value).toBe(url);
    expect(document.querySelectorAll('.url-chip')).toHaveLength(0);
    await change(input, 'https://example.com/new');
    await act(async () => { input.blur(); });
    expect(mounted.page('r1').properties['site']).toBe('https://example.com/new');
    expect(document.querySelector('.url-chip')!.textContent).toBe('example.com/new');
  });

  it('has no edit button when it can not be edited', async () => {
    await open(false);
    expect(document.querySelector('.url-chip')).not.toBeNull();
    expect(document.querySelector('button[aria-label="Edit the link"]')).toBeNull();
  });
});

describe('when a link chip shows its domain', () => {
  it('needs room for the whole domain and at least the minimum of the last part, never part of the domain', () => {
    // domain 90 wide, last part 120 wide, 72 of it the least worth showing
    expect(showsDomain(162, 90, 120, 72)).toBe(true);
    expect(showsDomain(161, 90, 120, 72)).toBe(false);
    expect(showsDomain(400, 90, 120, 72)).toBe(true);
    expect(showsDomain(60, 90, 120, 72)).toBe(false);
  });

  it('asks for the whole last part when it is shorter than the minimum', () => {
    expect(showsDomain(90 + 30, 90, 30, 72)).toBe(true);
    expect(showsDomain(90 + 29, 90, 30, 72)).toBe(false);
  });
});
