import { Extension } from '@tiptap/core';
import { type EditorState, Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { getHost } from '../../host/EditorHost';

// The native caret cannot glide, and WebKit paints it as tall as the line pitch after a soft wrap.
// Only the bar moves. The browser still owns input, selection, composition and scrolling.
const BLINK_DELAY_MS = 500;
const IDLE_MS = 10_000;
// two positions share a line when their boxes overlap by more than this share of the shorter box
const SAME_LINE = 0.5;

interface Box { top: number; bottom: number }

const height = (box: Box) => box.bottom - box.top;
const sameLine = (a: Box, b: Box) =>
  Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > SAME_LINE * Math.min(height(a), height(b));

function wantsBar(view: EditorView, composing: boolean) {
  const { selection } = view.state;
  return !composing && !view.composing && view.editable && view.hasFocus() && view.dom.ownerDocument.hasFocus()
    && selection instanceof TextSelection && selection.empty && selection.$head.parent.isTextblock;
}

function ownCaretView(view: EditorView) {
  if (!view.dom.parentElement) return {};
  const doc = view.dom.ownerDocument;
  const win = doc.defaultView!;
  const host = getHost();
  const reduced = win.matchMedia('(prefers-reduced-motion: reduce)');
  const bar = doc.createElement('div');
  bar.className = 'own-caret';
  bar.setAttribute('aria-hidden', 'true');
  view.dom.parentElement.append(bar);

  let composing = false;
  let editable = view.editable;
  let placed: { x: number; y: number; height: number } | undefined;
  let timer: number | undefined;
  let blink = false;
  let glide = 0;

  const solid = () => {
    win.clearTimeout(timer);
    timer = undefined;
    bar.classList.remove('is-blinking');
  };
  const activity = () => {
    solid();
    if (!blink || !placed) return;
    timer = win.setTimeout(() => {
      bar.classList.add('is-blinking');
      timer = win.setTimeout(solid, IDLE_MS - BLINK_DELAY_MS);
    }, BLINK_DELAY_MS);
  };
  const preferences = () => {
    const prefs = host.getPreferences();
    const still = reduced.matches || prefs.reduceMotion;
    const nextBlink = !still && prefs.caretBlink !== false;
    const nextGlide = still ? 0 : prefs.caretGlideMs ?? 0;
    if (nextGlide !== glide) {
      glide = nextGlide;
      bar.classList.remove('is-gliding');
      bar.style.setProperty('--caret-glide', `${glide}ms`);
    }
    bar.classList.toggle('is-smooth', nextBlink && !!prefs.caretSmoothBlink);
    if (blink !== nextBlink) {
      blink = nextBlink;
      activity();
    }
  };
  const hide = () => {
    solid();
    placed = undefined;
    bar.classList.remove('is-visible', 'is-gliding');
    bar.parentElement?.classList.remove('has-own-caret');
  };

  const sync = (move: boolean) => {
    // EditorContent moves the editor and its siblings out of the initial detached element on mount.
    const surface = bar.parentElement;
    if (!surface || !wantsBar(view, composing)) return hide();
    const head = view.state.selection.head;
    const box = view.coordsAtPos(head, 1);
    // At a soft wrap only the browser knows which side of the break the caret is on.
    if (height(box) <= 0 || !sameLine(view.coordsAtPos(head, -1), box)) return hide();
    const origin = surface.getBoundingClientRect();
    const x = box.left - origin.left;
    const y = box.top - origin.top;
    const h = height(box);
    if (placed && placed.x === x && placed.y === y && placed.height === h) {
      if (move) activity();
      return;
    }
    // CSS retargets from the current painted position, including during rapid direction changes.
    const nearby = placed && y === placed.y && h === placed.height && Math.abs(placed.x - x) <= 4 * h;
    bar.classList.toggle('is-gliding', move && glide > 0 && !!nearby);
    bar.style.transform = `translate(${x}px, ${y}px)`;
    bar.style.height = `${h}px`;
    surface.classList.add('has-own-caret');
    bar.classList.add('is-visible');
    const first = !placed;
    placed = { x, y, height: h };
    if (first || move) activity();
  };

  const place = () => sync(false);
  const compose = (event: Event) => {
    composing = event.type === 'compositionstart';
    place();
  };
  const scroll = (event: Event) => {
    if (!placed) return;
    // The page carries the bar with it. Only an inner scroller moves text relative to the bar.
    bar.classList.remove('is-gliding');
    if (event.target instanceof Node && view.dom.contains(event.target)) place();
  };

  const unsubscribe = host.subscribePreferences(preferences);
  reduced.addEventListener('change', preferences);
  preferences();
  view.dom.addEventListener('compositionstart', compose);
  view.dom.addEventListener('compositionend', compose);
  view.dom.addEventListener('keydown', activity);
  view.dom.addEventListener('pointerdown', activity);
  view.dom.addEventListener('focus', place);
  view.dom.addEventListener('blur', hide);
  win.addEventListener('focus', place);
  win.addEventListener('blur', hide);
  doc.addEventListener('scroll', scroll, true);
  const resize = new ResizeObserver(place);
  resize.observe(view.dom);
  place();

  return {
    update(next: EditorView, prev: EditorState) {
      const state = next.state;
      if (prev.doc === state.doc && prev.selection.eq(state.selection) && editable === next.editable) return;
      editable = next.editable;
      sync(true);
    },
    destroy() {
      hide();
      unsubscribe();
      reduced.removeEventListener('change', preferences);
      view.dom.removeEventListener('compositionstart', compose);
      view.dom.removeEventListener('compositionend', compose);
      view.dom.removeEventListener('keydown', activity);
      view.dom.removeEventListener('pointerdown', activity);
      view.dom.removeEventListener('focus', place);
      view.dom.removeEventListener('blur', hide);
      win.removeEventListener('focus', place);
      win.removeEventListener('blur', hide);
      doc.removeEventListener('scroll', scroll, true);
      resize.disconnect();
      bar.remove();
    },
  };
}

export const OwnCaret = Extension.create({
  name: 'ownCaret',
  addProseMirrorPlugins() {
    return [new Plugin({ key: new PluginKey('ownCaret'), view: ownCaretView })];
  },
});
