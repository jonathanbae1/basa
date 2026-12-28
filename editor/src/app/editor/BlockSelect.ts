import { Extension } from '@tiptap/core';
import type { Editor } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, Plugin, PluginKey, Selection, TextSelection } from '@tiptap/pm/state';
import type { EditorState } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { EditorView } from '@tiptap/pm/view';
import { typeAtEnd } from './ClickBelow';

export type BlockRange = { from: number; to: number };
type Picked = { range: BlockRange; decorations: DecorationSet };
const rangeKey = new PluginKey<Picked | null>('blockSelect');

export function selectedBlocks(state: EditorState): BlockRange | null {
  return rangeKey.getState(state)?.range ?? null;
}

export function selectBlockRange(view: EditorView, range: BlockRange | null): void {
  const { doc, tr } = view.state;
  const previous = selectedBlocks(view.state);
  if (previous?.from === range?.from && previous?.to === range?.to) return;
  if (range) {
    const { from, to } = range;
    const first = doc.nodeAt(from);
    if (first?.isAtom && from + first.nodeSize === to && NodeSelection.isSelectable(first)) {
      tr.setSelection(NodeSelection.create(doc, from));
    } else {
      const left = Selection.findFrom(doc.resolve(from), 1, true);
      const right = Selection.findFrom(doc.resolve(to), -1, true);
      if (left && right && left.from <= right.to) tr.setSelection(TextSelection.create(doc, left.from, right.to));
    }
  }
  view.dispatch(tr.setMeta(rangeKey, { range }));
}

export function clearBlockSelection(editor: Editor): void {
  selectBlockRange(editor.view, null);
}

type Band = { top: number; bottom: number; left: number; right: number; inLane: boolean };
type Hit = { node: PMNode; pos: number; rect: DOMRect };

function asRange(hits: Hit[]): BlockRange {
  const last = hits[hits.length - 1]!;
  return { from: hits[0]!.pos, to: last.pos + last.node.nodeSize };
}

function rangeIn(view: EditorView, parent: PMNode, start: number, band: Band): BlockRange | null {
  const hits: Hit[] = [];
  parent.forEach((node, offset) => {
    const pos = start + offset;
    const el = view.nodeDOM(pos);
    if (!(el instanceof HTMLElement)) return;
    const rect = el.getBoundingClientRect();
    if (rect.top >= band.bottom || rect.bottom <= band.top || !rect.height) return;
    if (band.inLane && (rect.left >= band.right || rect.right <= band.left)) return;
    hits.push({ node, pos, rect });
  });
  if (!hits.length) return null;
  if (hits.length > 1) return asRange(hits);
  const hit = hits[0]!;
  const { node, pos, rect } = hit;
  switch (node.type.name) {
    case 'bulletList':
    case 'orderedList':
    case 'taskList':
    case 'columns':
    case 'column':
      return rangeIn(view, node, pos + 1, band) ?? (node.type.name === 'column' ? asRange(hits) : null);
    case 'listItem':
    case 'taskItem': {
      const firstLine = view.nodeDOM(pos + 1);
      if (firstLine instanceof Element) {
        const line = firstLine.getBoundingClientRect();
        if (line.top < band.bottom && line.bottom > band.top) return asRange(hits);
      }
      return rangeIn(view, node, pos + 1, band) ?? asRange(hits);
    }
    case 'callout':
    case 'blockquote':
      return band.top <= rect.top && band.bottom >= rect.bottom
        ? asRange(hits)
        : rangeIn(view, node, pos + 1, band);
    default:
      return asRange(hits);
  }
}

