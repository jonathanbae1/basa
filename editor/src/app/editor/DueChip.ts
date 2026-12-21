// The date of a to-do as a chip at the end of its first line. The marker text (`📅 2026-12-15 09:00`, see dueMarker.ts)
// stays in the document exactly as written; this plugin hides it in the rendered page and draws the chip from it, so
// that the saved Markdown is the only record and a marker another tool wrote shows as the same chip. A checklist item has
// no chip. A to-do with no date has a faint calendar button that shows while the pointer or the caret is on the item.
import { Extension } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import type { EditorState } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { dateKey, parseDateKey } from '../../core/daily';
import { dateLocale, t } from '../i18n';
import { remapDecorations } from './changedSpan';
import { lineText, markerDeletion, markerSpan, selectedMarker } from './dueMarker';
import type { DueMarker } from './dueMarker';

export interface DueChipRequest {
  // a position inside the first paragraph of the to-do
  pos: number;
  // where the chip is, for the picker to open beside
  anchor: DOMRect;
}

export interface DueChipOptions {
  openDue: (request: DueChipRequest) => void;
}

export interface DueLabel {
  text: string;
  // before today, and today: both are drawn in the warning colour until the to-do is checked
  overdue: boolean;
  today: boolean;
}

// "Today", "Tomorrow", else the day as a short date, with the year when it is not this year: the labels the Tasks screen
// gives the same date. null for a key that is not a day.
export function dueLabel(due: string, now: Date = new Date()): DueLabel | null {
  const day = parseDateKey(due);
  if (!day) return null;
  const today = dateKey(now);
  const tomorrow = dateKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1));
  const text = due === today ? t('daily.today')
    : due === tomorrow ? t('daily.tomorrow')
      : day.toLocaleDateString(dateLocale(), {
        month: 'short', day: 'numeric', ...(day.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }),
      });
  return { text, overdue: due < today, today: due === today };
}

const SVG = 'http://www.w3.org/2000/svg';
// lucide's calendar and bell
const ICONS = {
  calendar: ['M8 2v4', 'M16 2v4', 'M3 10h18', 'M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z'],
  bell: ['M10.268 21a2 2 0 0 0 3.464 0', 'M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326'],
} as const;

function icon(doc: Document, name: keyof typeof ICONS): SVGElement {
  const svg = doc.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', `due-icon due-icon-${name}`);
  svg.setAttribute('aria-hidden', 'true');
  for (const d of ICONS[name]) {
    const path = doc.createElementNS(SVG, 'path');
    path.setAttribute('d', d);
    svg.append(path);
  }
  return svg;
}

function chipLabel(marker: DueMarker, shown: DueLabel): string {
  return marker.remindAt
    ? t('due.dueOnAt', { date: shown.text, time: marker.remindAt })
    : t('due.dueOn', { date: shown.text });
}

function chipDom(doc: Document, marker: DueMarker | null, checked: boolean, open: (button: HTMLElement) => void): HTMLElement {
  const button = doc.createElement('button');
  button.type = 'button';
  button.contentEditable = 'false';
  const shown = marker && dueLabel(marker.due);
  if (marker && shown) {
    button.className = 'due-chip';
    button.classList.toggle('is-done', checked);
    button.classList.toggle('is-late', shown.overdue && !checked);
    button.classList.toggle('is-today', shown.today && !checked);
    button.setAttribute('aria-label', chipLabel(marker, shown));
    const label = doc.createElement('span');
    label.textContent = shown.text;
    button.append(label);
    if (marker.remindAt) {
      const time = doc.createElement('span');
      time.className = 'due-time';
      time.textContent = marker.remindAt;
      button.append(time, icon(doc, 'bell'));
    }
  } else {
    button.className = 'due-chip is-empty';
    button.setAttribute('aria-label', t('due.add'));
    button.title = t('due.add');
    button.append(icon(doc, 'calendar'));
  }
  button.addEventListener('click', (event) => {
    event.preventDefault();
    open(button);
  });
  return button;
}

