// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { COLORS } from '../../../core/model';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { Chip, chipColor } from './PropertyValue';
import { cleanup, createElement, livePage, mountDatabase, render } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe('chipColor', () => {
  it('keeps every colour of the model', () => {
    for (const color of COLORS) expect(chipColor(color)).toBe(color);
  });

  it('turns Notion\'s `default`, any other word and a missing colour into gray', () => {
    expect(chipColor('default')).toBe('gray');
    expect(chipColor('teal')).toBe('gray');
    expect(chipColor('')).toBe('gray');
    expect(chipColor(null)).toBe('gray');
    expect(chipColor(undefined)).toBe('gray');
  });
});

describe('chips with a colour the model does not have', () => {
  it('draws a chip in gray', async () => {
    const root = await render(createElement(Chip, { option: { name: 'Plain', color: 'default' } }));
    expect(root.querySelector('.chip')!.className).toBe('chip color-gray');
    cleanup();
    const known = await render(createElement(Chip, { option: { name: 'Calm', color: 'blue' } }));
    expect(known.querySelector('.chip')!.className).toBe('chip color-blue');
  });

  const status = {
    id: 'status',
    name: 'Status',
    type: 'select',
    options: [
      { id: 'o1', name: 'Plain', color: 'default' },
      { id: 'o2', name: 'Calm', color: 'blue' },
    ],
  } as unknown as PropDef;
  const view = (type: 'table' | 'board'): ViewDef =>
    ({ id: 'v', type, name: type, filters: [], sorts: [], groupBy: 'status', dateProp: null, hidden: [] }) as ViewDef;
  const rows = [
    { id: 'r1', properties: { status: 'o1' } },
    { id: 'r2', properties: { status: 'o2' } },
  ];
  const open = async (type: 'table' | 'board') => {
    const database: DatabaseDef = { properties: [status], views: [view(type)] };
    mountDatabase(database, rows);
    return render(livePage((page) => createElement(DatabaseView, { page, editable: true })));
  };

  it('shows the chip in a table cell as gray, and keeps the other colours', async () => {
    const root = await open('table');
    const chips = [...root.querySelectorAll('tbody .chip')].map((chip) => [chip.textContent, chip.className]);
    expect(chips).toEqual([['Plain', 'chip color-gray'], ['Calm', 'chip color-blue']]);
  });

  it('draws the board column of such an option in gray', async () => {
    const root = await open('board');
    const columns = [...root.querySelectorAll('.db-board > section')].map((column) => [column.getAttribute('aria-label'), column.classList.contains('color-gray'), column.classList.contains('color-blue')]);
    expect(columns).toEqual([['Plain', true, false], ['Calm', false, true]]);
    expect(root.querySelector('.color-default')).toBeNull();
  });
});
