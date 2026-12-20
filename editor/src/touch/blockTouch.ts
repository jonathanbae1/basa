import { Fragment } from '@tiptap/pm/model';
import type { Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, TextSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { t } from '../app/i18n';
import { chromeInsets } from '../bridge/chrome';

type Drop = { insertPos: number; line: { top: number; left: number; width: number } };
type Target = { element: HTMLElement; pos: number };
type Row = Target & { end: number };
type Options = {
  view: EditorView;
  host: HTMLElement;
  handle: HTMLElement;
  current: () => Target | null;
  place: (clientY: number, clientX: number) => void;
  onDrag: (phase: 'lift' | 'drop' | 'cancel', from: number) => void;
};

export function moveBlockTo(view: EditorView, from: number, insertPos: number): boolean {
  const { doc } = view.state;
  if (!view.editable || view.composing || from < 0 || from >= doc.content.size || insertPos < 0 || insertPos > doc.content.size) return false;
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
  // Collapse a text selection to its moving end. Never borrow a caret from a sibling of an atom.
  const selection = view.state.selection;
  const caret = selection instanceof TextSelection && selection.head > from && selection.head < end
    ? TextSelection.create(tr.doc, dest + selection.head - from)
    : node.isAtom ? null : TextSelection.findFrom(tr.doc.resolve(dest + 1), 1, true);
  tr.setSelection(caret && caret.from < dest + node.nodeSize ? caret : NodeSelection.create(tr.doc, dest));
  view.dispatch(tr);
  return view.state.doc !== doc && view.state.doc.nodeAt(dest) === node;
}

// Resolve siblings once at pickup. Read live bounds only along the search path as the page scrolls.
function siblings(view: EditorView, from: number) {
  const rows: Row[] = [];
  const doc = view.state.doc;
  if (from < 0 || from >= doc.content.size) return rows;
  const source = doc.resolve(from);
  if (!source.nodeAfter?.isBlock || source.textOffset) return rows;
  const start = source.start();
  source.parent.forEach((node, offset) => {
    const pos = start + offset;
    const element = view.nodeDOM(pos);
    if (element instanceof HTMLElement && element.getBoundingClientRect().height > 0) {
      rows.push({ pos, end: pos + node.nodeSize, element });
    }
  });
  return rows;
}

export function dropTargetAt(view: EditorView, from: number, y: number, rows = siblings(view, from)): Drop | null {
  let low = 0;
  let high = rows.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    const { top, bottom } = rows[mid]!.element.getBoundingClientRect();
    if (y < (top + bottom) / 2) high = mid;
    else low = mid + 1;
  }
  const after = low === rows.length;
  const row = rows[after ? low - 1 : low];
  if (!row || !row.element.isConnected) return null;
  const { top, bottom, left, width } = row.element.getBoundingClientRect();
  return { insertPos: after ? row.end : row.pos, line: { top: after ? bottom : top, left, width } };
}

const HOLD_MS = 500;
const SLOP = 10;
const EDGE = 64;
const MAX_SPEED = 840; // CSS pixels per second, independent of display refresh rate

type Gesture = {
  id: number;
  x: number;
  startX: number;
  startY: number;
  y: number;
  source: Target;
  revision: PMNode;
  beyondSlop: boolean;
};

