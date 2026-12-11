// @vitest-environment happy-dom
// To-do lists and checklists in the editor: what Turn into does to an item, what the date chip shows and writes, and that
// the Markdown of a page is the only record of both.
import { Editor } from '@tiptap/core';
import type { JSONContent } from '@tiptap/core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { docToMarkdown } from '../../core/markdown/serialize';
import type { DocNode } from '../../core/model';
import { dueLabel } from './DueChip';
import type { DueChipRequest } from './DueChip';
import { dueMarkers, markerDeletion, selectedMarker, writeDue } from './dueMarker';
import type { DueValue } from './dueMarker';
import { createExtensions } from './extensions';
import { listItemAtCursor, turnListItem } from './turnInto';
import { turnInto } from './EditorMenus';
import { slashTurn } from './SlashCommand';
import { FormatBar } from '../../touch/formatBar';

const editors: Editor[] = [];
function mount(source: string, dueChip?: (request: DueChipRequest) => void): Editor {
  const element = document.body.appendChild(document.createElement('div'));
  const editor = new Editor({
    element,
    extensions: createExtensions({
      getTitle: () => null, subscribe: () => () => {}, open: () => {}, findPages: () => [], createPage: () => null,
      resolveTarget: () => null, createFromTarget: () => null, renderEmbed: () => null, openTag: () => {},
      createChild: () => null, openDate: () => {}, onBlockMenu: () => {}, resolvePage: () => null, dueChip,
    }),
    content: markdownToDoc(source) as JSONContent,
  });
  editors.push(editor);
  return editor;
}
const saved = (editor: Editor) => docToMarkdown(editor.getJSON() as DocNode, { titleOf: () => null });

beforeEach(() => vi.useFakeTimers({ toFake: ['Date'] }));
afterEach(() => {
  vi.useRealTimers();
  for (const editor of editors.splice(0)) { editor.view.dom.parentElement?.remove(); editor.destroy(); }
});

// where the nth to-do or checklist item starts, and a position inside its first line
function item(editor: Editor, n: number): { pos: number; line: number } {
  const found: number[] = [];
  editor.state.doc.descendants((node, pos) => { if (node.type.name === 'taskItem') found.push(pos); });
  return { pos: found[n]!, line: found[n]! + 2 };
}
const kinds = (editor: Editor) => {
  const found: string[] = [];
  editor.state.doc.descendants((node) => {
    if (node.type.name === 'taskList') found.push(node.attrs.checklist ? 'checklist' : 'todo');
  });
  return found;
};
const chip = (editor: Editor) => editor.view.dom.querySelector<HTMLElement>('.due-chip');
// a key as the keyboard sends it: the handlers dispatch what they make, as in the app
function press(editor: Editor, key: string, shiftKey = false): boolean {
  const event = new KeyboardEvent('keydown', { key, shiftKey });
  return Boolean(editor.view.someProp('handleKeyDown', (handle) => handle(editor.view, event)));
}

describe('a checklist page', () => {
  it.each([
    '+ [ ] Socks\n+ [x] Passport\n',
    '- [ ] Trip\n  + [ ] Socks\n  + [/] Passport\n',
    '- [ ] Pack 📅 2026-12-15 09:00\n\n+ [ ] Charger\n',
  ])('loads into the editor and is saved byte for byte: %j', (source) => {
    const editor = mount(source);
    expect(saved(editor)).toBe(source);
  });
});

