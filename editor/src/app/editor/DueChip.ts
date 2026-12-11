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

function decorate(doc: PMNode, open: (pos: number, button: HTMLElement) => void): DecorationSet {
  const found: Decoration[] = [];
  doc.descendants((node, pos, parent) => {
    if (node.isTextblock) return false;
    if (node.type.name !== 'taskItem' || parent?.type.name !== 'taskList' || parent.attrs.checklist) return true;
    const paragraph = node.firstChild;
    if (paragraph?.type.name !== 'paragraph') return true;
    const start = pos + 2;
    const end = start + paragraph.content.size;
    const content = lineText(paragraph);
    const marker = selectedMarker(content);
    const checked = node.attrs.checked === true;
    const [from, to] = marker ? markerSpan(content, marker) : [0, 0];
    if (marker) found.push(Decoration.inline(start + from, start + to, { class: 'due-marker' }));
    const today = dateKey(new Date());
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
  return DecorationSet.create(doc, found);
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
    const key = new PluginKey<DecorationSet>('dueChip');
    const open = (pos: number, button: HTMLElement) => {
      if (editor.isEditable) this.options.openDue({ pos, anchor: button.getBoundingClientRect() });
    };
    return [new Plugin({
      key,
      state: {
        init: (_config, state) => decorate(state.doc, open),
        apply: (tr, set, _old, state) => (tr.docChanged ? decorate(state.doc, open) : set),
      },
      props: {
        decorations(state) {
          const base = key.getState(state)!;
          const caret = caretItem(state);
          return caret ? base.add(state.doc, [caret]) : base;
        },
      },
    })];
  },
});
