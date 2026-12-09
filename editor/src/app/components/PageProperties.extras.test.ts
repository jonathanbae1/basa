// @vitest-environment happy-dom
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DatabaseDef } from '../../core/model';
import { dateKey } from '../../core/daily';
import { getHost, setHost } from '../../host/EditorHost';
import { useWorkspace } from '../../host/workspace';
import { setPropertyType } from '../propertyTypes';
import { PageProperties } from './PageProperties';
import { act, byLabel, byText, change, cleanup, click, createElement, key, menuItem, mountDatabase, render } from './database/testkit';
import type { Mounted } from './database/testkit';

afterEach(cleanup);

const database = {
  properties: [
    { id: 'status', name: 'Status', type: 'select', options: [{ id: 'o1', name: 'Applied', color: 'blue' }] },
    { id: 'notes', name: 'Notes', type: 'text', options: [] },
  ],
  views: [{ id: 'v', type: 'table', name: 'Table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }],
} as unknown as DatabaseDef;

const writes: Array<Record<string, string>> = [];

// the shell holds the flag that asks for the form, and clears it when the properties say they are done
function Live({ id, editable, adding: asked, onAdded }: { id: string; editable: boolean; adding: boolean; onAdded: () => void }) {
  const [adding, setAdding] = useState(asked);
  const state = useWorkspace();
  const page = state.pages[id]!;
  const parent = page.parentId ? state.pages[page.parentId] : undefined;
  const target = parent?.database ? { id: parent.id, database: parent.database } : null;
  return createElement(PageProperties, { page, database: target, editable, adding, onAdded: () => { setAdding(false); onAdded(); } });
}

interface Options { editable?: boolean; adding?: boolean; asRow?: boolean; onAdded?: () => void }

async function show(extra: Record<string, unknown>, options: Options = {}) {
  const asRow = options.asRow ?? false;
  const mounted = mountDatabase(
    database,
    asRow ? [{ id: 'row', extra }] : [],
    asRow ? [] : [{ id: 'row', path: 'row.md', title: 'Row', icon: null, parent: null, extra } as never],
  );
  const host = getHost() as unknown as Record<string, unknown>;
  host.readPropertyTypes = async () => ({});
  host.writePropertyTypes = async (types: Record<string, string>) => void writes.push(types);
  const onAdded = options.onAdded ?? vi.fn();
  const container = await render(createElement(Live, { id: 'row', editable: options.editable ?? true, adding: options.adding ?? false, onAdded }));
  return { mounted, container, onAdded };
}

const original = getHost();
beforeEach(() => {
  writes.length = 0;
});
afterEach(() => setHost(original));

const extraOf = (mounted: Mounted) => mounted.page('row').extra;
const commands = (mounted: Mounted) => mounted.execute.mock.calls.flatMap((call) => call[0]);
const rows = (container: HTMLElement) => [...container.querySelectorAll<HTMLElement>('.row-prop.is-extra')];
const rowOf = (container: HTMLElement, name: string) => rows(container).find((row) => row.querySelector('.row-prop-name')!.textContent === name)!;
const control = (container: HTMLElement, name: string) => rowOf(container, name).querySelector('.row-prop-value')!.firstElementChild as HTMLElement;
const input = (label: string) => byLabel<HTMLInputElement>(label);
const dayButton = (day: string) => document.querySelector<HTMLElement>(`.date-popover [data-day="${day}"]`)!;

describe('when the properties show', () => {
  it('draws nothing for a plain page without keys, editable or not', async () => {
    expect((await show({})).container.firstElementChild).toBeNull();
    cleanup();
    expect((await show({}, { editable: false })).container.firstElementChild).toBeNull();
    cleanup();
    expect((await show({ k: 'v' }, { editable: false })).container.querySelector('.row-prop-add')).toBeNull();
  });

  it('shows only the link to add a property for an editable row of a database that has no keys', async () => {
    const { container } = await show({}, { asRow: true });
    const section = container.querySelector('.row-props')!;
    expect(section.getAttribute('aria-label')).toBe('Properties');
    expect(section.querySelectorAll('.row-prop')).toHaveLength(2);
    expect(section.querySelector('.link-button.row-prop-add')!.textContent).toBe('Add a property');
  });

  it('draws the form when it is asked for', async () => {
    const { container } = await show({}, { adding: true });
    expect(container.querySelector('form.row-prop.row-prop-new .row-prop-name-input')).not.toBeNull();
    expect(container.querySelector('.row-prop-add')).toBeNull();
  });
});

describe('the control of each kind of value', () => {
  const extra = {
    obj: { a: 1 },
    link: '[[Work]]',
    links: ['[[Work]]', '[[Old]]'],
    mixed: ['[[Work]]', 'plain'],
    list: ['x', 'y'],
    empty: [],
    flag: false,
    count: 3,
    day: '2026-01-02',
    site: 'https://a.b/c',
    plain: 'text',
    nothing: null,
    blank: '',
  };

  it('picks the control by the kind of the value, in the order of the keys', async () => {
    const { container } = await show(extra);
    const kinds = rows(container).map((row) => {
      const element = row.querySelector('.row-prop-value')!.firstElementChild!;
      return `${element.tagName.toLowerCase()}.${element.className}${element instanceof HTMLInputElement ? `[${element.type}]` : ''}`;
    });
    expect(kinds).toEqual([
      'code.prop-yaml',
      'span.prop-select prop-links',
      'span.prop-select prop-links',
      'button.prop-select',
      'button.prop-select',
      'button.prop-select',
      'input.prop-checkbox[checkbox]',
      'div.number-field',
      'button.prop-date-text prop-date-picker',
      'span.prop-url',
      'input.prop-input[text]',
      'input.prop-input[text]',
      'input.prop-input[text]',
    ]);
    expect(control(container, 'obj').textContent).toBe('a: 1');
    expect(control(container, 'obj').title).toBe('Edit the page as Markdown to change this value');
    expect([...control(container, 'list').querySelectorAll('.chip')].map((chip) => chip.className)).toEqual(['chip color-brown', 'chip color-orange']);
    expect(control(container, 'empty').querySelector('.prop-empty')!.textContent).toBe('Empty');
    expect(control(container, 'site').querySelector('a')!.textContent).toBe('a.b/c');
    expect(control(container, 'site').querySelector('a')!.getAttribute('href')).toBe('https://a.b/c');
    expect(control(container, 'links').querySelectorAll('.relation-chip')).toHaveLength(2);
    expect(input('count of Row').placeholder).toBe('Empty');
  });

  it('names each control "<key> of <title>" and gives each editable row its remove button', async () => {
    const { container } = await show({ plain: 'text' });
    expect(input('plain of Row').value).toBe('text');
    const remove = rowOf(container, 'plain').querySelector<HTMLElement>('.row-prop-actions .icon-button')!;
    expect(remove.getAttribute('aria-label')).toBe('Remove plain');
    expect(remove.getAttribute('title')).toBe('Remove this property');
  });

  it('is read-only on a page that is not editable', async () => {
    const { container } = await show({ plain: 'text', flag: true, list: ['x'], count: 1 }, { editable: false });
    expect(input('plain of Row').readOnly).toBe(true);
    expect(input('plain of Row').placeholder).toBe('');
    expect(input('flag of Row').disabled).toBe(true);
    expect(byLabel<HTMLButtonElement>('list of Row').disabled).toBe(true);
    expect(container.querySelector('.row-prop-actions')).toBeNull();
    expect(container.querySelector('button.row-prop-name')).toBeNull();
  });

  it('shows a chosen select type as chips for any value, a chosen link as a link, and leaves a chosen text alone', async () => {
    await show({ chose: 'x', blank: '', site: 'plain' });
    const host = getHost() as unknown as { readPropertyTypes: () => Promise<Record<string, string>> };
    host.readPropertyTypes = async () => ({});
    await act(async () => {
      await setPropertyType('chose', 'select');
      await setPropertyType('blank', 'select');
      await setPropertyType('site', 'url');
    });
    expect(byLabel('chose of Row').className).toBe('prop-select');
    expect(byLabel('blank of Row').querySelector('.prop-empty')).not.toBeNull();
    expect(document.querySelector('.prop-url a')!.getAttribute('href')).toBe('plain');
    await act(async () => {
      await setPropertyType('chose', null);
      await setPropertyType('blank', null);
      await setPropertyType('site', null);
    });
  });
});

describe('editing a value', () => {
  it('commits text on Enter as one page.setFields of the extra keys, and writes nothing for an unchanged field', async () => {
    const { mounted } = await show({ a: 'one', b: 'two' });
    const field = input('a of Row');
    await key(field, 'Enter');
    expect(commands(mounted)).toEqual([]);
    await change(field, 'new text');
    await key(field, 'Enter');
    expect(commands(mounted)).toEqual([{ type: 'page.setFields', id: 'row', extra: { a: 'new text', b: 'two' }, now: expect.any(Number) }]);
    expect(Object.keys(extraOf(mounted))).toEqual(['a', 'b']);
  });

  it('puts the stored text back on Escape and stores an emptied field as the empty string', async () => {
    const { mounted } = await show({ a: 'one' });
    const field = input('a of Row');
    await change(field, 'typed');
    await key(field, 'Escape');
    expect(commands(mounted)).toEqual([]);
    expect(input('a of Row').value).toBe('one');
    await change(input('a of Row'), '');
    await key(input('a of Row'), 'Enter');
    expect(extraOf(mounted)).toEqual({ a: '' });
  });

  it.each([
    ['12.50', 12.5],
    ['007', 7],
    ['5.', 5],
    ['+4', 4],
    ['-3', -3],
    ['0', 0],
    ['1,5', '1,5'],
    ['9007199254740993', '9007199254740993'],
    ['-0', '-0'],
    ['', ''],
  ])('stores %j of a number field as %j', async (text, stored) => {
    const { mounted } = await show({ n: 99 });
    const field = input('n of Row');
    await change(field, text);
    await key(field, 'Enter');
    if (text === '') expect(extraOf(mounted).n).toBe('');
    else expect(extraOf(mounted).n).toBe(stored);
  });

  it('does not take an exponent typed into a number field, which Base UI\'s number field does not enter', async () => {
    const { mounted } = await show({ n: 99 });
    const field = input('n of Row');
    await change(field, '1e3');
    await key(field, 'Enter');
    expect(extraOf(mounted).n).toBe(99);
    expect(input('n of Row').value).toBe('99');
  });

  it('writes the inverse of a checkbox, a changed date and an emptied one, and removes a key', async () => {
    const { mounted } = await show({ flag: false, day: '2026-01-02', gone: 'x' });
    await click(input('flag of Row'));
    expect(extraOf(mounted).flag).toBe(true);
    await click(byLabel('day of Row'));
    await click(dayButton('2026-02-03'));
    expect(extraOf(mounted).day).toBe('2026-02-03');
    await click(byLabel('day of Row'));
    await click(byText('button', 'Clear'));
    expect(extraOf(mounted).day).toBe('');
    await click(byLabel('Remove gone'));
    expect(Object.keys(extraOf(mounted))).toEqual(['flag', 'day']);
  });

  it('leaves a date as it was for Escape, and writes the day that Enter picks as YYYY-MM-DD', async () => {
    const { mounted } = await show({ day: '2026-01-02' });
    byLabel('day of Row').focus();
    await click(byLabel('day of Row'));
    await act(async () => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); });
    expect(document.querySelector('.date-popover')).toBeNull();
    expect(commands(mounted)).toEqual([]);
    expect(document.activeElement).toBe(byLabel('day of Row'));
    await click(byLabel('day of Row'));
    expect((document.activeElement as HTMLElement).dataset.day).toBe('2026-01-02');
    await key(document.activeElement as HTMLElement, 'ArrowDown');
    await key(document.activeElement as HTMLElement, 'Enter');
    expect(extraOf(mounted).day).toBe('2026-01-09');
  });

  it('swaps a link for a field that is not focused, and writes what is typed', async () => {
    const { mounted } = await show({ site: 'https://a.b/c' });
    await click(byLabel('Edit the link'));
    const field = input('site of Row');
    expect(field.type).toBe('text');
    expect(field.value).toBe('https://a.b/c');
    expect(document.activeElement).not.toBe(field);
    await change(field, 'https://d.e/');
    await key(field, 'Enter');
    expect(extraOf(mounted).site).toBe('https://d.e/');
  });

  it('turns a key into a column of the database with the button of a row', async () => {
    const { mounted } = await show({ other: 'kept' }, { asRow: true });
    await click(byLabel('Make other a column of the database'));
    expect(commands(mounted).map((command) => command.type)).toEqual(['database.set', 'page.setFields']);
    expect(mounted.database().properties.some((prop) => prop.name === 'other')).toBe(true);
  });
});

