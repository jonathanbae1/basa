// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { parseRich, type RichBlock } from '../../../core/richBlocks';
import { charts } from '../../charts/testkit';
import { Callout } from '../Blocks';
import { CodeBlock } from '../Extras';

vi.mock('../../charts/echarts', async () => {
  const { fakeEcharts } = await import('../../charts/testkit');
  return fakeEcharts();
});

let editor: Editor | undefined;
let host: HTMLElement | undefined;
beforeEach(() => { charts.length = 0; });
function dismiss() {
  editor?.destroy();
  host?.remove();
  editor = host = undefined;
}
afterEach(dismiss);

const bars = 'type: bar\ndata:\n  - {label: A, value: 1}\n  - {label: B, value: 2, link: "[[Page]]"}\n  - {label: C, value: 3}';

async function setup(text: string, { editable = true, language = 'chart' } = {}) {
  dismiss();
  const element = host = document.createElement('div');
  document.body.append(element);
  const made = new Editor({
    element, editable,
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [{ type: 'codeBlock', attrs: { language }, content: [{ type: 'text', text }] }] },
  });
  editor = made;
  await vi.waitFor(() => expect(made.view.dom.querySelector('.rich-toggle')).not.toBeNull());
  const root = made.view.dom;
  return {
    root,
    text: () => made.state.doc.firstChild!.textContent,
    openTable: () => { root.querySelector<HTMLButtonElement>('.rich-edit-data')!.click(); },
    cell: (row: number, col: number) => root.querySelector<HTMLInputElement>(`.rich-grid input[data-row="${row}"][data-col="${col}"]`)!,
    select: (row: number, col: number) => root.querySelector<HTMLSelectElement>(`.rich-grid select[data-row="${row}"][data-col="${col}"]`)!,
    // the block the saved text reads as
    block: <K extends RichBlock['kind']>(kind: K) => {
      const parsed = parseRich(language, made.state.doc.firstChild!.textContent);
      if ('warning' in parsed) throw new Error(parsed.warning);
      expect(parsed.block.kind).toBe(kind);
      return parsed.block as Extract<RichBlock, { kind: K }>;
    },
    // the person picks a choice in a select, or a radio
    choose(control: HTMLSelectElement | HTMLInputElement, value?: string) {
      control.focus();
      if (control instanceof HTMLSelectElement) control.value = value!;
      else control.checked = true;
      control.dispatchEvent(new Event('change', { bubbles: true }));
    },
    // the person types into a cell and presses a key there
    type(input: HTMLInputElement, value: string, key?: string, init: KeyboardEventInit = {}) {
      input.focus();
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      if (key) input.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
    },
    heads: () => [...root.querySelectorAll('.rich-grid th')].map(head => head.textContent).filter(Boolean),
  };
}

it('writes an edited value as the normal text of the block, drawn again, with one undo to the old text', async () => {
  const page = await setup(bars);
  const before = page.text();
  page.openTable();
  expect(page.cell(0, 0).value).toBe('A');
  page.type(page.cell(1, 1), '5', 'Enter');
  expect(page.text()).toContain('value: 5');
  expect(page.text()).toContain('[[Page]]');
  expect(page.text()).not.toBe(before);
  await vi.waitFor(() => expect(charts.at(-1)!.last().series[0].data.map(item => item.value)).toEqual([1, 5, 3]));
  // Enter goes down a row, in the same column, and the table is still open
  expect(document.activeElement).toBe(page.cell(2, 1));
  expect(page.cell(1, 1).value).toBe('5');
  editor!.commands.undo();
  expect(page.text()).toBe(before);
  await vi.waitFor(() => expect(page.cell(1, 1).value).toBe('2'));
});

it('keeps the link of a row that is edited, and the fields the table does not show', async () => {
  const page = await setup('type: bar\ntitle: Visits\nunit: k\ndata:\n  - {label: A, value: 1, link: "[[Page]]"}');
  page.openTable();
  page.type(page.cell(0, 0), 'Alpha', 'Enter');
  expect(page.text()).toContain('label: Alpha');
  expect(page.text()).toContain("link: '[[Page]]'");
  expect(page.text()).toContain('title: Visits');
  expect(page.text()).toContain('unit: k');
});

