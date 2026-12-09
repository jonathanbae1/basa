// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { dateKey } from '../../../core/daily';
import type { DatabaseDef, FilterRule, ViewDef } from '../../../core/model';
import { FilterPanel, patchRule, RELATIVE_DATES } from './FilterPanel';
import { byLabel, byText, change, cleanup, click, createElement, key, labelled, lastDatabase, live, mountDatabase, render } from './testkit';

afterEach(cleanup);

const rule = (id: string, prop: string, op: FilterRule['op'], value: FilterRule['value'] = null): FilterRule => ({ id, prop, op, value });
const base = (filters: FilterRule[], extra: Partial<ViewDef> = {}): DatabaseDef => ({
  properties: [
    { id: 'when', name: 'When', type: 'date', options: [] },
    { id: 'size', name: 'Size', type: 'number', options: [] },
    { id: 'status', name: 'Status', type: 'select', options: [{ id: 'o1', name: 'Open', color: 'blue' }] },
    { id: 'made', name: 'Made', type: 'created', options: [] },
    { id: 'calc', name: 'Calc', type: 'formula', formula: '1', result: 'number', options: [] },
  ],
  views: [{ id: 'v', type: 'table', name: 'Table', filters, sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }],
});

async function open(filters: FilterRule[], extra: Partial<ViewDef> = {}) {
  const mounted = mountDatabase(base(filters, extra));
  const anchor = document.createElement('button');
  document.body.append(anchor);
  await render(
    live((database, view) => createElement(FilterPanel, { dbId: 'db', database, view, anchor, onClose: () => {} })),
  );
  return mounted;
}

describe('the all of / any of switch', () => {
  it('is hidden while there is one filter or none', async () => {
    await open([rule('r1', 'status', 'is')]);
    expect(labelled('Show rows that match')).toBe(false);
  });

  it('shows All of for a view without filterMode and writes filterMode when Any of is chosen', async () => {
    const mounted = await open([rule('r1', 'status', 'is'), rule('r2', 'size', 'gt', 1)]);
    const group = byLabel('Show rows that match');
    expect(byText('button', 'All of', group).getAttribute('aria-checked')).toBe('true');
    await click(byText('button', 'Any of', group));
    expect(lastDatabase(mounted).views[0]!.filterMode).toBe('or');
    expect(byText('button', 'Any of', byLabel('Show rows that match')).getAttribute('aria-checked')).toBe('true');
    await click(byText('button', 'All of', byLabel('Show rows that match')));
    expect(lastDatabase(mounted).views[0]!.filterMode).toBe('and');
  });

  it('reads filterMode "or" from the view', async () => {
    await open([rule('r1', 'status', 'is'), rule('r2', 'size', 'gt', 1)], { filterMode: 'or' });
    expect(byText('button', 'Any of', byLabel('Show rows that match')).getAttribute('aria-checked')).toBe('true');
  });
});

describe('comparisons', () => {
  const opsOf = () => [...byLabel<HTMLSelectElement>('Condition').options].map((option) => option.value);

  it('offers lte and gte for numbers, worded as numbers', async () => {
    await open([rule('r1', 'size', 'gt', 1)]);
    expect(opsOf()).toEqual(expect.arrayContaining(['gt', 'lt', 'lte', 'gte']));
    const labels = [...byLabel<HTMLSelectElement>('Condition').options].map((option) => option.textContent);
    expect(labels).toContain('is less than or equal to');
    expect(labels).toContain('is greater than or equal to');
  });

  it('offers lte and gte for dates, worded as days', async () => {
    await open([rule('r1', 'when', 'lt', '2026-01-01')]);
    expect(opsOf()).toEqual(expect.arrayContaining(['lte', 'gte']));
    const labels = [...byLabel<HTMLSelectElement>('Condition').options].map((option) => option.textContent);
    expect(labels).toContain('is on or before');
    expect(labels).toContain('is on or after');
  });

  it('treats a created time as a date and a numeric formula as a number', async () => {
    await open([rule('r1', 'made', 'gte', '2026-01-01'), rule('r2', 'calc', 'lte', 3)]);
    const [made, calc] = [...document.querySelectorAll<HTMLSelectElement>('select[aria-label="Condition"]')];
    expect([...made!.options].map((o) => o.textContent)).toContain('is on or after');
    expect([...calc!.options].map((o) => o.textContent)).toContain('is less than or equal to');
    expect(document.querySelectorAll('input[type="date"]')).toHaveLength(0);
    expect(document.querySelectorAll('button[aria-label="Value"][aria-haspopup="dialog"]')).toHaveLength(1);
    expect(document.querySelectorAll('input[type="number"]')).toHaveLength(1);
  });

  it('writes the chosen comparison', async () => {
    const mounted = await open([rule('r1', 'size', 'gt', 1)]);
    await change(byLabel<HTMLSelectElement>('Condition'), 'lte');
    expect(lastDatabase(mounted).views[0]!.filters[0]).toMatchObject({ op: 'lte', value: 1 });
  });
});