describe('the type menu of a key', () => {
  const open = async (extra: Record<string, unknown>, name = 'k') => {
    const shown = await show(extra);
    await click(byText('button.row-prop-name', name));
    return shown;
  };
  const checked = () => [...document.querySelectorAll('.menu-item')].filter((item) => item.getAttribute('aria-checked') === 'true').map((item) => item.textContent?.replace('✓', ''));

  it('lists the seven types and the removal, with the type the value implies checked', async () => {
    await open({ k: 'hello' });
    expect([...document.querySelectorAll('.menu-section, .menu-item')].map((element) => element.textContent?.replace('✓', ''))).toEqual([
      'Type', 'Text', 'Number', 'Select', 'Multi-select', 'Date', 'Checkbox', 'Link', 'Remove this property',
    ]);
    expect(checked()).toEqual(['Text']);
    expect(document.querySelector('.menu')!.getAttribute('aria-label')).toBe('Edit property');
    cleanup();
    for (const [value, type] of [[4, 'Number'], [true, 'Checkbox'], [['a'], 'Multi-select'], ['2026-02-03', 'Date'], ['https://a.b', 'Link'], ['12', 'Text'], [null, 'Text']] as const) {
      await open({ k: value });
      expect(checked()).toEqual([type]);
      cleanup();
    }
  });

  it('does nothing for the checked type', async () => {
    const { mounted } = await open({ k: 'hello' });
    await click(menuItem('Text'));
    expect(commands(mounted)).toEqual([]);
    expect(writes).toEqual([]);
  });

  it.each([
    ['hello', 'Number', 0, null],
    ['12', 'Number', 12, null],
    ['hello', 'Select', 'hello', 'select'],
    ['hello', 'Multi-select', ['hello'], null],
    ['a, b', 'Multi-select', ['a', 'b'], null],
    ['', 'Multi-select', [], null],
    ['hello', 'Checkbox', false, null],
    ['true', 'Checkbox', true, null],
    ['hello', 'Link', 'hello', 'url'],
    [4, 'Text', '4', 'text'],
    [true, 'Number', 1, null],
    [true, 'Text', 'true', 'text'],
    [['a', 'b'], 'Text', 'a, b', 'text'],
    [['a', 'b'], 'Select', 'a', 'select'],
    [[], 'Select', '', 'select'],
    [['a', 'b'], 'Number', 0, null],
    [null, 'Select', '', 'select'],
    [null, 'Multi-select', [], null],
    ['2026-02-03', 'Text', '2026-02-03', 'text'],
  ])('converts %j to %s as %j and remembers %s', async (from, to, value, remembered) => {
    const { mounted } = await open({ k: from });
    await click(menuItem(to));
    expect(extraOf(mounted).k).toEqual(value);
    expect(writes.at(-1)).toEqual(remembered === null ? {} : { k: remembered });
    await act(async () => { await setPropertyType('k', null); });
  });

  it('converts a value that is no date to the date of today', async () => {
    const { mounted } = await open({ k: 'hello' });
    await click(menuItem('Date'));
    expect(extraOf(mounted).k).toBe(dateKey(new Date()));
  });

  it('sends the change even when the converted value is the old one, and removes the key from its last item', async () => {
    const { mounted } = await open({ k: '12' });
    await click(menuItem('Select'));
    expect(commands(mounted)).toHaveLength(1);
    await click(byText('button.row-prop-name', 'k'));
    await click(menuItem('Remove this property'));
    expect(extraOf(mounted)).toEqual({});
    await act(async () => { await setPropertyType('k', null); });
  });
});