it('commits on Tab and on leaving the cell, and moves with the focus', async () => {
  const page = await setup(bars);
  page.openTable();
  page.type(page.cell(0, 1), '9');
  // the focus leaves for the next cell, as it does with Tab
  page.cell(0, 1).dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: page.cell(0, 0) }));
  await vi.waitFor(() => expect(page.text()).toContain('value: 9'));
  expect(document.activeElement).toBe(page.cell(0, 0));
});

it('marks a cell that does not hold what its column needs, and writes nothing', async () => {
  const page = await setup(bars);
  page.openTable();
  const before = page.text();
  const cell = page.cell(0, 1);
  page.type(cell, 'abc', 'Enter');
  expect(page.text()).toBe(before);
  expect(cell.getAttribute('aria-invalid')).toBe('true');
  expect(cell.title).toBeTruthy();
  expect(page.root.querySelector('.rich-grid-note')!.textContent).toBe(cell.title);
  expect(document.activeElement).toBe(cell);
  // typing again takes the mark off
  page.type(cell, '4');
  expect(cell.hasAttribute('aria-invalid')).toBe(false);
});

it('marks a value that the core refuses, such as a negative one in a pie', async () => {
  const page = await setup('type: pie\ndata:\n  - {label: A, value: 1}\n  - {label: B, value: 2}');
  page.openTable();
  const before = page.text();
  page.type(page.cell(0, 1), '-4', 'Enter');
  expect(page.text()).toBe(before);
  expect(page.cell(0, 1).getAttribute('aria-invalid')).toBe('true');
  expect(page.cell(0, 1).title).not.toBe('Enter a number.');
});

it('adds a row that the format takes and focuses it, deletes a row, and keeps between 1 and 256 rows', async () => {
  const page = await setup('type: bar\ndata:\n  - {label: A, value: 1}');
  page.openTable();
  const remove = () => [...page.root.querySelectorAll<HTMLButtonElement>('.rich-grid-remove')];
  expect(remove()[0]!.disabled).toBe(true);
  page.root.querySelector<HTMLButtonElement>('.rich-grid-add')!.click();
  expect(page.text()).toBe('type: bar\ndata: [{label: A, value: 1}, {label: New, value: 0}]');
  expect(document.activeElement).toBe(page.cell(1, 0));
  expect(remove().map(button => button.disabled)).toEqual([false, false]);
  remove()[0]!.click();
  expect(page.text()).toBe('type: bar\ndata: [{label: New, value: 0}]');
  expect(document.activeElement).toBe(page.cell(0, 0));
  expect(remove()[0]!.disabled).toBe(true);
});

it('stops offering rows at 256', async () => {
  const rows = Array.from({ length: 256 }, (_, at) => `  - {label: r${at}, value: 1}`).join('\n');
  const page = await setup(`type: bar\ndata:\n${rows}`);
  page.openTable();
  const add = page.root.querySelector<HTMLButtonElement>('.rich-grid-add')!;
  expect(add.disabled).toBe(true);
  expect(page.root.querySelectorAll('.rich-grid tbody tr')).toHaveLength(256);
});

it.each([
  ['series', 'type: line\nseries: [Mon, Tue]\ndata:\n  - {label: A, values: [1, 2]}', ['Label', 'Mon', 'Tue']],
  ['scatter', 'type: scatter\ndata:\n  - {x: 1, y: 2}', ['X', 'Y', 'Size', 'Label']],
  ['bubble', 'type: bubble\ndata:\n  - {x: 1, y: 2, size: 3}', ['X', 'Y', 'Size', 'Label']],
  ['heatmap', 'type: heatmap\ndata:\n  - {x: a, y: b, value: 3}', ['X', 'Y', 'Value']],
  ['calendar', 'type: calendar\ndata:\n  - {date: 2026-12-14, value: 3}', ['Date', 'Value']],
])('has the columns of a %s chart', async (_, text, heads) => {
  const page = await setup(text);
  page.openTable();
  expect(page.heads()).toEqual(heads);
});