describe('Turn into To-do list and Checklist', () => {
  const trip = '- [ ] one\n- [x] **two** plain\n  - [ ] child\n- [ ] three\n';

  it('turns the item under the caret into a checklist item and splits the rest of the list off, keeping text, marks and nesting', () => {
    const editor = mount(trip);
    expect(turnListItem(editor, item(editor, 1).pos, { kind: 'checklist' })).toBe(true);
    expect(kinds(editor)).toEqual(['todo', 'checklist', 'todo', 'todo']);
    expect(saved(editor)).toBe('- [ ] one\n\n+ [x] **two** plain\n  - [ ] child\n\n- [ ] three\n');
  });

  it('turns it back into a to-do, again with its box, text, marks and nesting', () => {
    const editor = mount(trip);
    turnListItem(editor, item(editor, 1).pos, { kind: 'checklist' });
    turnListItem(editor, item(editor, 1).pos, { kind: 'taskList' });
    expect(kinds(editor)).toEqual(['todo', 'todo', 'todo', 'todo']);
    const middle = editor.state.doc.child(1).firstChild!;
    expect(middle.attrs.checked).toBe(true);
    expect(middle.firstChild!.child(0).marks.map((mark) => mark.type.name)).toEqual(['bold']);
    expect(middle.child(1).type.name).toBe('taskList');
    expect(middle.textContent).toBe('two plainchild');
  });

  it('keeps a custom box state and the block id when the kind changes', () => {
    const editor = mount('- [/] Passport ^p1\n');
    turnListItem(editor, item(editor, 0).pos, { kind: 'checklist' });
    expect(saved(editor)).toBe('+ [/] Passport ^p1\n');
  });

  it('turns a paragraph and a bullet into either kind from the block menu', () => {
    const editor = mount('Socks\n\n- Passport\n');
    turnInto(editor, 0, { kind: 'checklist' });
    expect(saved(editor)).toBe('+ [ ] Socks\n\n- Passport\n');
    let bullet = 0;
    editor.state.doc.descendants((node, pos) => { if (node.type.name === 'listItem') bullet = pos; });
    turnListItem(editor, bullet, { kind: 'taskList' });
    expect(saved(editor)).toBe('+ [ ] Socks\n\n- [ ] Passport\n');
  });

  it('indents a checklist item into a checklist and a to-do item into a to-do list', () => {
    const editor = mount('+ [ ] Packing\n+ [ ] Socks\n\n- [ ] Trip\n- [ ] Book\n');
    editor.commands.setTextSelection(item(editor, 1).line);
    expect(editor.commands.keyboardShortcut('Tab')).toBe(true);
    expect(saved(editor).startsWith('+ [ ] Packing\n  + [ ] Socks\n')).toBe(true);
    editor.commands.setTextSelection(item(editor, 3).line);
    editor.commands.keyboardShortcut('Tab');
    expect(saved(editor)).toBe('+ [ ] Packing\n  + [ ] Socks\n\n- [ ] Trip\n  - [ ] Book\n');
  });

  // the item above already holds a nested list of the other kind: the indented item keeps its own kind in a list of its
  // own beside that one, and the page reads back with the same kinds
  it.each([
    ['+ [ ] Packing\n  - [ ] Buy a bag\n+ [ ] Socks\n', 2, ['checklist', 'todo', 'checklist']],
    ['- [ ] Trip\n  + [ ] Socks\n- [ ] Book\n', 2, ['todo', 'checklist', 'todo']],
  ])('indents an item under one that holds a list of the other kind, keeping its kind: %j', (source, n, expected) => {
    const editor = mount(source);
    editor.commands.setTextSelection(item(editor, n).line);
    expect(editor.commands.keyboardShortcut('Tab')).toBe(true);
    expect(kinds(editor)).toEqual(expected);
    const text = saved(editor);
    expect(kinds(mount(text))).toEqual(expected);
    expect(saved(mount(text))).toBe(text);
  });

  it('joins an indented item to the list already under the item above when that list is of its kind', () => {
    const editor = mount('+ [ ] Packing\n  + [ ] Bag\n+ [ ] Socks\n');
    editor.commands.setTextSelection(item(editor, 2).line);
    editor.commands.keyboardShortcut('Tab');
    expect(saved(editor)).toBe('+ [ ] Packing\n  + [ ] Bag\n  + [ ] Socks\n');
  });

  // Shift-Tab into a list of the other kind: the lifted item keeps its kind in a list of its own between the two halves
  it.each([
    ['- [ ] Trip\n  + [ ] Socks\n  + [ ] Charger\n- [ ] Book\n', 2,
      '- [ ] Trip\n  + [ ] Socks\n\n+ [ ] Charger\n\n- [ ] Book\n', ['todo', 'checklist', 'checklist', 'todo']],
    ['+ [ ] Packing\n  - [ ] Buy a bag\n+ [ ] Socks\n', 1,
      '+ [ ] Packing\n\n- [ ] Buy a bag\n\n+ [ ] Socks\n', ['checklist', 'todo', 'checklist']],
  ])('outdents an item into a list of the other kind, keeping its kind: %j', (source, n, expected, listKinds) => {
    const editor = mount(source);
    editor.commands.setTextSelection(item(editor, n).line);
    expect(press(editor, 'Tab', true)).toBe(true);
    expect(saved(editor)).toBe(expected);
    expect(kinds(editor)).toEqual(listKinds);
    editor.commands.undo();
    expect(saved(editor)).toBe(source);
  });

  it('outdents into a list of the same kind as before: the item joins it', () => {
    const editor = mount('+ [ ] Packing\n  + [ ] Bag\n+ [ ] Socks\n');
    editor.commands.setTextSelection(item(editor, 1).line);
    press(editor, 'Tab', true);
    expect(saved(editor)).toBe('+ [ ] Packing\n+ [ ] Bag\n+ [ ] Socks\n');
  });

  // the phone's Outdent and Indent buttons move the item as Shift-Tab and Tab do, and the caret stays where it was in it
  it.each([
    ['outdent', '- [ ] Trip\n  + [ ] Socks\n  + [ ] Charger\n- [ ] Book\n', '- [ ] Trip\n  + [ ] Socks\n\n+ [ ] Charger\n\n- [ ] Book\n'],
    ['indent', '+ [ ] Packing\n  - [ ] Buy a bag\n+ [ ] Charger\n', '+ [ ] Packing\n  - [ ] Buy a bag\n  + [ ] Charger\n'],
  ])('the format bar\'s %s keeps the item\'s kind and the caret in it', (action, source, expected) => {
    const editor = mount(source);
    const bar = new FormatBar(() => {});
    bar.attach(editor);
    editor.commands.setTextSelection(item(editor, 2).line + 4);
    expect(bar.run({ action })).toEqual({ ok: true });
    expect(saved(editor)).toBe(expected);
    const { $from, empty } = editor.state.selection;
    expect(empty).toBe(true);
    expect($from.parent.textContent).toBe('Charger');
    expect($from.parentOffset).toBe(4);
    bar.attach(null);
  });

  it('makes /todo a to-do list and /checklist a checklist from an empty line, and either one back into text from its own kind', () => {
    const editor = mount('\n');
    editor.commands.setTextSelection(1);
    slashTurn(editor, { kind: 'checklist' });
    expect(kinds(editor)).toEqual(['checklist']);
    slashTurn(editor, { kind: 'checklist' });
    expect(kinds(editor)).toEqual([]);
    slashTurn(editor, { kind: 'taskList' });
    expect(kinds(editor)).toEqual(['todo']);
    slashTurn(editor, { kind: 'checklist' });
    expect(kinds(editor)).toEqual(['checklist']);
    expect(saved(editor)).toBe('+ [ ]\n');
  });

  it('knows the kind of list the caret is in', () => {
    const editor = mount('+ [ ] Socks\n\n- [ ] Trip\n');
    editor.commands.setTextSelection(item(editor, 0).line);
    expect(listItemAtCursor(editor)).toBe(item(editor, 0).pos);
  });
});

