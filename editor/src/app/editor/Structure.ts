import { Node } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { EditorView } from '@tiptap/pm/view';
import Suggestion from '@tiptap/suggestion';
import { dateLocale, t } from '../i18n';
import { renderSuggestion } from './SuggestionMenu';
import type { MenuItem } from './SuggestionMenu';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    columns: { setColumns: (count: number) => ReturnType };
  }
}

const blockId = { default: null, rendered: false };

function storedWidth(value: unknown): number | null {
  const width = typeof value === 'string' && value.trim() === value && /^\d+(?:\.\d+)?$/.test(value) ? Number(value) : value;
  return typeof width === 'number' && Number.isFinite(width) && width > 0 ? width : null;
}

export function resizeColumnWidths(left: number, right: number, delta: number, pairPixels: number): [number, number] {
  if (pairPixels <= 0) return [left, right];
  const sum = left + right;
  const share = Math.min(0.9 * sum, Math.max(0.1 * sum, left + delta / pairPixels * sum));
  return [share, sum - share];
}

function resizeHandle(view: EditorView): HTMLElement {
  const handle = view.dom.ownerDocument.createElement('span');
  handle.className = 'columns-resize-handle';
  handle.setAttribute('aria-label', 'Resize columns');
  handle.contentEditable = 'false';
  Object.assign(handle.style, {
    position: 'absolute', top: '0', bottom: '0', right: '-10px', width: '12px', zIndex: '1',
    cursor: 'col-resize', touchAction: 'none',
  });
  return handle;
}

function resizeDecorations(doc: PMNode): DecorationSet {
  const widgets: Decoration[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name !== 'columns') return;
    node.forEach((_, offset, index) => {
      if (index + 1 < node.childCount) widgets.push(Decoration.widget(pos + offset + 2, resizeHandle, { side: -1 }));
    });
  });
  return DecorationSet.create(doc, widgets);
}

function columnResize(view: EditorView) {
  const root = view.dom;
  const doc = root.ownerDocument;
  let drag: {
    id: number; x: number; revision: PMNode; leftPos: number; rightPos: number;
    left: HTMLElement; right: HTMLElement; leftShare: number; rightShare: number; pixels: number;
  } | null = null;

  function cancel(): void {
    if (!drag) return;
    for (const column of [drag.left, drag.right]) {
      if (!root.contains(column)) continue;
      const { parent } = view.state.doc.resolve(view.posAtDOM(column, 0));
      column.style.flexGrow = String(storedWidth(parent.attrs.width) ?? 1);
    }
    drag = null;
    doc.removeEventListener('pointermove', move);
    doc.removeEventListener('pointerup', up);
    doc.removeEventListener('pointercancel', abort);
  }

  function move(event: PointerEvent): void {
    if (!drag || drag.id !== event.pointerId) return;
    const [left, right] = resizeColumnWidths(drag.leftShare, drag.rightShare, event.clientX - drag.x, drag.pixels);
    drag.left.style.flexGrow = String(left);
    drag.right.style.flexGrow = String(right);
  }

  function up(event: PointerEvent): void {
    if (!drag || drag.id !== event.pointerId) return;
    const { x, leftPos, rightPos, leftShare, rightShare, revision, pixels } = drag;
    cancel();
    if (view.state.doc !== revision || event.clientX === x) return;
    const [left, right] = resizeColumnWidths(leftShare, rightShare, event.clientX - x, pixels);
    if (left === leftShare && right === rightShare) return;
    view.dispatch(view.state.tr.setNodeAttribute(leftPos, 'width', left).setNodeAttribute(rightPos, 'width', right));
  }

  function abort(event: PointerEvent): void {
    if (drag?.id === event.pointerId) cancel();
  }

  function down(event: PointerEvent): void {
    if (drag || !view.editable || event.button !== 0 || !(event.target instanceof HTMLElement)) return;
    if (!event.target.classList.contains('columns-resize-handle')) return;
    const left = event.target.parentElement;
    const right = left?.nextElementSibling;
    if (!left || !(right instanceof HTMLElement)) return;
    const pixels = left.getBoundingClientRect().width + right.getBoundingClientRect().width;
    if (pixels <= 0) return;
    const inside = view.state.doc.resolve(view.posAtDOM(left, 0));
    if (inside.parent.type.name !== 'column') return;
    const leftPos = inside.before();
    const rightPos = inside.after();
    const revision = view.state.doc;
    drag = { id: event.pointerId, x: event.clientX, revision, leftPos, rightPos, left, right, pixels,
      leftShare: storedWidth(inside.parent.attrs.width) ?? 1,
      rightShare: storedWidth(revision.nodeAt(rightPos)?.attrs.width) ?? 1 };
    event.preventDefault();
    doc.addEventListener('pointermove', move);
    doc.addEventListener('pointerup', up);
    doc.addEventListener('pointercancel', abort);
  }

  root.addEventListener('pointerdown', down);
  return {
    update() { if (drag && (view.state.doc !== drag.revision || !view.editable)) cancel(); },
    destroy() { cancel(); root.removeEventListener('pointerdown', down); },
  };
}