it('edits a series value, an optional size, and a day', async () => {
  const series = await setup('type: line\nseries: [Mon, Tue]\ndata:\n  - {label: A, values: [1, 2]}');
  series.openTable();
  series.type(series.cell(0, 2), '7', 'Enter');
  expect(series.text()).toContain('values: [1, 7]');

  const scatter = await setup('type: scatter\ndata:\n  - {x: 1, y: 2, size: 5, label: P}');
  scatter.openTable();
  scatter.type(scatter.cell(0, 2), '', 'Enter');
  expect(scatter.text()).toBe('type: scatter\ndata: [{x: 1, y: 2, label: P}]');

  const calendar = await setup('type: calendar\ndata:\n  - {date: 2026-12-14, value: 3}');
  calendar.openTable();
  calendar.type(calendar.cell(0, 0), '2026-13-45', 'Enter');
  expect(calendar.cell(0, 0).getAttribute('aria-invalid')).toBe('true');
  expect(calendar.text()).toContain('2026-12-14');
  calendar.type(calendar.cell(0, 0), '2026-12-15', 'Enter');
  expect(calendar.text()).toContain('2026-12-15');
});

it('stays open with the focus in the cell after the block is drawn again, and closes with Escape or Done', async () => {
  const page = await setup(bars);
  page.openTable();
  page.type(page.cell(0, 1), '8', 'Enter');
  expect(page.root.querySelectorAll('.rich-grid')).toHaveLength(1);
  expect(document.activeElement).toBe(page.cell(1, 1));
  // a write by others draws the block again; the table is still there, with the focus where it was
  editor!.view.dispatch(editor!.state.tr.insertText('# note\n', 1));
  await vi.waitFor(() => expect(page.root.querySelectorAll('.rich-grid')).toHaveLength(1));
  expect(document.activeElement).toBe(page.cell(1, 1));
  page.cell(1, 1).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  expect(page.root.querySelector('.rich-grid')).toBeNull();
  expect(page.root.querySelector('.rich-edit-data')!.textContent).toBe('Edit data');
  page.openTable();
  expect(page.root.querySelector('.rich-edit-data')!.textContent).toBe('Done');
  page.root.querySelector<HTMLButtonElement>('.rich-edit-data')!.click();
  expect(page.root.querySelector('.rich-grid')).toBeNull();
});

it('keeps the table open when Escape only cancels an IME composition', async () => {
  const page = await setup(bars);
  page.openTable();
  const cell = page.cell(0, 1);
  cell.focus();
  cell.value = '한글';
  cell.dispatchEvent(new Event('input', { bubbles: true }));
  cell.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', isComposing: true, bubbles: true, cancelable: true }));
  expect(page.root.querySelector('.rich-grid')).not.toBeNull();
  expect(page.cell(0, 1).value).toBe('한글');
});

it('does not take a table edit for an edit of the source', async () => {
  const page = await setup(bars);
  page.openTable();
  page.type(page.cell(0, 1), '8', 'Enter');
  const text = page.text();
  // opening and closing the source writes nothing: the block was not edited there
  page.root.querySelector<HTMLButtonElement>('.rich-toggle')!.click();
  expect(page.root.querySelector('.rich-grid')).toBeNull();
  expect(page.root.querySelector<HTMLElement>('.rich-edit-data')!.hidden).toBe(true);
  page.root.querySelector<HTMLButtonElement>('.rich-toggle')!.click();
  expect(page.text()).toBe(text);
  expect(page.root.querySelector('.rich-grid')).not.toBeNull();
});

it('keeps the typing of a cell away from the editor around it', async () => {
  const page = await setup(bars);
  page.openTable();
  const seen = vi.fn();
  page.root.addEventListener('keydown', seen);
  page.root.addEventListener('input', seen);
  page.type(page.cell(0, 0), 'Z', 'x');
  expect(seen).not.toHaveBeenCalled();
});

it('offers no table for a chart that reads a table or a database, or in an editor that cannot be changed', async () => {
  const from = await setup('type: bar\nfrom: {table: abc, label: Name, value: N}');
  expect(from.root.querySelector('.rich-edit-data')).toBeNull();
  const readOnly = await setup(bars, { editable: false });
  expect(readOnly.root.querySelector<HTMLElement>('.rich-edit-data')?.hidden ?? true).toBe(true);
  const timeline = await setup('from: {database: abc, view: Board, date: Due, label: Name}', { language: 'timeline' });
  expect(timeline.root.querySelector('.rich-edit-data')).toBeNull();
});