describe('the date chip of a to-do', () => {
  beforeEach(() => vi.setSystemTime(new Date(2026, 11, 11, 10, 0)));

  const set = (due: string, remindAt: string | null = null): DueValue => ({ due, remindAt });
  it.each<[string, string, DueValue | null, string]>([
    ['sets a date', '- [ ] Send invoice\n', set('2026-12-15'), '- [ ] Send invoice 📅 2026-12-15\n'],
    ['adds a time', '- [ ] Send invoice 📅 2026-12-15\n', set('2026-12-15', '09:00'), '- [ ] Send invoice 📅 2026-12-15 09:00\n'],
    ['changes the date in place, keeping the tag and the id', '- [ ] Call Meta 📅 2026-11-20 #work ^a1\n', set('2026-11-21'), '- [ ] Call Meta 📅 2026-11-21 #work ^a1\n'],
    ['appends the marker to the line, before the id', '- [ ] Call Meta #work ^a1\n', set('2026-11-21'), '- [ ] Call Meta #work 📅 2026-11-21 ^a1\n'],
    ['clears the date and the time', '- [ ] Send invoice 📅 2026-12-15 09:00\n', null, '- [ ] Send invoice\n'],
    ['clears from the middle of a line and leaves one space', '- [ ] Pay 📅 2026-12-15 09:00 today\n', null, '- [ ] Pay today\n'],
    ['clears every valid marker, so that an older one does not come back', '- [ ] A 📅 2026-01-01 B 📅 2026-12-15 09:00\n', null, '- [ ] A B\n'],
    ['changes only the selected marker, the last valid one', '- [ ] A 📅 2026-01-01 B 📅 2026-12-15\n', set('2026-12-16'), '- [ ] A 📅 2026-01-01 B 📅 2026-12-16\n'],
    ['leaves an invalid marker as text', '- [ ] A 📅 2026-02-31 B\n', set('2026-12-16'), '- [ ] A 📅 2026-02-31 B 📅 2026-12-16\n'],
    ['writes a to-do an agent wrote with `*` as a `-` to-do', '* [ ] Agent-written item\n', set('2026-12-15'), '- [ ] Agent-written item 📅 2026-12-15\n'],
  ])('%s', (_name, source, value, expected) => {
    const editor = mount(source);
    expect(writeDue(editor, item(editor, 0).line, value)).toBe(true);
    expect(saved(editor)).toBe(expected);
  });

  it('is undone with the editor\'s undo', () => {
    const editor = mount('- [ ] Send invoice\n');
    writeDue(editor, item(editor, 0).line, set('2026-12-15'));
    editor.commands.undo();
    expect(saved(editor)).toBe('- [ ] Send invoice\n');
  });

  it('writes nothing for a checklist item or a line that is not a to-do', () => {
    const editor = mount('+ [ ] Socks\n\nplain\n');
    expect(writeDue(editor, item(editor, 0).line, set('2026-12-15'))).toBe(false);
    expect(writeDue(editor, editor.state.doc.content.size - 2, set('2026-12-15'))).toBe(false);
    expect(saved(editor)).toBe('+ [ ] Socks\n\nplain\n');
  });

  it('reads the marker with the core rule: a time must be HH:MM and a marker must end at white space', () => {
    expect(dueMarkers('a 📅 2026-12-15 09:00 b')).toEqual([{ from: 2, to: 21, due: '2026-12-15', remindAt: '09:00' }]);
    expect(selectedMarker('a 📅 2026-12-15 9:00')).toMatchObject({ due: '2026-12-15', remindAt: null });
    expect(selectedMarker('a 📅 2026-12-15x')).toBeNull();
    expect(selectedMarker('📅 2026-12-15📅 2026-12-16')).toMatchObject({ due: '2026-12-16' });
    expect(dueMarkers('📅 2026-12-15📅 2026-12-16')).toHaveLength(1);
  });

  it('draws the date as a chip and hides the marker text, which stays in the page', () => {
    const editor = mount('- [ ] Pay rent 📅 2026-12-15 09:00 today\n');
    const dom = editor.view.dom;
    expect(chip(editor)!.textContent).toBe('Dec 1509:00');
    expect(chip(editor)!.querySelector('.due-time')!.textContent).toBe('09:00');
    expect(chip(editor)!.querySelector('.due-icon-bell')).not.toBeNull();
    expect(chip(editor)!.getAttribute('aria-label')).toBe('Due Dec 15 at 09:00');
    expect(dom.querySelector('.due-marker')!.textContent).toBe('📅 2026-12-15 09:00 ');
    expect(editor.state.doc.textContent).toBe('Pay rent 📅 2026-12-15 09:00 today');
    expect(saved(editor)).toBe('- [ ] Pay rent 📅 2026-12-15 09:00 today\n');
  });

  it('shows a marker another tool wrote as the same chip', () => {
    const editor = mount('- [ ] Call Meta 📅 2026-12-15 #work ^a1\n');
    expect(chip(editor)!.textContent).toBe('Dec 15');
  });

  it('labels the day as Today, Tomorrow or a date, with the year when it is not this year, and colours the late and the done', () => {
    expect(dueLabel('2026-12-11')).toEqual({ text: 'Today', overdue: false, today: true });
    expect(dueLabel('2026-12-12')).toEqual({ text: 'Tomorrow', overdue: false, today: false });
    expect(dueLabel('2027-01-05')).toEqual({ text: 'Jan 5, 2027', overdue: false, today: false });
    expect(dueLabel('2026-12-01')).toEqual({ text: 'Dec 1', overdue: true, today: false });
    const editor = mount('- [ ] A 📅 2026-12-01\n- [ ] B 📅 2026-12-11\n- [x] C 📅 2026-12-01\n- [ ] D 📅 2026-12-20\n');
    const classes = [...editor.view.dom.querySelectorAll('.due-chip')].map((chip) => chip.className.replace(/ ProseMirror-widget/, ''));
    expect(classes).toEqual(['due-chip is-late', 'due-chip is-today', 'due-chip is-done', 'due-chip']);
  });

  it('has a faint calendar button on a to-do without a date', () => {
    const editor = mount('- [ ] Send invoice\n');
    const button = chip(editor)!;
    expect(button.classList.contains('is-empty')).toBe(true);
    expect(button.getAttribute('aria-label')).toBe('Add a due date');
  });

  it('opens the picker from the chip with the place of the line', () => {
    const openDue = vi.fn();
    const editor = mount('- [ ] Send invoice\n', openDue);
    chip(editor)!.click();
    expect(openDue).toHaveBeenCalledOnce();
    expect(openDue.mock.calls[0]![0].pos).toBe(item(editor, 0).line + 'Send invoice'.length);
  });

  it('takes the whole marker with one Backspace or Delete beside it', () => {
    const editor = mount('- [ ] Pay 📅 2026-12-15 09:00\n');
    const end = item(editor, 0).line + 'Pay 📅 2026-12-15 09:00'.length;
    editor.commands.setTextSelection(end);
    expect(markerDeletion(editor, 'Backspace')).toBe(true);
    expect(saved(editor)).toBe('- [ ] Pay\n');
    const middle = mount('- [ ] Pay 📅 2026-12-15 now\n');
    middle.commands.setTextSelection(item(middle, 0).line + 'Pay'.length + 1);
    expect(markerDeletion(middle, 'Delete')).toBe(true);
    expect(saved(middle)).toBe('- [ ] Pay now\n');
    const plain = mount('- [ ] Pay now\n');
    plain.commands.setTextSelection(item(plain, 0).line + 3);
    expect(markerDeletion(plain, 'Backspace')).toBe(false);
  });
});