function marginDrag(view: EditorView): () => void {
  const root = view.dom;
  const doc = root.ownerDocument;
  const host = root.closest<HTMLElement>('.page-scroll') ?? root.parentElement ?? root;
  const win = doc.defaultView!;
  let drag: { x: number; y: number; scroll: number; lastX: number; lastY: number } | null = null;
  let box: HTMLDivElement | null = null;
  let frame = 0;

  function draw(): void {
    if (!drag || !box) return;
    const anchorY = drag.y + drag.scroll - host.scrollTop;
    const top = Math.min(anchorY, drag.lastY);
    const bottom = Math.max(anchorY, drag.lastY);
    const left = Math.min(drag.x, drag.lastX);
    const right = Math.max(drag.x, drag.lastX);
    Object.assign(box.style, { top: `${top}px`, left: `${left}px`, width: `${right - left}px`, height: `${bottom - top}px` });
    const lane = root.getBoundingClientRect();
    selectBlockRange(view, rangeIn(view, view.state.doc, 0, { top, bottom, left, right, inLane: left < lane.right && right > lane.left }));
  }

  function scrollFrame(): void {
    frame = 0;
    if (!drag || !box) return;
    const rect = host.getBoundingClientRect();
    const direction = drag.lastY < rect.top + 36 ? -1 : drag.lastY > rect.bottom - 36 ? 1 : 0;
    if (direction) host.scrollTop += 12 * direction;
    draw();
    if (direction) frame = win.requestAnimationFrame(scrollFrame);
  }

  function move(event: MouseEvent): void {
    if (!drag) return;
    drag.lastX = event.clientX;
    drag.lastY = event.clientY;
    if (!box) {
      if (Math.hypot(drag.lastX - drag.x, drag.lastY - drag.y) < 4) return;
      box = doc.createElement('div');
      box.className = 'block-select-box';
      doc.body.append(box);
      view.focus();
    }
    event.preventDefault();
    draw();
    if (!frame) frame = win.requestAnimationFrame(scrollFrame);
  }

  function end(): void {
    drag = null;
    box?.remove();
    box = null;
    if (frame) win.cancelAnimationFrame(frame);
    frame = 0;
    doc.removeEventListener('mousemove', move);
    doc.removeEventListener('mouseup', end);
    host.removeEventListener('scroll', draw);
    win.removeEventListener('blur', end);
  }

  /** A press on the bare page under the title or under the text would take the focus, and typing with it. */
  function blankPress(event: MouseEvent, lane: DOMRect): void {
    const target = event.target as Element;
    // A database page has no text of its own to type in.
    if (target === root || !target.contains(root) || root.closest('.page-database')) return;
    if (event.clientY > lane.bottom) {
      event.preventDefault();
      typeAtEnd(view);
      return;
    }
    const title = host.querySelector('.page-title-heading');
    if (!title || event.clientY < title.getBoundingClientRect().bottom || event.clientY > lane.top) return;
    event.preventDefault();
    view.dispatch(view.state.tr.setSelection(Selection.atStart(view.state.doc)));
    view.focus();
  }

  function begin(event: MouseEvent): void {
    if (event.button !== 0 || event.defaultPrevented || !view.editable || drag) return;
    if (!(event.target instanceof Element) || event.target.closest('button, a, input, textarea, select, [role="button"]')) return;
    const lane = root.getBoundingClientRect();
    if (event.clientX >= lane.left && event.clientX <= lane.right) {
      selectBlockRange(view, null);
      blankPress(event, lane);
      return;
    }
    event.preventDefault();
    selectBlockRange(view, null);
    drag = { x: event.clientX, y: event.clientY, scroll: host.scrollTop, lastX: event.clientX, lastY: event.clientY };
    doc.addEventListener('mousemove', move);
    doc.addEventListener('mouseup', end);
    host.addEventListener('scroll', draw);
    win.addEventListener('blur', end);
  }

  host.addEventListener('mousedown', begin);
  return () => {
    host.removeEventListener('mousedown', begin);
    end();
  };
}

function paintRange(doc: PMNode, range: BlockRange): Picked {
  const nodes: Decoration[] = [];
  doc.nodesBetween(range.from, range.to, (node, start) => {
    const end = start + node.nodeSize;
    if (!node.isBlock || start < range.from || end > range.to) return;
    nodes.push(Decoration.node(start, end, { class: 'is-block-selected' }));
    return false;
  });
  return { range, decorations: DecorationSet.create(doc, nodes) };
}

export const BlockSelect = Extension.create({
  name: 'blockSelect',
  priority: 300,
  addProseMirrorPlugins() {
    return [new Plugin<Picked | null>({
      key: rangeKey,
      state: {
        init: () => null,
        apply(tr, previous) {
          const update = tr.getMeta(rangeKey) as { range: BlockRange | null } | undefined;
          if (update) return update.range ? paintRange(tr.doc, update.range) : null;
          return tr.docChanged || tr.selectionSet ? null : previous;
        },
      },
      view(view) {
        return { destroy: marginDrag(view) };
      },
      props: {
        decorations: (state) => rangeKey.getState(state)?.decorations,
        handleKeyDown(view, event) {
          const range = selectedBlocks(view.state);
          if (!range) return false;
          if (event.key === 'Escape') selectBlockRange(view, null);
          else if (view.editable && (event.key === 'Backspace' || event.key === 'Delete')) {
            view.dispatch(view.state.tr.deleteRange(range.from, range.to).scrollIntoView());
          } else return false;
          return true;
        },
      },
    })];
  },
});
