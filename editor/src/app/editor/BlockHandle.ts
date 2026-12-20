import { Extension } from '@tiptap/core';
import { Fragment } from '@tiptap/pm/model';
import type { Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, Plugin, PluginKey, Selection, TextSelection } from '@tiptap/pm/state';
import type { EditorState, Transaction } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { EditorView } from '@tiptap/pm/view';
import { getHost } from '../../host/EditorHost';
import { BridgeHost } from '../../host/bridgeHost';
import { attachBlockTouch } from '../../touch/blockTouch';
import { nativeFormatBar } from '../../touch/keyboardBar';
import { t } from '../i18n';
import { selectedBlocks } from './BlockSelect';

// `before` is the selection the page had when the menu was asked for, before the block was picked
export type BlockMenuRequest = { pos: number; rect: DOMRect; before: Selection };
type Movable = { start: number; node: PMNode; parent: PMNode; index: number };
type Target = { pos: number; element: HTMLElement };

function preservesRange(view: EditorView, pos: number): boolean {
  const range = selectedBlocks(view.state);
  return !!range && pos >= range.from && pos < range.to;
}

function pickNode(view: EditorView, pos: number): void {
  if (!preservesRange(view, pos)) view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)));
}

export function blockMenuAt(view: EditorView, event: MouseEvent): BlockMenuRequest | null {
  if (!view.editable || event.defaultPrevented || !(event.target instanceof Element)) return null;
  const target = event.target;
  if (target.closest('a[href], button, input, select, textarea, [role="button"], .table-grip, .columns-resize-handle')) return null;
  let block: Element | null = target;
  while (block && block.parentElement !== view.dom) block = block.parentElement;
  if (!block) return null;
  let pos: number | null = null;
  view.state.doc.forEach((_, start) => {
    if (view.nodeDOM(start) === block) pos = start;
  });
  if (pos === null) return null;

  const selection = view.state.selection;
  if (!preservesRange(view, pos) && selection instanceof TextSelection && !selection.empty) {
    const point = view.posAtCoords({ left: event.clientX, top: event.clientY });
    if (point && point.pos >= selection.from && point.pos < selection.to) return null;
  }
  const before = view.state.selection;
  pickNode(view, pos);
  return { pos, rect: new DOMRect(event.clientX, event.clientY, 0, 0), before };
}

export function movableBlock(state: EditorState): Movable | null {
  const { selection } = state;
  if (selection instanceof NodeSelection && selection.node.isBlock) {
    return { start: selection.from, node: selection.node, parent: selection.$from.parent, index: selection.$from.index() };
  }
  const $head = selection.$from;
  for (let depth = $head.depth; depth > 0; depth--) {
    const node = $head.node(depth);
    if (depth === 1 || node.type.name === 'listItem' || node.type.name === 'taskItem') {
      return { start: $head.before(depth), node, parent: $head.node(depth - 1), index: $head.index(depth - 1) };
    }
  }
  return null;
}

export function moveBlock(state: EditorState, dispatch: ((tr: Transaction) => void) | undefined, direction: -1 | 1): boolean {
  const active = movableBlock(state);
  if (!active) return false;
  const { start, node, parent, index } = active;
  const sibling = parent.maybeChild(index + direction);
  if (!sibling) return false;
  const left = direction < 0 ? start - sibling.nodeSize : start;
  const destination = start + direction * sibling.nodeSize;
  const first = direction < 0 ? node : sibling;
  const second = direction < 0 ? sibling : node;
  const pair = Fragment.fromArray([first, second]);
  const firstIndex = Math.min(index, index + direction);
  if (!parent.canReplace(firstIndex, firstIndex + 2, pair)) return false;
  if (!dispatch) return true;
  const tr = state.tr.replaceWith(left, left + pair.size, pair);
  const sel = state.selection;
  if (sel instanceof NodeSelection) tr.setSelection(NodeSelection.create(tr.doc, destination));
  else if (sel instanceof TextSelection && sel.from > start && sel.to < start + node.nodeSize) {
    const offset = destination - start;
    tr.setSelection(TextSelection.create(tr.doc, sel.anchor + offset, sel.head + offset));
  } else tr.setSelection(Selection.near(tr.doc.resolve(destination + 1)));
  dispatch(tr.scrollIntoView());
  return true;
}