export function attachBlockTouch({ view, host, handle, current, place, onDrag }: Options) {
  const doc = host.ownerDocument;
  const win = doc.defaultView!;
  let gesture: Gesture | null = null;
  let lifted: {
    ghost: HTMLElement;
    line: HTMLElement;
    rows: Row[];
    scroller: HTMLElement | null;
    end: number;
  } | null = null;
  let timer = 0;
  let frame = 0;
  let previousTime = 0;
  let suppressClick = false;
  let bodyTouch = false;

  function valid(g: Gesture) {
    return !view.isDestroyed && view.editable && !view.composing && g.revision === view.state.doc &&
      g.source.element.isConnected && view.nodeDOM(g.source.pos) === g.source.element;
  }

  function draw(g: Gesture, time?: number): Drop | null {
    if (!lifted) return null;
    const { scroller, line, ghost, rows, end } = lifted;
    const bounds = scroller?.getBoundingClientRect();
    const outerTop = Math.max(0, bounds?.top ?? 0);
    const outerBottom = Math.min(win.innerHeight, bounds?.bottom ?? win.innerHeight);
    const inside = g.y >= outerTop && g.y <= outerBottom && g.x >= (bounds?.left ?? 0) && g.x <= (bounds?.right ?? win.innerWidth);
    // the scroll edges are those of the page the reader sees: the shell's glass over the full-bleed scroller does not
    // count, so a block dragged under it scrolls at full speed
    const chrome = chromeInsets();
    const top = outerTop + (chrome?.top ?? 0);
    const bottom = outerBottom - (chrome?.bottom ?? 0);
    if (inside && scroller && time !== undefined && bottom > top) {
      const edge = Math.min(EDGE, (bottom - top) / 3);
      const distance = Math.max(0, Math.min(g.y - top, bottom - g.y));
      if (distance < edge) {
        const dt = previousTime ? Math.min(time - previousTime, 32) : 1000 / 60;
        const speed = MAX_SPEED * (1 - distance / edge) ** 2;
        const old = scroller.scrollTop;
        scroller.scrollTop += Math.sign(g.y - (top + bottom) / 2) * Math.max(1, speed * dt / 1000);
        if (old !== scroller.scrollTop) frame = win.requestAnimationFrame(render);
      }
    }
    previousTime = frame && time !== undefined ? time : 0;
    const drop = inside ? dropTargetAt(view, g.source.pos, g.y, rows) : null;
    // Leave the insertion point clear of both the preview and the fingertip.
    ghost.style.transform = g.y - top < 76 ? `translateY(${g.y + 24}px)` : `translateY(${g.y - 24}px) translateY(-100%)`;
    line.hidden = !drop || drop.insertPos === g.source.pos || drop.insertPos === end;
    if (!drop || line.hidden) return null;
    Object.assign(line.style, { top: `${drop.line.top - 1}px`, left: `${drop.line.left}px`, width: `${drop.line.width}px` });
    return drop;
  }

  function render(time: number) {
    frame = 0;
    if (gesture && valid(gesture)) draw(gesture, time);
    else cancel();
  }

  function lift(): void {
    if (!gesture || gesture.beyondSlop || !valid(gesture)) return cancel();
    const { element, pos } = gesture.source;
    const rows = siblings(view, pos);
    const source = rows.find(row => row.pos === pos);
    if (!source) return cancel();
    const { left, width } = element.getBoundingClientRect();
    const ghost = doc.createElement('div');
    ghost.className = 'block-ghost';
    ghost.textContent = element.textContent?.trim().slice(0, 160) || element.querySelector('img')?.alt || t('editor.block');
    Object.assign(ghost.style, { left: `${left}px`, width: `${width}px` });
    const line = doc.createElement('div');
    line.className = 'block-drop-line';
    ghost.setAttribute('aria-hidden', 'true');
    line.setAttribute('aria-hidden', 'true');
    doc.body.append(ghost, line);
    handle.classList.add('is-dragging');
    let scroller = host.closest<HTMLElement>('.page-scroll');
    if (!scroller) {
      for (let ancestor = host.parentElement; ancestor; ancestor = ancestor.parentElement) {
        if (/^(auto|scroll)$/.test(win.getComputedStyle(ancestor).overflowY)) {
          scroller = ancestor;
          break;
        }
      }
    }
    lifted = { ghost, line, rows, scroller, end: source.end };
    // Don't disturb the caret, keyboard, or selection until a move actually commits.
    draw(gesture);
    onDrag('lift', pos);
  }

  function arm(event: PointerEvent): void {
    if (gesture) return;
    suppressClick = false;
    if (event.pointerType !== 'touch' || event.button !== 0 || !view.editable) return;
    const source = current();
    if (!source || view.composing) {
      suppressClick = true;
      return;
    }
    gesture = { id: event.pointerId, x: event.clientX, startX: event.clientX, startY: event.clientY, y: event.clientY,
      source, revision: view.state.doc, beyondSlop: false };
    handle.draggable = false;
    timer = win.setTimeout(lift, HOLD_MS);
  }

  function move(event: PointerEvent): void {
    if (!gesture || event.pointerId !== gesture.id) return;
    gesture.x = event.clientX;
    gesture.y = event.clientY;
    if (lifted) {
      event.preventDefault();
      if (!frame) frame = win.requestAnimationFrame(render);
    } else if (Math.hypot(gesture.x - gesture.startX, gesture.y - gesture.startY) > SLOP) {
      gesture.beyondSlop = true;
      win.clearTimeout(timer);
    }
  }

  function clean(): void {
    win.clearTimeout(timer);
    if (frame) win.cancelAnimationFrame(frame);
    frame = previousTime = 0;
    gesture = null;
    lifted?.ghost.remove();
    lifted?.line.remove();
    lifted = null;
    handle.draggable = true;
    handle.classList.remove('is-dragging');
  }

  function cancel(): void {
    if (!gesture) return;
    const active = !!lifted;
    const from = gesture.source.pos;
    suppressClick = true;
    clean();
    if (active) onDrag('cancel', from);
  }

  function finish(event: PointerEvent): void {
    if (!gesture || event.pointerId !== gesture.id) return;
    if (event.type !== 'pointerup' || !valid(gesture)) return cancel();
    const from = gesture.source.pos;
    gesture.x = event.clientX;
    gesture.y = event.clientY;
    const active = !!lifted;
    const drop = draw(gesture);
    suppressClick = active || gesture.beyondSlop || Math.hypot(gesture.x - gesture.startX, gesture.y - gesture.startY) > SLOP;
    clean();
    if (active) onDrag(drop && moveBlockTo(view, from, drop.insertPos) ? 'drop' : 'cancel', from);
  }

  function interrupt(event: PointerEvent): void {
    if (gesture && event.pointerId !== gesture.id) cancel();
  }

  function escape(event: KeyboardEvent): void {
    if (event.key === 'Escape') cancel();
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
    if (view.editable && !view.composing) place(event.clientY, event.clientX);
  }

  handle.addEventListener('pointerdown', arm);
  handle.addEventListener('click', suppress, true);
  view.dom.addEventListener('pointerdown', rememberPointer);
  view.dom.addEventListener('click', bodyTap);
  doc.addEventListener('pointermove', move, { passive: false });
  doc.addEventListener('pointerup', finish);
  doc.addEventListener('pointercancel', finish);
  handle.addEventListener('lostpointercapture', finish);
  doc.addEventListener('pointerdown', interrupt);
  doc.addEventListener('keydown', escape);
  doc.addEventListener('visibilitychange', cancel);
  view.dom.addEventListener('compositionstart', cancel);
  win.addEventListener('blur', cancel);
  win.addEventListener('pagehide', cancel);
  win.addEventListener('resize', cancel);
  return {
    update() {
      if (gesture && !valid(gesture)) cancel();
    },
    destroy() {
      handle.removeEventListener('pointerdown', arm);
      handle.removeEventListener('click', suppress, true);
      view.dom.removeEventListener('pointerdown', rememberPointer);
      view.dom.removeEventListener('click', bodyTap);
      doc.removeEventListener('pointermove', move);
      doc.removeEventListener('pointerup', finish);
      doc.removeEventListener('pointercancel', finish);
      handle.removeEventListener('lostpointercapture', finish);
      doc.removeEventListener('pointerdown', interrupt);
      doc.removeEventListener('keydown', escape);
      doc.removeEventListener('visibilitychange', cancel);
      view.dom.removeEventListener('compositionstart', cancel);
      win.removeEventListener('blur', cancel);
      win.removeEventListener('pagehide', cancel);
      win.removeEventListener('resize', cancel);
      cancel();
    },
  };
}