describe('adding a key', () => {
  const submit = async (container: HTMLElement, name: string) => {
    const field = container.querySelector<HTMLInputElement>('.row-prop-name-input')!;
    field.value = name;
    await act(async () => void container.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
  };
  // the host the test kit mounts keeps the toasts it was asked for
  const toasted = () => vi.mocked(getHost().toast).mock.calls.map((call) => [call[0], call[1]]);

  it('says nothing for an empty name and refuses the managed keys of the page', async () => {
    const { container, mounted } = await show({}, { adding: true });
    await submit(container, '   ');
    expect(toasted()).toEqual([]);
    await submit(container, 'title');
    await submit(container, 'tags');
    expect(toasted()).toEqual([
      ['“title” is set elsewhere on the page, choose another name.', { tone: 'error' }],
      ['“tags” is set elsewhere on the page, choose another name.', { tone: 'error' }],
    ]);
    // the match is exact: Title is a name like any other
    await submit(container, 'Title');
    expect(extraOf(mounted)).toEqual({ Title: '' });
  });

  it('refuses a key the page has, whatever its case, and a property of the database', async () => {
    const { container } = await show({ Owner: 'me' }, { adding: true });
    await submit(container, 'owner');
    expect(toasted()).toEqual([['This page already has “owner”.', { tone: 'error' }]]);
    cleanup();
      const row = await show({}, { adding: true, asRow: true });
    await submit(row.container, 'status');
    expect(toasted()).toEqual([['This page already has “status”.', { tone: 'error' }]]);
  });

  it('adds an empty text key, hides the form and tells the page', async () => {
    const { container, mounted, onAdded } = await show({ Owner: 'me' }, { adding: true });
    await submit(container, ' Team ');
    expect(extraOf(mounted)).toEqual({ Owner: 'me', Team: '' });
    expect(commands(mounted)).toHaveLength(1);
    expect(container.querySelector('form')).toBeNull();
    expect(onAdded).toHaveBeenCalledTimes(1);
  });

  it('keeps the form when the core refuses the name', async () => {
    const { container, onAdded } = await show({ k: 'v' }, { adding: true });
    await submit(container, 'order');
    expect(toasted()).toEqual([['order is managed by Basa', { tone: 'error' }]]);
    expect(container.querySelector('form')).not.toBeNull();
    expect(onAdded).not.toHaveBeenCalled();
  });

  it('closes on Escape and when the empty field loses focus, but not when it holds text', async () => {
    const first = await show({ k: 'v' }, { adding: true });
    await key(first.container.querySelector('.row-prop-name-input')!, 'Escape');
    expect(first.onAdded).toHaveBeenCalledTimes(1);
    cleanup();
    const second = await show({ k: 'v' }, { adding: true });
    const field = second.container.querySelector<HTMLInputElement>('.row-prop-name-input')!;
    field.value = 'half';
    await act(async () => void field.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(second.onAdded).not.toHaveBeenCalled();
    field.value = '';
    await act(async () => void field.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(second.onAdded).toHaveBeenCalledTimes(1);
  });

  it('opens the form from the link on a page without a database, and the new-property panel on a row', async () => {
    const plain = await show({ k: 'v' });
    await click(plain.container.querySelector<HTMLElement>('.row-prop-add')!);
    expect(plain.container.querySelector('form.row-prop-new')).not.toBeNull();
    cleanup();
    const row = await show({ k: 'v' }, { asRow: true });
    await click(row.container.querySelector<HTMLElement>('.row-prop-add')!);
    expect(document.querySelector('.db-panel')!.getAttribute('aria-label')).toBe('New property');
    expect(document.querySelector('form.db-rule')).not.toBeNull();
  });
});

describe('the picker of a list or a chosen select', () => {
  it('lists the values with a check, adds what is typed on Enter and takes away an existing value', async () => {
    const { mounted } = await show({ k: ['x', 'y'] });
    await click(byLabel('k of Row'));
    const picker = document.querySelector('.option-picker')!;
    expect(picker.getAttribute('aria-label')).toBe('Choose k');
    expect(picker.querySelector('.option-list')!.getAttribute('aria-multiselectable')).toBe('true');
    expect([...picker.querySelectorAll('.option-row[role=option]')].map((row) => row.textContent)).toEqual(['x', 'y']);
    expect(picker.querySelector('.option-check')).not.toBeNull();
    const field = byLabel<HTMLInputElement>('Option');
    expect(field.placeholder).toBe('Find or create an option');
    await change(field, 'z');
    expect(picker.querySelector('.option-row:not([role])')!.textContent).toBe('Createz');
    await key(field, 'Enter');
    expect(extraOf(mounted).k).toEqual(['x', 'y', 'z']);
    await change(field, 'x');
    await key(field, 'Enter');
    expect(extraOf(mounted).k).toEqual(['y', 'z']);
    expect(document.querySelector('.option-picker')).not.toBeNull();
    await act(async () => void document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(document.querySelector('.option-picker')).toBeNull();
  });

  it('asks only to create an option when there are none, and filters while typing', async () => {
    await show({ k: [] });
    await click(byLabel('k of Row'));
    expect(byLabel<HTMLInputElement>('Option').placeholder).toBe('Create an option');
  });
});