const resizeKey = new PluginKey<DecorationSet>('columnResize');

export const Columns = Node.create({
  name: 'columns',
  content: 'column{2,4}',
  group: 'block',
  defining: true,
  isolating: true,
  addAttributes: () => ({ blockId }),
  parseHTML: () => [{ tag: 'div[data-columns]' }],
  renderHTML: ({ node, HTMLAttributes }) => ['div', {
    ...HTMLAttributes, 'data-columns': '', class: 'columns', style: `--columns: ${node.childCount}; display: flex`,
  }, 0],
  addCommands() {
    return {
      setColumns: (count) => ({ tr, state, dispatch }) => {
        const { paragraph, columns, column } = state.schema.nodes;
        const width = Math.max(2, Math.min(4, Math.floor(count)));
        if (!dispatch) return true;
        const layout = columns!.create(null, Array.from({ length: width }, () => column!.create(null, paragraph!.create())));
        const from = tr.selection.from;
        const step = tr.steps.length;
        tr.replaceSelectionWith(layout, false);
        if (tr.steps.length === step) return false;
        const mapping = tr.mapping.slice(step);
        const start = mapping.map(from, -1);
        const end = mapping.map(from, 1);
        let caret: number | null = null;
        tr.doc.nodesBetween(start, end, (node, pos) => {
          if (node === layout) { caret = pos + 3; return false; }
        });
        if (caret !== null) tr.setSelection(TextSelection.create(tr.doc, caret));
        return true;
      },
    };
  },
  addProseMirrorPlugins() {
    return [new Plugin<DecorationSet>({
      key: resizeKey,
      state: {
        init: (_, state) => resizeDecorations(state.doc),
        apply: (tr, previous) => tr.docChanged ? resizeDecorations(tr.doc) : previous,
      },
      props: { decorations: (state) => resizeKey.getState(state) },
      view: columnResize,
    })];
  },
});

export const Column = Node.create({
  name: 'column',
  content: 'block+',
  isolating: true,
  addAttributes: () => ({
    blockId,
    width: {
      default: null,
      rendered: false,
      parseHTML: (element: HTMLElement) => storedWidth(element.getAttribute('data-width')),
    },
  }),
  parseHTML: () => [{ tag: 'div[data-column]' }],
  renderHTML({ node, HTMLAttributes }) {
    const width = storedWidth(node.attrs.width);
    return ['div', {
      ...HTMLAttributes,
      ...(width === null ? {} : { 'data-width': width }),
      style: `min-width: 0; flex-grow: ${width ?? 1}; flex-shrink: 1; flex-basis: 0px`,
      'data-column': '', class: 'column',
    }, 0];
  },
});

type Heading = { pos: number; size: number; level: number; title: string };
const outlines = new WeakMap<PMNode, Heading[]>();
let outlineId = 0;

function headings(doc: PMNode): Heading[] {
  const prior = outlines.get(doc);
  if (prior) return prior;
  const current: Heading[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name !== 'heading') return;
    current.push({ pos, size: node.nodeSize, level: node.attrs.level as number, title: node.textContent });
    return false;
  });
  outlines.set(doc, current);
  return current;
}