function locate(view: EditorView, y: number, x: number | undefined): Target | null {
  // The items of a list have a few pixels between them. A pointer there belongs to the nearer item, as if it were on
  // that item's edge, and not to the list, whose handle would stand at its first line.
  function inList(list: PMNode, start: number, at: number): Target | null {
    const direct = search(list, start, at);
    if (direct) return direct;
    let edge: number | null = null;
    let distance = Infinity;
    list.forEach((_item, offset) => {
      const element = view.nodeDOM(start + offset);
      if (!(element instanceof HTMLElement)) return;
      const rect = element.getBoundingClientRect();
      const away = at < rect.top ? rect.top - at : at >= rect.bottom ? at - rect.bottom + 1 : 0;
      if (away >= distance || rect.bottom <= rect.top) return;
      distance = away;
      edge = Math.min(Math.max(at, rect.top), rect.bottom - 1);
    });
    return edge === null ? null : search(list, start, edge);
  }
  function search(parent: PMNode, start: number, at: number): Target | null {
    let hit: Target | null = null;
    parent.forEach((node, offset) => {
      if (hit) return;
      const pos = start + offset;
      const element = view.nodeDOM(pos);
      if (!(element instanceof HTMLElement)) return;
      const rect = element.getBoundingClientRect();
      if (at < rect.top || at >= rect.bottom) return;
      if (parent.type.name === 'columns' && x !== undefined && (x < rect.left || x >= rect.right)) return;
      const name = node.type.name;
      if (name === 'bulletList' || name === 'orderedList' || name === 'taskList') {
        hit = inList(node, pos + 1, at) ?? { pos, element };
      } else if (name === 'columns' || name === 'column') {
        hit = search(node, pos + 1, at) ?? { pos, element };
      } else if (name === 'listItem' || name === 'taskItem') {
        node.forEach((child, inner) => {
          if (hit || !['bulletList', 'orderedList', 'taskList'].includes(child.type.name)) return;
          const nested = view.nodeDOM(pos + 1 + inner);
          if (!(nested instanceof HTMLElement)) return;
          const box = nested.getBoundingClientRect();
          // the item's own space below a nested list that ends it belongs to that list's last item
          const last = inner + child.nodeSize === node.content.size;
          if (at >= box.top && (at < box.bottom || last)) hit = inList(child, pos + inner + 2, Math.min(at, box.bottom - 1));
        });
        hit ??= { pos, element };
      } else hit = { pos, element };
    });
    return hit;
  }
  return search(view.state.doc, 0, y);
}

function linkedPage(node: PMNode): string | null {
  if (!node.isTextblock) return null;
  let id: string | null = null;
  for (let i = 0; i < node.childCount; i++) {
    const child = node.child(i);
    if (child.isText && !child.text?.trim()) continue;
    if (child.type.name !== 'pageLink' || id || typeof child.attrs.id !== 'string' || !child.attrs.id) return null;
    id = child.attrs.id;
  }
  return id;
}

function gripIcon(doc: Document): SVGSVGElement {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = doc.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('width', '16');
  svg.setAttribute('height', '16');
  svg.setAttribute('aria-hidden', 'true');
  for (const x of [5, 11]) for (const y of [3, 8, 13]) {
    const dot = doc.createElementNS(ns, 'circle');
    dot.setAttribute('cx', String(x));
    dot.setAttribute('cy', String(y));
    dot.setAttribute('r', '1.2');
    dot.setAttribute('fill', 'currentColor');
    svg.append(dot);
  }
  return svg;
}

