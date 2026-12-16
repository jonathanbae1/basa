import { Extension } from '@tiptap/core';
import { type EditorState, Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';

// WebKit paints the caret of a wrapped paragraph taller than its text: on every line after the first it starts at the end
// of the previous line and spans the whole line pitch. Chromium paints the height of the text. In WebKit the editor
// therefore hides the native caret and draws a bar of its own at the selection head, with the height of the text.

const BLINK_DELAY_MS = 500;
// two positions share a line when their boxes overlap by more than this share of the shorter box
const SAME_LINE = 0.5;

/** The engines that paint the caret too tall: WebKit, and not Chromium (whose user agent also names AppleWebKit). */
export const paintsTallCaret = (userAgent: string) => /AppleWebKit/.test(userAgent) && !/Chrome\//.test(userAgent);

interface Box { top: number; bottom: number }

const height = (box: Box) => box.bottom - box.top;
const sameLine = (a: Box, b: Box) =>
  Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > SAME_LINE * Math.min(height(a), height(b));

/**
 * Whether the bar stands for the selection. It does for a collapsed text selection in a focused editable editor,
 * outside of an IME composition, where the browser keeps its own caret.
 */
function wantsBar(view: EditorView, composing: boolean) {
  const { selection } = view.state;
  return !composing && !view.composing && view.editable && view.hasFocus() && view.dom.ownerDocument.hasFocus()
    && selection instanceof TextSelection && selection.empty && selection.$head.parent.isTextblock;
}

function ownCaretView(view: EditorView) {
  const host = view.dom.parentElement;
  if (!host) return {};
  const doc = view.dom.ownerDocument;
  const win = doc.defaultView!;
  const bar = doc.createElement('div');
  bar.className = 'own-caret';
  bar.setAttribute('aria-hidden', 'true');
  host.append(bar);

  let composing = false;
  let editable = view.editable;
  let placed = '';
  let idle: number | undefined;

  const hide = () => {
    window.clearTimeout(idle);
    idle = undefined;
    placed = '';
    bar.classList.remove('is-visible', 'is-blinking');
    host.classList.remove('has-own-caret');
  };

  const sync = () => {
    if (!wantsBar(view, composing)) return hide();
    const head = view.state.selection.head;
    const box = view.coordsAtPos(head, 1);
    // At a soft wrap the browser decides whether the caret sits at the end of one line or the start of the next, and
    // the DOM does not say which: there the native caret stays.
    if (height(box) <= 0 || !sameLine(view.coordsAtPos(head, -1), box)) return hide();
    const origin = host.getBoundingClientRect();
    const key = `${box.left - origin.left} ${box.top - origin.top} ${height(box)}`;
    if (key === placed) return;
    placed = key;
    bar.style.transform = `translate(${box.left - origin.left}px, ${box.top - origin.top}px)`;
    bar.style.height = `${height(box)}px`;
    host.classList.add('has-own-caret');
    bar.classList.add('is-visible');
    // solid while the caret moves, blinking once it has been still
    bar.classList.remove('is-blinking');
    window.clearTimeout(idle);
    idle = window.setTimeout(() => bar.classList.add('is-blinking'), BLINK_DELAY_MS);
  };

  const compose = (event: Event) => {
    composing = event.type === 'compositionstart';
    sync();
  };

  view.dom.addEventListener('compositionstart', compose);
  view.dom.addEventListener('compositionend', compose);
  view.dom.addEventListener('focus', sync);
  view.dom.addEventListener('blur', sync);
  win.addEventListener('focus', sync);
  win.addEventListener('blur', sync);
  const resize = typeof ResizeObserver === 'undefined' ? undefined : new ResizeObserver(sync);
  resize?.observe(view.dom);
  sync();

  return {
    update(next: EditorView, prev: EditorState) {
      const state = next.state;
      if (prev.doc === state.doc && prev.selection.eq(state.selection) && editable === next.editable) return;
      editable = next.editable;
      sync();
    },
    destroy() {
      hide();
      view.dom.removeEventListener('compositionstart', compose);
      view.dom.removeEventListener('compositionend', compose);
      view.dom.removeEventListener('focus', sync);
      view.dom.removeEventListener('blur', sync);
      win.removeEventListener('focus', sync);
      win.removeEventListener('blur', sync);
      resize?.disconnect();
      bar.remove();
    },
  };
}

export const OwnCaret = Extension.create<{ enabled: boolean }>({
  name: 'ownCaret',
  addOptions: () => ({ enabled: paintsTallCaret(navigator.userAgent) }),
  addProseMirrorPlugins() {
    if (!this.options.enabled) return [];
    return [new Plugin({ key: new PluginKey('ownCaret'), view: ownCaretView })];
  },
});
