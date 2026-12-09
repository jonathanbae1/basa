// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import { PropertySettings } from './PropertySettings';
import { blur, byLabel, byText, change, choose, cleanup, click, createElement, key, labelled, lastDatabase, live, mountDatabase, render } from './testkit';
import type { Mounted } from './testkit';

afterEach(cleanup);

const view = (id: string, extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id, type: 'table', name: id, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const prop = (id: string, extra: Partial<PropDef> = {}): PropDef => ({ id, name: id.toUpperCase(), type: 'text', options: [], ...extra });

async function open(propId: string, database: DatabaseDef) {
  const mounted = mountDatabase(database);
  const opened = mounted.database().properties.find((item) => item.id === propId)!;
  const anchor = document.createElement('button');
  document.body.append(anchor);
  await render(
    live((db, current) =>
      createElement(PropertySettings, {
        // the real screen closes the panel once the property is gone, this one stays to be looked at
        dbId: 'db', database: db, prop: db.properties.find((item) => item.id === propId) ?? opened, view: current,
        visible: db.properties, anchor, onClose: () => {},
      }),
    ),
  );
  return mounted;
}
const saved = (mounted: Mounted, id: string) => lastDatabase(mounted).properties.find((item) => item.id === id)!;

describe('the formula editor', () => {
  const database = (formula = 'prop("A") + 1'): DatabaseDef => ({
    properties: [prop('a', { type: 'number' }), prop('f', { type: 'formula', formula, result: 'number' })],
    views: [view('v')],
  });

  it('is there for a formula property only', async () => {
    await open('a', database());
    expect(labelled('Formula')).toBe(false);
    cleanup();
    await open('f', database());
    expect(byLabel<HTMLTextAreaElement>('Formula').value).toBe('prop("A") + 1');
  });

  it('shows no error for a valid formula', async () => {
    await open('f', database());
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });

  it('shows the error and its position while an invalid one is typed, and does not save it', async () => {
    const mounted = await open('f', database());
    const field = byLabel<HTMLTextAreaElement>('Formula');
    await change(field, 'prop("A") +');
    const alert = document.querySelector('[role="alert"]')!;
    expect(alert.textContent).toMatch(/^Error at position \d+: ./);
    expect(field.getAttribute('aria-invalid')).toBe('true');
    await blur(field);
    expect(mounted.execute).not.toHaveBeenCalled();
    // the half-typed text stays in the field for the person to finish
    expect(byLabel<HTMLTextAreaElement>('Formula').value).toBe('prop("A") +');
  });

  it('the error goes away as soon as the formula is valid again', async () => {
    await open('f', database());
    const field = byLabel<HTMLTextAreaElement>('Formula');
    await change(field, 'prop("A") +');
    expect(document.querySelector('[role="alert"]')).not.toBeNull();
    await change(field, 'prop("A") + 2');
    expect(document.querySelector('[role="alert"]')).toBeNull();
  });

  it('saves a valid formula when the field loses focus', async () => {
    const mounted = await open('f', database());
    const field = byLabel<HTMLTextAreaElement>('Formula');
    await change(field, 'prop("A") * 3');
    expect(mounted.execute).not.toHaveBeenCalled();
    await blur(field);
    expect(saved(mounted, 'f').formula).toBe('prop("A") * 3');
  });

  it('saves with Cmd+Enter', async () => {
    const mounted = await open('f', database());
    const field = byLabel<HTMLTextAreaElement>('Formula');
    await change(field, 'prop("A") - 1');
    await key(field, 'Enter', { metaKey: true });
    expect(saved(mounted, 'f').formula).toBe('prop("A") - 1');
  });

  it('chooses what the formula gives', async () => {
    const mounted = await open('f', database());
    expect(byLabel('Shows as').textContent).toContain('Number');
    await choose('Shows as', 'Checkbox');
    expect(saved(mounted, 'f').result).toBe('checkbox');
  });
});

describe('the date format', () => {
  const today = new Date();
  const dated = (type: PropDef['type'], extra: Partial<PropDef> = {}): DatabaseDef => ({
    properties: [prop('d', { type, ...extra })],
    views: [view('v')],
  });

  it('is offered for dates, created and edited times and date formulas, not for other properties', async () => {
    for (const type of ['date', 'created', 'edited'] as const) {
      await open('d', dated(type));
      expect(labelled('Date format'), type).toBe(true);
      cleanup();
    }
    await open('d', dated('formula', { formula: 'now()', result: 'date' }));
    expect(labelled('Date format')).toBe(true);
    cleanup();
    await open('d', dated('formula', { formula: '1', result: 'number' }));
    expect(labelled('Date format')).toBe(false);
    cleanup();
    await open('d', dated('number'));
    expect(labelled('Date format')).toBe(false);
  });

  it('shows each choice written with the date of today and writes the one picked', async () => {
    const mounted = await open('d', dated('date'));
    await click(byLabel('Date format'));
    const labels = [...document.querySelectorAll('[role="option"]')].map((option) => option.textContent);
    const month = today.toLocaleString('en', { month: 'short' });
    expect(labels[0]).toBe('Default');
    expect(labels).toContain(`${month} ${today.getDate()}`);
    expect(labels).toContain(
      `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`,
    );
    await click(byText('[role="option"]', `${month} ${today.getDate()}`));
    expect(saved(mounted, 'd').dateFormat).toBe('MMM d');
  });

  it('Default takes the format away', async () => {
    const mounted = await open('d', dated('date', { dateFormat: 'YYYY-MM-DD' }));
    await choose('Date format', 'Default');
    expect('dateFormat' in saved(mounted, 'd')).toBe(false);
  });

  it('keeps a format the list does not offer, as the importer may have written it', async () => {
    await open('d', dated('date', { dateFormat: 'dddd D' }));
    await click(byLabel('Date format'));
    expect([...document.querySelectorAll('[role="option"]')]).toHaveLength(8);
  });
});

describe('the description', () => {
  const database: DatabaseDef = { properties: [prop('a', { description: 'Old words' })], views: [view('v')] };

  it('is typed in and written', async () => {
    const mounted = await open('a', database);
    const field = byLabel<HTMLTextAreaElement>('Property description');
    expect(field.value).toBe('Old words');
    await change(field, ' New words ');
    await key(field, 'Enter');
    expect(saved(mounted, 'a').description).toBe('New words');
  });

  it('leaves the key out when emptied', async () => {
    const mounted = await open('a', database);
    const field = byLabel<HTMLTextAreaElement>('Property description');
    await change(field, '  ');
    await key(field, 'Enter');
    expect('description' in saved(mounted, 'a')).toBe(false);
  });
});

describe('hiding and moving in a view', () => {
  const database = (views: ViewDef[]): DatabaseDef => ({ properties: [prop('a'), prop('b'), prop('c')], views });

  it('Hide writes `properties` for a view that lists them, and `hidden` otherwise', async () => {
    const listed = await open('b', database([view('v', { properties: ['a', 'b', 'c'] })]));
    await click(byText('button', 'Hide'));
    expect(lastDatabase(listed).views[0]).toMatchObject({ properties: ['a', 'c'], hidden: [] });
    cleanup();
    const plain = await open('b', database([view('v')]));
    await click(byText('button', 'Hide'));
    const written = lastDatabase(plain).views[0]!;
    expect(written.hidden).toEqual(['b']);
    expect(written.properties).toBeUndefined();
  });

  it('Move right writes the order of this view only', async () => {
    const mounted = await open('a', database([view('v', { properties: ['a', 'b', 'c'] }), view('w')]));
    await click(byText('button', 'Move right'));
    const written = lastDatabase(mounted);
    expect(written.views[0]!.properties).toEqual(['b', 'a', 'c']);
    expect(written.views[1]!.properties).toBeUndefined();
    expect(written.properties.map((item) => item.id)).toEqual(['a', 'b', 'c']);
  });

  it('Insert right adds a property beside it, shown in the view it was added from', async () => {
    const mounted = await open('a', database([view('v', { properties: ['a', 'c'] })]));
    await click(byText('button', 'Insert right'));
    const written = lastDatabase(mounted);
    const added = written.properties[1]!;
    expect(added.name).toBe('Property');
    expect(written.views[0]!.properties).toEqual(['a', added.id, 'c']);
  });
});

describe('deleting a property', () => {
  const database: DatabaseDef = {
    description: 'Kept',
    defaultTemplate: 't1',
    properties: [prop('a'), prop('b')],
    views: [
      view('v', { properties: ['a', 'b'], groupBy: 'b', filters: [{ id: 'f', prop: 'b', op: 'is', value: 'x' }] }),
      view('w', { hidden: ['b'] }),
    ],
  };

  it('takes it out of every view and keeps what else the database says', async () => {
    const mounted = await open('b', database);
    await click(byText('button', 'Delete'));
    const written = lastDatabase(mounted);
    expect(written.properties.map((item) => item.id)).toEqual(['a']);
    expect(written.views[0]).toMatchObject({ properties: ['a'], filters: [], groupBy: null });
    expect(written.views[1]!.hidden).toEqual([]);
    expect(written.description).toBe('Kept');
    expect(written.defaultTemplate).toBe('t1');
  });
});