// the decorations of the to-dos that start between two positions; the whole document is 0 to its size
function dueDecorations(doc: PMNode, from: number, to: number, today: string, open: (pos: number, button: HTMLElement) => void): Decoration[] {
  const found: Decoration[] = [];
  doc.nodesBetween(from, to, (node, pos, parent) => {
    if (node.isTextblock) return false;
    if (node.type.name !== 'taskItem' || parent?.type.name !== 'taskList' || parent.attrs.checklist) return true;
    const paragraph = node.firstChild;
    if (paragraph?.type.name !== 'paragraph') return true;
    const start = pos + 2;
    const end = start + paragraph.content.size;
    const content = lineText(paragraph);
    const marker = selectedMarker(content);
    const checked = node.attrs.checked === true;
    const [markerFrom, markerTo] = marker ? markerSpan(content, marker) : [0, 0];
    if (marker) found.push(Decoration.inline(start + markerFrom, start + markerTo, { class: 'due-marker' }));
    found.push(Decoration.widget(end, (view, getPos) => chipDom(view.dom.ownerDocument, marker, checked, (button) => {
      const at = getPos();
      if (at !== undefined) open(at, button);
    }), {
      side: 1,
      key: `due:${marker ? `${marker.due} ${marker.remindAt ?? ''}` : '-'}:${checked}:${today}`,
      stopEvent: () => true,
      ignoreSelection: true,
    }));
    return true;
  });
  return found;
}

// the outermost to-do a position is in, which is the unit a change in it draws again (a to-do holds the to-dos under it)
function outermostTodo(doc: PMNode, pos: number): [number, number] | null {
  const $pos = doc.resolve(pos);
  for (let depth = 1; depth <= $pos.depth; depth++) {
    if ($pos.node(depth).type.name === 'taskItem') return [$pos.before(depth), $pos.after(depth)];
  }
  return null;
}

// the decorations and the day they were drawn for: a chip tells overdue from today, so a new day draws them all again
interface Chips {
  set: DecorationSet;
  today: string;
}

function decorate(doc: PMNode, open: (pos: number, button: HTMLElement) => void): Chips {
  const today = dateKey(new Date());
  return { set: DecorationSet.create(doc, dueDecorations(doc, 0, doc.content.size, today, open)), today };
}

// the to-do the selection is in, innermost first, so that its button can show while the caret is on it
function caretItem(state: EditorState): Decoration | null {
  const { $head } = state.selection;
  for (let depth = $head.depth; depth > 0; depth--) {
    if ($head.node(depth).type.name === 'taskItem') {
      return Decoration.node($head.before(depth), $head.after(depth), { class: 'has-caret' });
    }
  }
  return null;
}

export const DueChip = Extension.create<DueChipOptions>({
  name: 'dueChip',
  addOptions: () => ({ openDue: () => {} }),
  addKeyboardShortcuts() {
    const edit = (key: 'Backspace' | 'Delete') => () => this.editor.isEditable && !this.editor.view.composing && markerDeletion(this.editor, key);
    return { Backspace: edit('Backspace'), Delete: edit('Delete') };
  },
  addProseMirrorPlugins() {
    const { editor } = this;
    const key = new PluginKey<Chips>('dueChip');
    const open = (pos: number, button: HTMLElement) => {
      if (editor.isEditable) this.options.openDue({ pos, anchor: button.getBoundingClientRect() });
    };
    return [new Plugin({
      key,
      state: {
        init: (_config, state) => decorate(state.doc, open),
        apply: (tr, chips, old, state) => {
          if (!tr.docChanged) return chips;
          if (dateKey(new Date()) !== chips.today) return decorate(state.doc, open);
          const { today } = chips;
          return { today, set: remapDecorations(chips.set, tr, old.doc, state.doc, outermostTodo, (from, to) => dueDecorations(state.doc, from, to, today, open)) };
        },
      },
      props: {
        decorations(state) {
          const base = key.getState(state)!.set;
          const caret = caretItem(state);
          return caret ? base.add(state.doc, [caret]) : base;
        },
      },
    })];
  },
});
