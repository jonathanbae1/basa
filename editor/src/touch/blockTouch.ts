import { Fragment } from '@tiptap/pm/model';
import type { Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';

type Drop = { insertPos: number; line: { top: number; left: number; width: number } };
type Target = { element: HTMLElement; pos: number };
type Options = {
  view: EditorView;
  host: HTMLElement;
  handle: HTMLElement;
  current: () => Target | null;
  place: (clientY: number) => void;
};

export function moveBlockTo(view: EditorView, from: number, insertPos: number): boolean {
  const { doc } = view.state;
  const source = doc.resolve(from);
  const gap = doc.resolve(insertPos);
  const node = source.nodeAfter;
  if (!node?.isBlock || source.textOffset || gap.textOffset || !source.sameParent(gap)) return false;
  const end = from + node.nodeSize;
  if (insertPos === from || insertPos === end) return false;
  const forward = insertPos > from;
  const parent = source.parent;
  const index = source.index();
  const gapIndex = gap.index();
  const first = forward ? index : gapIndex;
  const last = forward ? gapIndex : index + 1;
  const content = forward ? [] : [node];
  for (let i = first; i < last; i++) {
    if (i !== index) content.push(parent.child(i));
  }
  if (forward) content.push(node);
  const replacement = Fragment.fromArray(content);
  if (!parent.canReplace(first, last, replacement)) return false;
  const tr = view.state.tr.replaceWith(Math.min(from, insertPos), Math.max(end, insertPos), replacement);
  const dest = forward ? insertPos - node.nodeSize : insertPos;
  view.dispatch(tr.setSelection(NodeSelection.create(tr.doc, dest)).scrollIntoView());
  return true;
}

export function dropTargetAt(view: EditorView, from: number, y: number): Drop | null {
  const $source = view.state.doc.resolve(from);
  if (!$source.nodeAfter?.isBlock || $source.textOffset) return null;
  let last: Drop | null = null;
  for (let i = 0, pos = $source.start(); i < $source.parent.childCount; i++) {
    const node = $source.parent.child(i);
    const element = view.nodeDOM(pos);
    const next = pos + node.nodeSize;
    if (element instanceof Element) {
      const rect = element.getBoundingClientRect();
      const { top, bottom, left, width } = rect;
      if (y < (top + bottom) / 2) return { insertPos: pos, line: { top, left, width } };
      last = { insertPos: next, line: { top: bottom, left, width } };
    }
    pos = next;
  }
  return last;
}

const HOLD_MS = 500;
const SLOP = 10;
const EDGE = 64;
const SPEED = 14;

type Gesture = {
  id: number;
  x: number;
  startY: number;
  y: number;
  source: Target;
  revision: PMNode;
  beyondSlop: boolean;
};

export function attachBlockTouch({ view, host, handle, current, place }: Options): () => void {
  const doc = host.ownerDocument;
  const win = doc.defaultView!;
  let scroller: HTMLElement | null = null;
  let gesture: Gesture | null = null;
  let ghost: HTMLElement | null = null;
  let line: HTMLElement | null = null;
  let timer = 0;
  let frame = 0;
  let suppressClick = false;
  let bodyTouch = false;

  function draw(): Drop | null {
    if (!gesture || !ghost || !line || gesture.revision !== view.state.doc) return null;
    const drop = dropTargetAt(view, gesture.source.pos, gesture.y);
    ghost.style.top = `${gesture.y - 14}px`;
    if (drop) {
      line.hidden = false;
      Object.assign(line.style, { top: `${drop.line.top - 1}px`, left: `${drop.line.left}px`, width: `${drop.line.width}px` });
    } else line.hidden = true;
    return drop;
  }

  function scroll(): void {
    frame = 0;
    if (!gesture || !ghost || !scroller || gesture.revision !== view.state.doc) return;
    const { top, bottom } = scroller.getBoundingClientRect();
    const direction = gesture.y < top + EDGE ? -1 : gesture.y > bottom - EDGE ? 1 : 0;
    if (!direction) return;
    const previous = scroller.scrollTop;
    scroller.scrollTop += SPEED * direction;
    if (scroller.scrollTop === previous) return;
    draw();
    frame = win.requestAnimationFrame(scroll);
  }

  function lift(): void {
    if (!gesture || gesture.beyondSlop || !view.editable || gesture.revision !== view.state.doc) return;
    const { element, pos } = gesture.source;
    const { left, width } = element.getBoundingClientRect();
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)));
    ghost = doc.createElement('div');
    ghost.className = 'block-ghost';
    ghost.textContent = element.textContent;
    Object.assign(ghost.style, { left: `${left}px`, width: `${width}px` });
    line = doc.createElement('div');
    line.className = 'block-drop-line';
    doc.body.append(ghost, line);
    handle.classList.add('is-dragging');
    draw();
    scroller = host.closest<HTMLElement>('.page-scroll');
    if (!scroller) {
      for (let ancestor = host.parentElement; ancestor; ancestor = ancestor.parentElement) {
        if (/^(auto|scroll)$/.test(win.getComputedStyle(ancestor).overflowY)) {
          scroller = ancestor;
          break;
        }
      }
    }
    if (scroller) frame = win.requestAnimationFrame(scroll);
  }

  function arm(event: PointerEvent): void {
    if (event.pointerType !== 'touch' || event.button !== 0 || gesture || !view.editable) return;
    const source = current();
    if (!source) return;
    suppressClick = false;
    gesture = { id: event.pointerId, x: event.clientX, startY: event.clientY, y: event.clientY,
      source, revision: view.state.doc, beyondSlop: false };
    handle.draggable = false;
    timer = win.setTimeout(lift, HOLD_MS);
  }

  function move(event: PointerEvent): void {
    if (!gesture || event.pointerId !== gesture.id) return;
    gesture.y = event.clientY;
    if (ghost) {
      event.preventDefault();
      draw();
      if (scroller && !frame) frame = win.requestAnimationFrame(scroll);
    } else if (Math.hypot(event.clientX - gesture.x, event.clientY - gesture.startY) > SLOP) {
      gesture.beyondSlop = true;
      win.clearTimeout(timer);
    }
  }

  function clean(): void {
    win.clearTimeout(timer);
    if (frame) win.cancelAnimationFrame(frame);
    frame = 0;
    gesture = null;
    ghost?.remove();
    line?.remove();
    ghost = line = null;
    handle.draggable = true;
    handle.classList.remove('is-dragging');
  }

  function finish(event: PointerEvent): void {
    if (!gesture || event.pointerId !== gesture.id) return;
    const from = gesture.source.pos;
    const completed = event.type === 'pointerup';
    if (completed) gesture.y = event.clientY;
    const drop = completed ? draw() : null;
    suppressClick = completed && (!!ghost || gesture.beyondSlop);
    clean();
    if (drop && view.editable) moveBlockTo(view, from, drop.insertPos);
  }

  function suppress(event: MouseEvent): void {
    if (!suppressClick) return;
    suppressClick = false;
    event.preventDefault();
    event.stopImmediatePropagation();
  }

  function rememberPointer(event: PointerEvent): void {
    bodyTouch = event.pointerType === 'touch';
  }

  function bodyTap(event: MouseEvent): void {
    if (!bodyTouch && (event as PointerEvent).pointerType !== 'touch') return;
    bodyTouch = false;
    if (view.editable) place(event.clientY);
  }

  handle.addEventListener('pointerdown', arm);
  handle.addEventListener('click', suppress, true);
  view.dom.addEventListener('pointerdown', rememberPointer);
  view.dom.addEventListener('click', bodyTap);
  doc.addEventListener('pointermove', move, { passive: false });
  doc.addEventListener('pointerup', finish);
  doc.addEventListener('pointercancel', finish);
  return () => {
    handle.removeEventListener('pointerdown', arm);
    handle.removeEventListener('click', suppress, true);
    view.dom.removeEventListener('pointerdown', rememberPointer);
    view.dom.removeEventListener('click', bodyTap);
    doc.removeEventListener('pointermove', move);
    doc.removeEventListener('pointerup', finish);
    doc.removeEventListener('pointercancel', finish);
    clean();
  };
}
