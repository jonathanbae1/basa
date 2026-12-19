// Where the reader was on a page: how far its scroller is scrolled and what is selected. The host asks for it when
// the page is left (the `view` of the flush reply) and hands it back in `loadPage.restore` when Back or Forward
// returns to the page, so the page comes back where it was left (spec/BRIDGE.md).
import type { Editor } from '@tiptap/core';
import { TextSelection } from '@tiptap/pm/state';
import type { ViewState } from './protocol';
import { nativeFormatBar } from '../touch/keyboardBar';

// what ends the follow-up of a restored scroll position: the reader scrolls or types, or this much time has passed
const SETTLE_MS = 1500;
const READER_EVENTS = ['wheel', 'touchstart', 'keydown', 'pointerdown'] as const;

// the element of the page that scrolls (shell/App.tsx)
export function pageScroller(root: ParentNode = document): HTMLElement | null {
  return root.querySelector<HTMLElement>('.page-scroll');
}

export function readViewState(editor: Editor | null, scroller: HTMLElement | null = pageScroller()): ViewState | null {
  if (!scroller) return null;
  const selection = editor && !editor.isDestroyed ? editor.state.selection : null;
  return {
    scrollTop: Math.max(0, Math.round(scroller.scrollTop)),
    selection: selection ? { from: selection.from, to: selection.to } : null,
  };
}

// a restore from the host: anything that is not a finite scroll offset and an optional selection is dropped
export function parseViewState(value: unknown): ViewState | null {
  if (typeof value !== 'object' || value === null || !('scrollTop' in value)) return null;
  const { scrollTop } = value;
  if (typeof scrollTop !== 'number' || !Number.isFinite(scrollTop) || scrollTop < 0) return null;
  return { scrollTop, selection: 'selection' in value ? parseSelection(value.selection) : null };
}

function parseSelection(value: unknown): ViewState['selection'] {
  if (typeof value !== 'object' || value === null || !('from' in value) || !('to' in value)) return null;
  const { from, to } = value;
  if (typeof from !== 'number' || typeof to !== 'number' || !Number.isInteger(from) || !Number.isInteger(to)) return null;
  return from >= 0 && to >= from ? { from, to } : null;
}

// the page may have been edited since the selection was taken, so it is clamped into the document
export function clampSelection(selection: { from: number; to: number }, size: number): { from: number; to: number } {
  const from = Math.min(selection.from, size);
  return { from, to: Math.min(Math.max(selection.to, from), size) };
}

// Puts the selection back and scrolls the page to where it was. The scroller is set right away, which is before the
// first paint of the loaded page, and again while the layout below the fold grows (images, embeds, fonts) until the
// reader moves, so the page does not end up short of the place it was left.
export function restoreViewState(editor: Editor, state: ViewState, scroller: HTMLElement | null = pageScroller()): void {
  if (state.selection) {
    const { doc } = editor.state;
    const { from, to } = clampSelection(state.selection, doc.content.size);
    editor.view.dispatch(editor.state.tr.setSelection(TextSelection.between(doc.resolve(from), doc.resolve(to))));
  }
  if (!nativeFormatBar()) editor.commands.focus(null, { scrollIntoView: false });
  if (!scroller) return;
  followScroll(scroller, state.scrollTop);
}

// the follow-up of the last restore; a new load, restore or scroll to the top ends it, or it would keep pulling the
// scroller back to the previous page's offset for the rest of its time
let activeFollow: (() => void) | null = null;

export function cancelViewFollow(): void {
  activeFollow?.();
}

function followScroll(scroller: HTMLElement, target: number): void {
  cancelViewFollow();
  scroller.scrollTop = target;
  if (typeof ResizeObserver === 'undefined' || scroller.children.length === 0) return;
  const stop = () => {
    observer.disconnect();
    clearTimeout(timer);
    for (const name of READER_EVENTS) scroller.removeEventListener(name, stop);
    if (activeFollow === stop) activeFollow = null;
  };
  const observer = new ResizeObserver(() => {
    if (Math.abs(scroller.scrollTop - target) > 1) scroller.scrollTop = target;
  });
  for (const child of scroller.children) observer.observe(child);
  const timer = setTimeout(stop, SETTLE_MS);
  for (const name of READER_EVENTS) scroller.addEventListener(name, stop, { passive: true });
  activeFollow = stop;
}

export function scrollToTop(scroller: HTMLElement | null = pageScroller()): void {
  cancelViewFollow();
  if (scroller) scroller.scrollTop = 0;
}
