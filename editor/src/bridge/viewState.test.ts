// @vitest-environment happy-dom
// Where the reader was on a page: the `view` of the flush reply and the `restore` of loadPage (spec/BRIDGE.md).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { EditorBridge } from './bridge';
import { KeystrokeMeter } from './metrics';
import { clampSelection, parseViewState, readViewState, restoreViewState } from './viewState';
import { insideBlock, makeKit } from './testkit';

const doc = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Hello world' }] }] };
const load = (pageId: string, extra: Record<string, unknown> = {}) =>
  ({ type: 'loadPage', pageId, revision: 'rev', doc, readOnly: false, generation: 1, ...extra });
const newBridge = (posted: unknown[] = []) =>
  new EditorBridge({ post: (m) => posted.push(m), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));

let scroller: HTMLElement | null = null;

const mountScroller = (scrollTop = 0) => {
  scroller = document.createElement('div');
  scroller.className = 'page-scroll';
  scroller.scrollTop = scrollTop;
  document.body.appendChild(scroller);
  return scroller;
};
afterEach(() => {
  scroller?.remove();
  scroller = null;
});

describe('view state', () => {
  it('parses a scroll offset with an optional selection and drops anything else', () => {
    expect(parseViewState({ scrollTop: 120, selection: { from: 3, to: 5 } })).toEqual({ scrollTop: 120, selection: { from: 3, to: 5 } });
    expect(parseViewState({ scrollTop: 0 })).toEqual({ scrollTop: 0, selection: null });
    expect(parseViewState({ scrollTop: 8, selection: { from: 5, to: 3 } })?.selection).toBeNull();
    for (const bad of [null, 'x', {}, { scrollTop: -1 }, { scrollTop: Number.NaN }, { scrollTop: '4' }])
      expect(parseViewState(bad)).toBeNull();
  });

  it('clamps a selection into a page that has become shorter', () => {
    expect(clampSelection({ from: 3, to: 5 }, 20)).toEqual({ from: 3, to: 5 });
    expect(clampSelection({ from: 30, to: 40 }, 12)).toEqual({ from: 12, to: 12 });
    expect(clampSelection({ from: 4, to: 40 }, 12)).toEqual({ from: 4, to: 12 });
  });

  it('reads the scroller and the selection, and puts them back', () => {
    const kit = makeKit(doc);
    const page = mountScroller(240);
    kit.editor.commands.setTextSelection({ from: 2, to: 4 });
    expect(readViewState(kit.editor)).toEqual({ scrollTop: 240, selection: { from: 2, to: 4 } });
    page.scrollTop = 0;
    kit.editor.commands.setTextSelection(1);
    restoreViewState(kit.editor, { scrollTop: 240, selection: { from: 2, to: 4 } });
    expect(page.scrollTop).toBe(240);
    expect(kit.editor.state.selection.from).toBe(2);
    expect(kit.editor.state.selection.to).toBe(4);
  });

  it('reveals the original checkbox index after mount, counting skipped checklists and nested items', () => {
    const bridge = newBridge();
    const item = (text: string) => ({ type: 'taskItem', content: [
      { type: 'paragraph', content: [{ type: 'text', text }] },
    ] });
    const parent = item('parent');
    const tasks = { type: 'doc', content: [
      { type: 'taskList', attrs: { checklist: true }, content: [item('skip')] },
      { type: 'taskList', content: [{ ...parent, content: [...parent.content,
        { type: 'taskList', content: [item('nested')] }] }, item('last')] },
    ] };
    bridge.receive({ type: 'mirror', pages: [] });
    bridge.receive(load('p', { doc: tasks }));
    bridge.receive({ type: 'revealTask', pageId: 'p', index: 2 });
    const kit = makeKit(tasks);
    bridge.filled(kit.editor);
    const text = () => kit.editor.state.selection.$from.parent.textContent;
    expect(text()).toBe('nested');
    bridge.receive({ type: 'revealTask', pageId: 'other', index: 3 });
    expect(text()).toBe('nested');
    bridge.receive({ type: 'revealTask', pageId: 'p', index: 3 });
    expect(text()).toBe('last');
    expect(kit.writes).toEqual([]);
  });

  it('answers a flush of the filled page with its view, and of no other page without one', () => {
    const bridge = newBridge();
    const page = mountScroller(77);
    bridge.receive({ type: 'mirror', pages: [] });
    bridge.receive(load('p'));
    // not filled yet: the scroller and the selection are those of no page
    expect(bridge.receive({ type: 'flush', pageId: 'p' })).toEqual({ requestId: null, dirty: false });
    const kit = makeKit(doc);
    bridge.filled(kit.editor);
    page.scrollTop = 77;
    expect(bridge.receive({ type: 'flush', pageId: 'p' })).toMatchObject({ requestId: null, dirty: false, view: { scrollTop: 77 } });
    bridge.receive(load('q'));
    expect(bridge.receive({ type: 'flush', pageId: 'q' })).not.toHaveProperty('view');
  });

  it('restores only the load that changes the page, and opens other pages at the top', () => {
    const bridge = newBridge();
    const page = mountScroller(500);
    bridge.receive({ type: 'mirror', pages: [] });
    bridge.receive(load('p', { restore: { scrollTop: 300, selection: { from: 2, to: 2 } } }));
    bridge.filled(makeKit(doc).editor);
    expect(page.scrollTop).toBe(300);
    // a load of another page without `restore` starts at the top
    bridge.receive(load('q'));
    bridge.filled(makeKit(doc).editor);
    expect(page.scrollTop).toBe(0);
    // a reload of the open page keeps the reader where they are, and its `restore` is not applied
    page.scrollTop = 90;
    bridge.receive(load('q', { restore: { scrollTop: 10, selection: null } }));
    expect(page.scrollTop).toBe(90);
  });

  it('restores the same page on Back after leaving it for a native route', () => {
    const bridge = newBridge();
    const page = mountScroller();
    bridge.receive(load('p'));
    const first = makeKit(doc).editor;
    bridge.filled(first);
    first.commands.setTextSelection({ from: 2, to: 6 });
    page.scrollTop = 120;
    const { view } = bridge.receive({ type: 'flush', pageId: 'p' }) as { view: unknown };
    expect(bridge.receive({ type: 'unloadPage', pageId: 'q' })).toBe(false);
    expect(bridge.snapshot()?.pageId).toBe('p');
    expect(bridge.receive({ type: 'unloadPage', pageId: 'p' })).toBe(true);
    expect(bridge.snapshot()).toBeNull();
    first.destroy();
    page.scrollTop = 0;
    bridge.receive(load('p', { generation: 2, restore: view }));
    const next = makeKit(doc).editor;
    bridge.filled(next);
    expect(readViewState(next)).toEqual({ scrollTop: 120, selection: { from: 2, to: 6 } });
    next.destroy();
  });

  it('ends the follow-up of a restore when the next page loads, so rapid Back and Forward do not pull it back', () => {
    // a ResizeObserver whose callbacks the test fires, as the layout of a page growing below the fold would
    const observers: Array<() => void> = [];
    class FakeObserver {
      private live = true;
      constructor(private readonly callback: () => void) { observers.push(() => { if (this.live) this.callback(); }); }
      observe(): void {}
      disconnect(): void { this.live = false; }
    }
    vi.stubGlobal('ResizeObserver', FakeObserver);
    try {
      const bridge = newBridge();
      const page = mountScroller(0);
      page.appendChild(document.createElement('div'));
      bridge.receive({ type: 'mirror', pages: [] });
      // Back to A: restored at 300, its follow-up running
      bridge.receive(load('a', { restore: { scrollTop: 300, selection: null } }));
      bridge.filled(makeKit(doc).editor);
      expect(page.scrollTop).toBe(300);
      // within its 1.5 s and with no keyboard or pointer event, Back again to B, restored at 40
      bridge.receive(load('b', { restore: { scrollTop: 40, selection: null } }));
      bridge.filled(makeKit(doc).editor);
      // the observer of the page left fires last, as a late image of A would
      [...observers].reverse().forEach((fire) => fire());
      expect(page.scrollTop).toBe(40);
      // and Forward to C, which opens at the top
      bridge.receive(load('c'));
      bridge.filled(makeKit(doc).editor);
      observers.forEach((fire) => fire());
      expect(page.scrollTop).toBe(0);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('waits for a parked reload to apply its focus: start instead of moving the caret during composition', () => {
    const bridge = newBridge();
    bridge.receive({ type: 'mirror', pages: [] });
    const two = { type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'text', text: 'First' }] },
      { type: 'paragraph', content: [{ type: 'text', text: 'Second' }] },
    ] };
    bridge.receive(load('p', { doc: two }));
    const kit = makeKit('First\n\nSecond\n');
    const session = bridge.snapshot()!.session;
    try {
      session.attach(kit.editor);
      bridge.filled(kit.editor);
      kit.editor.commands.setTextSelection(insideBlock(kit.editor, 1, 3));
      const before = kit.editor.state.selection.from;
      kit.composition('start');
      bridge.receive(load('p', { revision: 'r2', doc: two, generation: 2, focus: 'start' }));
      expect(kit.editor.state.selection.from).toBe(before);
      kit.composition('end');
      expect(kit.editor.state.selection.$from.parent.textContent).toBe('First');
    } finally {
      session.discard();
      kit.destroy();
    }
  });

  it('rejects a malformed restore and keeps the loaded page', () => {
    const posted: Array<{ type?: string; level?: string }> = [];
    const bridge = newBridge(posted);
    bridge.receive({ type: 'mirror', pages: [] });
    bridge.receive(load('p'));
    bridge.receive(load('q', { restore: { scrollTop: 'far' } }));
    expect(bridge.snapshot()?.pageId).toBe('p');
    expect(posted.at(-1)).toMatchObject({ type: 'log', level: 'error' });
  });
});