it('edits stats: text or a number as the value, a choice, and leaves a value from a database alone', async () => {
  const page = await setup(
    'title: Size\nitems:\n  - {label: App, value: 33.7 MiB}\n  - {label: Done, value: 8}\n  - {label: Pages, from: {database: abc, view: All, calc: countAll}}',
    { language: 'stats' },
  );
  page.openTable();
  expect(page.heads()).toEqual(['Label', 'Value', 'Unit', 'Change', 'Better when', 'Note']);
  expect(page.cell(2, 1).disabled).toBe(true);
  page.type(page.cell(0, 1), '31 MiB', 'Enter');
  page.type(page.cell(1, 1), '12', 'Enter');
  page.type(page.cell(0, 3), '-4', 'Enter');
  page.choose(page.select(0, 4), 'down');
  const { items, title } = page.block('stats');
  expect(title).toBe('Size');
  expect(items[0]).toEqual({ label: 'App', value: '31 MiB', delta: -4, good: 'down' });
  expect(items[1]).toEqual({ label: 'Done', value: 12 });
  expect(items[2]!.from).toEqual({ database: 'abc', view: 'All', calc: 'countAll' });
  // an optional cell left empty takes its field away
  page.choose(page.select(0, 4), '');
  expect(page.block('stats').items[0]!.good).toBeUndefined();
});

it('keeps stats between 1 and 6 items', async () => {
  const page = await setup('items: [{label: A, value: 1}]', { language: 'stats' });
  page.openTable();
  const add = () => page.root.querySelector<HTMLButtonElement>('.rich-grid-add')!;
  expect(page.root.querySelector<HTMLButtonElement>('.rich-grid-remove')!.disabled).toBe(true);
  for (let n = 1; n < 6; n++) add().click();
  expect(page.block('stats').items).toHaveLength(6);
  expect(add().disabled).toBe(true);
  expect(add().title).toBe('Stats hold up to 6 items.');
});

it('edits a timeline: a date, a label and a state, and refuses a date the format does not take', async () => {
  const page = await setup('items:\n  - {date: 2026-12-01, label: Plan}\n  - {date: 2026-12-10, label: Build, state: planned}', { language: 'timeline' });
  page.openTable();
  expect(page.heads()).toEqual(['Date', 'Label', 'State', 'Detail', 'Link']);
  page.type(page.cell(1, 1), 'Ship', 'Enter');
  page.choose(page.select(1, 2), 'done');
  expect(page.block('timeline').items![1]).toEqual({ date: '2026-12-10', label: 'Ship', state: 'done' });
  const before = page.text();
  page.type(page.cell(0, 0), 'next week', 'Enter');
  expect(page.text()).toBe(before);
  expect(page.cell(0, 0).getAttribute('aria-invalid')).toBe('true');
});

const laptops = 'title: Laptop\npick: Air\noptions:\n  - name: Air\n    pros: [Light, Quiet]\n    facts: {Weight: 1.2, Price: $999}\n  - name: Pro\n    cons: [Heavy]\n    facts: {Weight: 1.6}';

it('edits a comparison: one column per fact, pros as a list, and the pick follows a renamed option', async () => {
  const page = await setup(laptops, { language: 'compare' });
  page.openTable();
  expect(page.heads()).toEqual(['Pick', 'Name', 'Summary', 'Pros', 'Cons', 'Weight', 'Price']);
  expect(page.cell(0, 0).checked).toBe(true);
  expect(page.cell(0, 3).value).toBe('Light; Quiet');
  page.type(page.cell(0, 1), 'Air 13', 'Enter');
  page.type(page.cell(1, 3), 'Fast;  Bright screen ;', 'Enter');
  page.type(page.cell(1, 6), '1499', 'Enter');
  let block = page.block('compare');
  expect(block.pick).toBe('Air 13');
  expect(block.title).toBe('Laptop');
  expect(block.options[1]).toEqual({ name: 'Pro', pros: ['Fast', 'Bright screen'], cons: ['Heavy'], facts: { Weight: 1.6, Price: 1499 } });
  // the other radio picks the other option
  page.choose(page.cell(1, 0));
  expect(page.block('compare').pick).toBe('Pro');
  // emptying an option's only fact takes its facts away
  page.type(page.cell(0, 5), '', 'Enter');
  // the columns stay where they were, though Price is now the first fact of the first option
  expect(page.heads()).toEqual(['Pick', 'Name', 'Summary', 'Pros', 'Cons', 'Weight', 'Price']);
  page.type(page.cell(0, 6), '', 'Enter');
  block = page.block('compare');
  expect(block.options[0]!.facts).toBeUndefined();
});