describe('a date in a checklist item', () => {
  beforeEach(() => vi.setSystemTime(new Date(2026, 11, 11, 10, 0)));

  it('is plain text: no chip, no hidden marker, no calendar button', () => {
    const editor = mount('+ [ ] Socks 📅 2026-12-15\n');
    expect(chip(editor)).toBeNull();
    expect(editor.view.dom.querySelector('.due-marker')).toBeNull();
    expect(editor.view.dom.querySelector('p')!.textContent).toBe('Socks 📅 2026-12-15');
  });

  it('is kept as that text when a dated to-do becomes a checklist item, and is a chip again when it is turned back', () => {
    const source = '- [ ] Pay 📅 2026-12-15 09:00\n';
    const editor = mount(source);
    expect(chip(editor)!.textContent).toBe('Dec 1509:00');
    turnListItem(editor, item(editor, 0).pos, { kind: 'checklist' });
    expect(saved(editor)).toBe('+ [ ] Pay 📅 2026-12-15 09:00\n');
    expect(chip(editor)).toBeNull();
    expect(editor.view.dom.querySelector('p')!.textContent).toBe('Pay 📅 2026-12-15 09:00');
    turnListItem(editor, item(editor, 0).pos, { kind: 'taskList' });
    expect(saved(editor)).toBe(source);
    expect(chip(editor)!.textContent).toBe('Dec 1509:00');
  });
});