describe('relative dates', () => {
  it('lists the seven relative days beside an exact date', async () => {
    await open([rule('r1', 'when', 'lte', '2026-01-01')]);
    const options = [...byLabel<HTMLSelectElement>('Date').options];
    expect(options.map((option) => option.value)).toEqual(['exact', ...RELATIVE_DATES]);
    expect(options.map((option) => option.textContent)).toEqual([
      'Exact date', 'Today', 'Tomorrow', 'Yesterday', 'One week ago', 'One week from now', 'One month ago', 'One month from now',
    ]);
  });

  it('shows the date field for an exact date and none for a relative one', async () => {
    await open([rule('r1', 'when', 'lte', '2026-01-01')]);
    expect(byLabel('Value').textContent).toBe('Jan 1, 2026');
    cleanup();
    await open([{ ...rule('r1', 'when', 'lte'), relative: 'weekAgo' }]);
    expect(labelled('Value')).toBe(false);
    expect(byLabel<HTMLSelectElement>('Date').value).toBe('weekAgo');
  });

  it('writes relative and clears the value, and writes the date back when exact is chosen again', async () => {
    const mounted = await open([rule('r1', 'when', 'lte', '2026-01-01')]);
    await change(byLabel<HTMLSelectElement>('Date'), 'monthAhead');
    expect(lastDatabase(mounted).views[0]!.filters[0]).toMatchObject({ relative: 'monthAhead', value: null });
    await change(byLabel<HTMLSelectElement>('Date'), 'exact');
    const written = lastDatabase(mounted).views[0]!.filters[0]!;
    expect(written.relative).toBeUndefined();
    expect(written.value).toBeNull();
    await click(byLabel('Value'));
    const today = dateKey(new Date());
    await click(document.querySelector<HTMLElement>(`.date-popover [data-day="${today}"]`)!);
    expect(lastDatabase(mounted).views[0]!.filters[0]).toMatchObject({ value: today });
  });

  it('changing the property drops the relative date', async () => {
    const mounted = await open([{ ...rule('r1', 'when', 'lte'), relative: 'today' }]);
    await change(byLabel<HTMLSelectElement>('Property'), 'size');
    const written = lastDatabase(mounted).views[0]!.filters[0]!;
    expect(written.prop).toBe('size');
    expect(written.relative).toBeUndefined();
  });
});

describe('the calendar of a date filter', () => {
  const popover = () => document.querySelector<HTMLElement>('.date-popover');
  const day = (name: string) => document.querySelector<HTMLElement>(`.date-popover [data-day="${name}"]`)!;
  const stored = (mounted: Awaited<ReturnType<typeof open>>) => lastDatabase(mounted).views[0]!.filters[0]!;

  it('shows no native date field, the day as text, and the placeholder while there is none', async () => {
    await open([rule('r1', 'when', 'gte', '2026-04-08')]);
    expect(document.querySelector('input[type="date"]')).toBeNull();
    expect(byLabel('Value').textContent).toBe('Apr 8, 2026');
    cleanup();
    await open([rule('r1', 'when', 'gte')]);
    expect(byLabel('Value').textContent).toBe('Choose');
  });

  it.each(['is', 'isNot', 'lt', 'gt', 'lte', 'gte'] as const)('writes exactly the day, as the native field did, for %s', async (op) => {
    const mounted = await open([rule('r1', 'when', op, '2026-04-08')]);
    await click(byLabel('Value'));
    expect(popover()).not.toBeNull();
    await click(day('2026-04-21'));
    expect(stored(mounted)).toEqual({ id: 'r1', prop: 'when', op, value: '2026-04-21' });
    expect(popover()).toBeNull();
    expect(byLabel('Value').textContent).toBe('Apr 21, 2026');
  });

  it('writes the day with the keyboard too, and a created time takes the same field', async () => {
    const mounted = await open([rule('r1', 'made', 'gte')]);
    await click(byLabel('Value'));
    await key(document.activeElement as HTMLElement, 'ArrowRight');
    await key(document.activeElement as HTMLElement, 'Enter');
    expect(stored(mounted).value).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(popover()).toBeNull();
  });

  it('writes null for Clear, as an emptied native field did, and offers none while there is no day', async () => {
    const mounted = await open([rule('r1', 'when', 'lte', '2026-04-08')]);
    await click(byLabel('Value'));
    await click(byText('button', 'Clear'));
    expect(stored(mounted)).toEqual({ id: 'r1', prop: 'when', op: 'lte', value: null });
    expect(popover()).toBeNull();
    await click(byLabel('Value'));
    expect(popover()).not.toBeNull();
    expect(document.querySelector('.date-actions')!.textContent).not.toContain('Clear');
  });

  it('writes nothing for Escape or for picking the day the filter holds', async () => {
    const mounted = await open([rule('r1', 'when', 'lte', '2026-04-08')]);
    const writes = () => mounted.execute.mock.calls.length;
    const before = writes();
    await click(byLabel('Value'));
    await key(document.activeElement as HTMLElement, 'ArrowRight');
    await key(document.activeElement as HTMLElement, 'Escape');
    expect(popover()).toBeNull();
    expect(writes()).toBe(before);
    expect(byLabel('Value').textContent).toBe('Apr 8, 2026');
    await click(byLabel('Value'));
    await click(day('2026-04-08'));
    expect(popover()).toBeNull();
    expect(writes()).toBe(before);
  });

  it('keeps the filter panel open while the calendar closes', async () => {
    await open([rule('r1', 'when', 'lte', '2026-04-08')]);
    await click(byLabel('Value'));
    await key(document.activeElement as HTMLElement, 'Escape');
    expect(labelled('Condition')).toBe(true);
  });
});

describe('patchRule', () => {
  it('leaves `relative` out when the patch clears it', () => {
    const next = patchRule({ ...rule('r', 'when', 'lte'), relative: 'today' }, { relative: undefined, value: '2026-01-01' });
    expect('relative' in next).toBe(false);
    expect(next.value).toBe('2026-01-01');
  });
});

describe('adding and removing rules', () => {
  it('adds a title rule and removes a rule', async () => {
    const mounted = await open([rule('r1', 'status', 'is')]);
    await click(byText('button', 'Add a filter'));
    expect(lastDatabase(mounted).views[0]!.filters).toHaveLength(2);
    await click(byLabel('Remove filter'));
    expect(lastDatabase(mounted).views[0]!.filters).toHaveLength(1);
  });
});
