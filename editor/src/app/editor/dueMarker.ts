// The due date of a to-do is written in the line itself, as a marker: `📅 2026-12-15`, or `📅 2026-12-15 09:00` with a
// reminder time (FORMAT TASK-1 to TASK-4). The editor keeps the marker as ordinary text; this module finds it in a
// paragraph and writes the changes a date chip makes. Whether a marker is valid is decided by the core's `splitDue`, the
// rule that task reads use, never by a second copy of it here.
import type { Node as PMNode } from '@tiptap/pm/model';
import type { Editor } from '@tiptap/core';
import { quickDue, splitDue } from '../../core/taskDue';

const SIGN = '📅';

export interface DueMarker {
  // offsets in the paragraph's text, `to` exclusive
  from: number;
  to: number;
  due: string;
  remindAt: string | null;
}

export interface DueValue {
  // YYYY-MM-DD
  due: string;
  // HH:MM, local time
  remindAt: string | null;
}

// Unlike task capture, the picker must not discard any leftover title text.
export function quickMarker(input: string, today: string): DueValue | null {
  const parsed = quickDue(input, today);
  return parsed?.text === '' ? parsed : null;
}

// The paragraph as `splitDue` reads it, one character for each unit of its size so that an offset in the text is an offset
// in the paragraph: a line break is a line break, any other inline node a character that is not white space.
export function lineText(paragraph: PMNode): string {
  return paragraph.textBetween(0, paragraph.content.size, '', (leaf) => (leaf.type.name === 'hardBreak' ? '\n' : '\ufffc'));
}

const isBlank = (char: string | undefined) => char === ' ' || char === '\t';

// where the marker that starts at `from` ends, given the date and time the core read from it
function markerEnd(text: string, from: number, remindAt: string | null): number {
  let at = from + SIGN.length;
  if (text[at] === '\ufe0f') at++;
  while (isBlank(text[at])) at++;
  at += 'YYYY-MM-DD'.length;
  if (remindAt) {
    while (isBlank(text[at])) at++;
    at += 'HH:MM'.length;
  }
  return at;
}

// Every valid marker of the text, left to right. A sign is tried on its own stretch of text, up to the next sign; a
// character that cannot be white space stands in for that sign, so that a date written right against it stays invalid.
export function dueMarkers(text: string): DueMarker[] {
  const signs: number[] = [];
  for (let at = text.indexOf(SIGN); at >= 0; at = text.indexOf(SIGN, at + SIGN.length)) signs.push(at);
  const markers: DueMarker[] = [];
  signs.forEach((from, index) => {
    const next = signs[index + 1];
    const stretch = next === undefined ? text.slice(from) : `${text.slice(from, next)}x`;
    const { due, remindAt } = splitDue(stretch);
    if (due) markers.push({ from, to: markerEnd(text, from, remindAt), due, remindAt });
  });
  return markers;
}

// the marker that gives the to-do its date: the last valid one (TASK-2)
export function selectedMarker(text: string): DueMarker | null {
  return text.includes(SIGN) ? dueMarkers(text).at(-1) ?? null : null;
}

// The to-do line at a position inside a to-do's first paragraph: the paragraph, where its text starts and the item.
export interface TaskLine { paragraph: PMNode; start: number; item: PMNode; itemPos: number }

export function taskLine(doc: PMNode, pos: number): TaskLine | null {
  if (pos < 0 || pos > doc.content.size) return null;
  const $pos = doc.resolve(pos);
  const depth = $pos.depth;
  if (depth < 2 || $pos.parent.type.name !== 'paragraph') return null;
  const item = $pos.node(depth - 1);
  const list = $pos.node(depth - 2);
  if (item.type.name !== 'taskItem' || list.type.name !== 'taskList' || list.attrs.checklist || item.firstChild !== $pos.parent) return null;
  return { paragraph: $pos.parent, start: $pos.start(), item, itemPos: $pos.before(depth - 1) };
}

const markerText = (value: DueValue) => `${SIGN} ${value.due}${value.remindAt ? ` ${value.remindAt}` : ''}`;

// The stretch a removed marker takes with it, so that the words around it are left one space apart: the blanks before a
// marker that ends the line, otherwise the blanks after it. The chip hides the same stretch.
export function markerSpan(content: string, marker: DueMarker): [number, number] {
  let { from, to } = marker;
  while (isBlank(content[to])) to++;
  if (to === content.length) while (from > 0 && isBlank(content[from - 1])) from--;
  return [from, to];
}

// Writes the date and time of the to-do whose first paragraph holds `pos`, or clears them with null, as one transaction.
// A date replaces the selected marker where it stands; with none it is appended to the line, so that it stays before a
// trailing block id, which is not part of the text. Clearing removes every valid marker, so that an older one does not
// come back. false when `pos` is not in the first paragraph of a to-do, or when nothing would change.
export function writeDue(editor: Editor, pos: number, value: DueValue | null): boolean {
  const { state } = editor;
  const line = taskLine(state.doc, pos);
  if (!line) return false;
  const { paragraph, start } = line;
  let content = lineText(paragraph);
  const tr = state.tr;
  if (value === null) {
    // the last marker first; taking one away can make an earlier one valid, so the line is read again each time
    for (let marker = selectedMarker(content); marker; marker = selectedMarker(content)) {
      const [from, to] = markerSpan(content, marker);
      tr.delete(start + from, start + to);
      content = content.slice(0, from) + content.slice(to);
    }
    if (!tr.docChanged) return false;
  } else {
    const selected = selectedMarker(content);
    if (selected) {
      if (content.slice(selected.from, selected.to) === markerText(value)) return false;
      const marks = state.doc.resolve(start + selected.from + 1).marks();
      tr.replaceWith(start + selected.from, start + selected.to, state.schema.text(markerText(value), marks));
    } else {
      const gap = content === '' || /\s$/.test(content) ? '' : ' ';
      tr.insert(start + content.length, state.schema.text(gap + markerText(value)));
    }
  }
  editor.view.dispatch(tr);
  return true;
}

// A Backspace or Delete beside a marker the chip hides takes the whole marker, as the chip is one thing to the person
// typing: Backspace right after it, Delete right before it. false when the key is not beside one.
export function markerDeletion(editor: Editor, key: 'Backspace' | 'Delete'): boolean {
  const { state } = editor;
  const { selection } = state;
  if (!selection.empty) return false;
  const line = taskLine(state.doc, selection.from);
  if (!line) return false;
  const content = lineText(line.paragraph);
  const marker = selectedMarker(content);
  if (!marker) return false;
  const [from, to] = markerSpan(content, marker);
  const caret = selection.from - line.start;
  if (key === 'Backspace' ? !(caret > from && caret <= to) : !(caret >= from && caret < to)) return false;
  editor.view.dispatch(state.tr.delete(line.start + from, line.start + to));
  return true;
}