export const BlockHandle = Extension.create<{ onMenu: (request: BlockMenuRequest) => void }>({
  name: 'blockHandle',
  addOptions: () => ({ onMenu: () => {} }),
  addKeyboardShortcuts() {
    const move = (direction: -1 | 1) => () => {
      const { view, isEditable } = this.editor;
      return isEditable && moveBlock(view.state, view.dispatch, direction);
    };
    return { 'Alt-Shift-ArrowUp': move(-1), 'Alt-Shift-ArrowDown': move(1) };
  },
  addProseMirrorPlugins() {
    const onMenu = this.options.onMenu;
    // A view decoration keeps pickup outside the editable document and its mutation observer.
    const pickup = new PluginKey<DecorationSet>('blockPickup');
    return [new Plugin<DecorationSet>({
      key: pickup,
      state: {
        init: () => DecorationSet.empty,
        apply(tr, previous) {
          if (tr.docChanged) return DecorationSet.empty;
          const pos = tr.getMeta(pickup) as number | null | undefined;
          if (pos === undefined) return previous;
          if (pos === null) return DecorationSet.empty;
          const node = tr.doc.nodeAt(pos)!;
          return DecorationSet.create(tr.doc, [Decoration.node(pos, pos + node.nodeSize, { class: 'is-touch-source' })]);
        },
      },
      props: { decorations: state => pickup.getState(state) },
      view(view) {
      const root = view.dom;
      const host = root.parentElement ?? root;
      const doc = root.ownerDocument;
      const win = doc.defaultView!;
      const handle = doc.createElement('button');
      handle.type = 'button';
      handle.className = 'block-handle';
      handle.tabIndex = -1;
      handle.setAttribute('aria-label', t('editor.dragToMoveAria'));
      handle.append(gripIcon(doc));
      handle.draggable = true;
      host.append(handle);
      let target: Target | null = null;
      let touchPage: string | null = null;
      let destroying = false;
      let pageDragHost: BridgeHost | null = null;
      const hide = () => {
        target = null;
        handle.classList.remove('is-visible');
      };
      const position = (next: Target | null) => {
        target = next;
        if (!target) return hide();
        const { element } = target;
        handle.classList.toggle('is-list-item', element.matches('li'));
        handle.classList.toggle('is-inline-database', element.parentElement === root && element.matches('p:has(> .page-embed.is-live .inline-database)'));
        const row = element.matches('li') ? element.querySelector('p') ?? element : element;
        const box = element.getBoundingClientRect();
        const rowBox = row.getBoundingClientRect();
        const lineHeight = Number.parseFloat(win.getComputedStyle(row).lineHeight) || 24;
        const indent = Math.max(0, box.left - root.getBoundingClientRect().left);
        handle.style.top = `${rowBox.top - host.getBoundingClientRect().top + Math.min(rowBox.height || lineHeight, lineHeight) / 2 - 11}px`;
        handle.style.transform = indent ? `translateX(${indent}px)` : '';
        handle.classList.add('is-visible');
      };
      const place = (y: number, x?: number) => {
        if (view.editable && !handle.classList.contains('is-dragging')) position(locate(view, y, x));
      };
      const hover = (event: MouseEvent) => {
        if (handle.contains(event.target as Node) || !win.matchMedia('(hover: hover)').matches) return;
        place(event.clientY, event.clientX);
      };
      const click = (event: MouseEvent) => {
        if (!target || !view.editable || view.composing) return;
        event.preventDefault();
        const before = view.state.selection;
        pickNode(view, target.pos);
        onMenu({ pos: target.pos, rect: handle.getBoundingClientRect(), before });
      };
      const dragStart = (event: DragEvent) => {
        if (!target || !event.dataTransfer || !view.editable) return;
        const { pos, element } = target;
        const selection = NodeSelection.create(view.state.doc, pos);
        view.dispatch(view.state.tr.setSelection(selection));
        const clipboard = view.serializeForClipboard(selection.content());
        event.dataTransfer.clearData();
        event.dataTransfer.setData('text/html', clipboard.dom.innerHTML);
        event.dataTransfer.setData('text/plain', clipboard.text);
        event.dataTransfer.effectAllowed = 'copyMove';
        event.dataTransfer.setDragImage(element, 0, 0);
        view.dragging = { slice: clipboard.slice, move: true };
        const pageId = linkedPage(selection.node);
        if (pageId) {
          const editorHost = getHost();
          if (editorHost instanceof BridgeHost) {
            pageDragHost = editorHost;
            pageDragHost.ctx.transport.post({ type: 'pageDrag', pageId });
          }
        }
        if (event.target === handle) view.focus();
      };
      const dragEnd = () => {
        pageDragHost?.ctx.transport.post({ type: 'pageDrag', pageId: null });
        pageDragHost = null;
      };
      const keepFocus = (event: MouseEvent) => {
        if (event.button === 0 && !win.matchMedia('(hover: hover)').matches) event.preventDefault();
      };
      const touch = attachBlockTouch({
        view, host, handle, current: () => target, place,
        onDrag(phase, from) {
          if (phase === 'lift') view.dispatch(view.state.tr.setMeta(pickup, from));
          if (phase === 'cancel' && !destroying && pickup.getState(view.state) !== DecorationSet.empty) {
            view.dispatch(view.state.tr.setMeta(pickup, null));
          }
          if (phase === 'drop') hide();
          if (!nativeFormatBar()) return;
          const editorHost = getHost();
          if (!(editorHost instanceof BridgeHost)) return;
          if (phase === 'lift') touchPage = editorHost.currentPageId();
          if (touchPage) editorHost.ctx.transport.post({ type: 'blockDrag', pageId: touchPage, phase });
          if (phase !== 'lift') touchPage = null;
        },
      });
      host.addEventListener('mousemove', hover);
      host.addEventListener('mouseleave', hide);
      handle.addEventListener('mousedown', keepFocus);
      handle.addEventListener('click', click);
      handle.addEventListener('dragstart', dragStart);
      handle.addEventListener('dragend', dragEnd);
      return {
        update(next, previous) {
          touch.update();
          if (!next.editable) return hide();
          if (!target) return;
          // Return, list indentation and hardware arrow keys can move the caret without a new tap.
          const selection = next.state.selection;
          if (nativeFormatBar() && !next.composing && !handle.classList.contains('is-dragging') &&
              selection instanceof TextSelection && selection.empty && !selection.eq(previous.selection)) {
            const active = movableBlock(next.state);
            if (active && active.start !== target.pos) {
              const element = next.nodeDOM(active.start);
              return position(element instanceof HTMLElement ? { pos: active.start, element } : null);
            }
          }
          if (next.state.doc !== previous.doc && (target.pos >= next.state.doc.content.size || next.nodeDOM(target.pos) !== target.element)) hide();
        },
        destroy() {
          destroying = true;
          touch.destroy();
          dragEnd();
          host.removeEventListener('mousemove', hover);
          host.removeEventListener('mouseleave', hide);
          handle.remove();
        },
      };
    } })];
  },
});