export const TableOfContents = Node.create<object, { prefix: string }>({
  name: 'tableOfContents',
  group: 'block',
  atom: true,
  draggable: true,
  addStorage: () => ({ prefix: `heading-${++outlineId}-` }),
  addAttributes: () => ({ blockId }),
  parseHTML: () => [{ tag: 'nav[data-toc]' }],
  renderHTML: ({ HTMLAttributes }) => ['nav', { ...HTMLAttributes, 'data-toc': '', class: 'toc' }],
  addProseMirrorPlugins() {
    const { prefix } = this.storage;
    return [new Plugin({ props: {
      decorations(state) {
        return DecorationSet.create(state.doc, headings(state.doc).map(({ pos, size }, index) =>
          Decoration.node(pos, pos + size, { id: `${prefix}${index}` })));
      },
    } })];
  },
  addNodeView() {
    const { prefix } = this.storage;
    return ({ editor, view }) => {
      const document = view.dom.ownerDocument;
      const nav = document.createElement('nav');
      nav.className = 'toc';
      nav.contentEditable = 'false';
      nav.setAttribute('aria-label', t('slash.items.toc.title'));
      const render = () => {
        const entries = headings(view.state.doc);
        if (!entries.length) {
          const empty = document.createElement('p');
          empty.className = 'toc-empty';
          empty.textContent = t('editor.tocEmpty');
          nav.replaceChildren(empty);
          return;
        }
        nav.replaceChildren(...entries.map(({ title, level }, index) => {
          const anchor = document.createElement('a');
          anchor.href = `#${prefix}${index}`;
          anchor.className = `toc-item toc-${Math.min(3, level)}`;
          anchor.textContent = title;
          return anchor;
        }));
      };
      const click = (event: MouseEvent) => {
        if (!(event.target instanceof HTMLAnchorElement)) return;
        event.preventDefault();
        const heading = editor.view.dom.querySelector(event.target.hash);
        heading?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      };
      render();
      nav.addEventListener('click', click);
      const onTransaction = ({ transaction }: { transaction: { docChanged: boolean } }) => {
        if (transaction.docChanged) render();
      };
      editor.on('transaction', onTransaction);
      return { dom: nav, stopEvent: (event) => event.type === 'click', destroy() { editor.off('transaction', onTransaction); } };
    };
  },
});

const isoPattern = /^(\d{4})-(\d{2})-(\d{2})$/;
const shortDatePattern = /^(\d{1,2})[/-](\d{1,2})$/;

function isoDate(date: Date): string {
  const pad = (n: number, size: number) => String(n).padStart(size, '0');
  return `${pad(date.getFullYear(), 4)}-${pad(date.getMonth() + 1, 2)}-${pad(date.getDate(), 2)}`;
}

function dateFromISO(raw: string): Date | null {
  const parts = isoPattern.exec(raw);
  if (!parts) return null;
  const date = new Date(0);
  date.setFullYear(Number(parts[1]), Number(parts[2]) - 1, Number(parts[3]));
  date.setHours(0, 0, 0, 0);
  return date;
}

function dayOffset(date: Date, days: number): Date {
  const next = new Date(date);
  next.setHours(0, 0, 0, 0);
  next.setDate(next.getDate() + days);
  return next;
}

export function dateSuggestions(query: string, today = new Date()): Date[] {
  const term = query.trim().toLocaleLowerCase(dateLocale());
  const exact = dateFromISO(term);
  if (exact) return [exact];
  const short = shortDatePattern.exec(term);
  if (short) return [new Date(today.getFullYear(), Number(short[1]) - 1, Number(short[2]))];
  const relative = [dayOffset(today, 0), dayOffset(today, 1), dayOffset(today, -1), dayOffset(today, 7)];
  if (!term) return relative;
  const labels = [t('daily.today'), t('daily.tomorrow'), t('daily.yesterday'), t('due.nextWeek')];
  const dates = relative.filter((_, i) => labels[i]!.toLocaleLowerCase(dateLocale()).startsWith(term)
    || (i === 3 && 'week'.startsWith(term)));
  for (let i = 1; i <= 7; i++) {
    const day = dayOffset(today, i);
    const weekday = day.toLocaleDateString(dateLocale(), { weekday: 'long' }).toLocaleLowerCase(dateLocale());
    if (weekday.startsWith(term) && !dates.some((candidate) => candidate.getTime() === day.getTime())) dates.push(day);
  }
  return dates;
}