it('keeps a comparison valid: 2 to 4 options with new names, and a pick when the picked one is deleted', async () => {
  const page = await setup(laptops, { language: 'compare' });
  page.openTable();
  const add = () => page.root.querySelector<HTMLButtonElement>('.rich-grid-add')!;
  const remove = () => [...page.root.querySelectorAll<HTMLButtonElement>('.rich-grid-remove')];
  expect(remove().map(button => button.disabled)).toEqual([true, true]);
  add().click();
  add().click();
  expect(page.block('compare').options.map(option => option.name)).toEqual(['Air', 'Pro', 'Option 3', 'Option 4']);
  expect(add().disabled).toBe(true);
  remove()[0]!.click();
  const block = page.block('compare');
  expect(block.options.map(option => option.name)).toEqual(['Pro', 'Option 3', 'Option 4']);
  expect(block.pick).toBe('Pro');
});

// The press on a choice moves the focus before the choice is made. Had the table been drawn again then, the control
// pressed would be gone from the page and the click or the choice would reach nothing.
it('writes the typing of a cell with a pick or a choice made by the pointer, without losing either', async () => {
  const page = await setup(laptops, { language: 'compare' });
  page.openTable();
  // typed, not yet committed; the press on the radio takes the focus nowhere, as WebKit does
  page.type(page.cell(1, 2), 'Bigger screen');
  const radio = page.cell(1, 0);
  radio.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
  page.cell(1, 2).blur();
  expect(radio.isConnected).toBe(true);
  radio.checked = true;
  radio.dispatchEvent(new Event('change', { bubbles: true }));
  const block = page.block('compare');
  expect(block.pick).toBe('Pro');
  expect(block.options[1]!.summary).toBe('Bigger screen');

  const timeline = await setup('items:\n  - {date: 2026-12-01, label: Plan}\n  - {date: 2026-12-10, label: Build}', { language: 'timeline' });
  timeline.openTable();
  // here the focus goes to the select, as Chromium does
  timeline.type(timeline.cell(0, 3), 'Kickoff');
  const select = timeline.select(1, 2);
  select.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
  select.focus();
  expect(select.isConnected).toBe(true);
  select.value = 'done';
  select.dispatchEvent(new Event('change', { bubbles: true }));
  const items = timeline.block('timeline').items!;
  expect(items[0]!.detail).toBe('Kickoff');
  expect(items[1]!.state).toBe('done');
});

it('leaves a list with a ; in one of its items to the source', async () => {
  const page = await setup("pick: A\noptions:\n  - name: A\n    pros: ['Fast; cheap']\n  - name: B", { language: 'compare' });
  page.openTable();
  expect(page.cell(0, 3).disabled).toBe(true);
  page.type(page.cell(0, 1), 'Alpha', 'Enter');
  expect(page.block('compare').options[0]!.pros).toEqual(['Fast; cheap']);
});

it.each([
  ['series', 'type: line\nseries: [Mon, Tue]\ndata:\n  - {label: A, values: [1, 2]}'],
  ['scatter', 'type: scatter\ndata:\n  - {x: 1, y: 2}'],
  ['bubble', 'type: bubble\ndata:\n  - {x: 1, y: 2, size: 3}'],
  ['heatmap', 'type: heatmap\ndata:\n  - {x: a, y: b, value: 3}'],
  ['calendar', 'type: calendar\ndata:\n  - {date: 2026-12-14, value: 3}'],
  ['pie', 'type: pie\ndata:\n  - {label: A, value: 3}'],
])('adds a row to a %s chart that the format accepts', async (_, text) => {
  const page = await setup(text);
  page.openTable();
  page.root.querySelector<HTMLButtonElement>('.rich-grid-add')!.click();
  expect(page.root.querySelectorAll('.rich-grid tbody tr')).toHaveLength(2);
  expect(page.root.querySelector('.rich-grid-note')!.textContent).toBe('');
});