function dateLabel(date: Date, now: Date): string {
  const key = date.getTime();
  if (key === dayOffset(now, 0).getTime()) return t('daily.today');
  if (key === dayOffset(now, 1).getTime()) return t('daily.tomorrow');
  if (key === dayOffset(now, -1).getTime()) return t('daily.yesterday');
  const inWeek = key > now.getTime() && key < dayOffset(now, 7).getTime();
  return date.toLocaleDateString(dateLocale(), {
    month: 'short', day: 'numeric',
    ...(inWeek ? { weekday: 'long' } : {}),
    ...(date.getFullYear() !== now.getFullYear() ? { year: 'numeric' } : {}),
  });
}

type DateOptions = {
  openDate: (date: Date) => void;
  dateMenu?: (date: Date, anchor: HTMLElement) => void;
  findPages: (query: string) => { id: string; title: string; path: string }[];
};

function dateText(raw: string | null): string {
  const date = raw && dateFromISO(raw);
  return date ? dateLabel(date, new Date()) : String(raw);
}

export const DateMention = Node.create<DateOptions>({
  name: 'dateMention',
  group: 'inline',
  inline: true,
  atom: true,
  addOptions: () => ({ openDate: () => {}, findPages: () => [] }),
  addAttributes: () => ({ date: { default: null, parseHTML: (el: HTMLElement) => el.getAttribute('datetime') } }),
  parseHTML: () => [{ tag: 'time[datetime]' }],
  renderHTML({ HTMLAttributes, node }) {
    return ['time', { ...HTMLAttributes, datetime: node.attrs.date, class: 'date-mention' }, dateText(node.attrs.date)];
  },
  renderText: ({ node }) => dateText(node.attrs.date),
  addNodeView() {
    const { dateMenu, openDate } = this.options;
    return ({ view, node }) => {
      const button = view.dom.ownerDocument.createElement('button');
      const raw = (node.attrs.date ?? '') as string;
      const date = dateFromISO(raw);
      const now = new Date();
      button.type = 'button';
      button.contentEditable = 'false';
      button.className = 'date-mention';
      button.textContent = `@${date ? dateLabel(date, now) : raw}`;
      button.title = t('editor.openNoteFor', { date: date ? date.toLocaleDateString(dateLocale(), {
        weekday: 'long', month: 'long', day: 'numeric', year: 'numeric',
      }) : raw });
      if (date) {
        button.classList.toggle('is-today', +date === +dayOffset(now, 0));
        button.classList.toggle('is-past', date < dayOffset(now, 0));
      }
      button.addEventListener('click', () => {
        if (!date) return;
        if (dateMenu) dateMenu(date, button);
        else openDate(date);
      });
      return { dom: button, stopEvent: (event) => event.type === 'click' };
    };
  },
  addProseMirrorPlugins() {
    return [Suggestion<MenuItem, MenuItem>({
      editor: this.editor,
      pluginKey: new PluginKey('dateMention'),
      char: '@',
      allowSpaces: true,
      allow: ({ editor }) => editor.isEditable,
      items: ({ query }) => {
        const today = new Date();
        const dates = dateSuggestions(query, today).map((date) =>
          ({ id: `date:${isoDate(date)}`, title: dateLabel(date, today) }));
        const pages = this.options.findPages(query).map(({ id, title, path }) =>
          ({ id: `page:${id}`, title, description: path }));
        return [...dates, ...pages];
      },
      command: ({ editor, range, props }) => {
        const value = props.id.slice(5);
        const atom = props.id.startsWith('date:') ? { type: 'dateMention', attrs: { date: value } }
          : { type: 'pageLink', attrs: { id: value, label: props.title } };
        editor.chain().focus().insertContentAt(range, [atom, { type: 'text', text: ' ' }]).run();
      },
      render: renderSuggestion(() => t('editor.mentionDateOrPage'), () => t('editor.nothingMatches'), () => t('editor.suggestion.actionLink')),
    })];
  },
});
