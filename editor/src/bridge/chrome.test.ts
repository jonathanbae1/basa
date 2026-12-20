// @vitest-environment happy-dom
// The iPhone shell's glass over the page: `chrome`, `scroll` and `scrollToTop` (spec/BRIDGE.md).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { edgePadding } from '../app/components/safeArea';
import { EditorBridge } from './bridge';
import { chromeInsets, setChromeInsets } from './chrome';
import { KeystrokeMeter } from './metrics';
import { makeKit } from './testkit';

const doc = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Hello world' }] }] };
const load = (pageId: string) => ({ type: 'loadPage', pageId, revision: 'rev', doc, readOnly: false, generation: 1 });
const posted: Array<Record<string, unknown>> = [];
const scrolls = () => posted.filter((m) => m.type === 'scroll');
const newBridge = () =>
  new EditorBridge({ post: (m) => posted.push(m as Record<string, unknown>), request: () => Promise.reject(new Error('No host')) },
    new KeystrokeMeter(new EventTarget()));

// animation frames the test runs by hand
let frames: Array<() => void> = [];
const runFrame = () => {
  const due = frames;
  frames = [];
  for (const frame of due) frame();
};

let scroller: HTMLElement;
beforeEach(() => {
  posted.length = 0;
  frames = [];
  vi.stubGlobal('requestAnimationFrame', (callback: () => void) => frames.push(callback));
  vi.stubGlobal('cancelAnimationFrame', () => {});
  scroller = document.createElement('div');
  scroller.className = 'page-scroll';
  scroller.scrollTo = vi.fn() as unknown as typeof scroller.scrollTo;
  document.body.appendChild(scroller);
});
afterEach(() => {
  setChromeInsets(null);
  scroller.remove();
  document.querySelectorAll('.block-ghost').forEach((ghost) => ghost.remove());
  document.documentElement.removeAttribute('data-reduced-motion');
  vi.unstubAllGlobals();
});

// a bridge showing page `p` in `scroller`, the host having sent `chrome`
function shown(pageId = 'p') {
  const bridge = newBridge();
  bridge.receive({ type: 'mirror', pages: [] });
  bridge.receive({ type: 'chrome', top: 100, bottom: 80 });
  bridge.receive(load(pageId));
  const kit = makeKit(doc);
  bridge.filled(kit.editor);
  runFrame();
  return { bridge, kit };
}
const scrollTo = (top: number) => {
  scroller.scrollTop = top;
  scroller.dispatchEvent(new Event('scroll'));
};

describe('chrome insets', () => {
  it('gives the page its clearance from the first chrome on, and takes only lengths', () => {
    const bridge = newBridge();
    expect(chromeInsets()).toBeNull();
    expect(document.documentElement.hasAttribute('data-chrome')).toBe(false);
    bridge.receive({ type: 'chrome', top: 103, bottom: 83.5 });
    expect(chromeInsets()).toEqual({ top: 103, bottom: 83.5 });
    expect(document.documentElement.hasAttribute('data-chrome')).toBe(true);
    expect(document.documentElement.style.getPropertyValue('--chrome-top')).toBe('103px');
    expect(document.documentElement.style.getPropertyValue('--chrome-bottom')).toBe('83.5px');
    for (const bad of [{ top: -1, bottom: 0 }, { top: 0, bottom: Number.NaN }, { top: '4', bottom: 0 }, { top: 4 }]) {
      bridge.receive({ type: 'chrome', ...bad });
      expect(chromeInsets()).toEqual({ top: 103, bottom: 83.5 });
    }
  });

  it('moves the edges the menus keep clear of', () => {
    expect(edgePadding(16)).toMatchObject({ top: 16, bottom: 16 });
    setChromeInsets({ top: 103, bottom: 83 });
    expect(edgePadding(16)).toEqual({ top: 119, right: 16, bottom: 99, left: 16 });
  });
});

describe('scroll reports', () => {
  it('sends nothing before the host sent chrome', () => {
    const bridge = newBridge();
    bridge.receive({ type: 'mirror', pages: [] });
    bridge.receive(load('p'));
    bridge.filled(makeKit(doc).editor);
    scrollTo(40);
    runFrame();
    expect(scrolls()).toEqual([]);
  });

  it('reports the offset the page opens at, then changes of it at most once a frame, in whole pixels', () => {
    shown();
    expect(scrolls()).toEqual([{ type: 'scroll', pageId: 'p', top: 0 }]);
    scrollTo(10.4);
    scrollTo(30.2);
    scrollTo(30.4);
    expect(frames).toHaveLength(1);
    runFrame();
    expect(scrolls().at(-1)).toEqual({ type: 'scroll', pageId: 'p', top: 30 });
    expect(scrolls()).toHaveLength(2);
    // a frame in which the whole pixel did not change is silent
    scrollTo(30.1);
    runFrame();
    expect(scrolls()).toHaveLength(2);
    // the rubber band above the top is the top
    scrollTo(-24);
    runFrame();
    expect(scrolls().at(-1)).toMatchObject({ top: 0 });
  });

  it('says nothing for the page that is being left, and starts the next one over', () => {
    const { bridge } = shown();
    scrollTo(300);
    runFrame();
    posted.length = 0;
    // another page loads: the scroller still shows the old one, and its changes are no report of the new one
    bridge.receive(load('q'));
    scrollTo(0);
    runFrame();
    expect(scrolls()).toEqual([]);
    bridge.filled(makeKit(doc).editor);
    runFrame();
    expect(scrolls()).toEqual([{ type: 'scroll', pageId: 'q', top: 0 }]);
    bridge.receive({ type: 'unloadPage', pageId: 'q' });
    scrollTo(90);
    runFrame();
    expect(scrolls()).toHaveLength(1);
  });
});

describe('return to top', () => {
  it('scrolls the page to its top, smoothly, and says whether it did', () => {
    const { bridge } = shown();
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'p' })).toBe(false);
    scrollTo(500);
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'p' })).toBe(true);
    expect(scroller.scrollTo).toHaveBeenCalledWith({ top: 0, behavior: 'smooth' });
  });

  it('jumps instead when Reduce Motion is on', () => {
    const { bridge } = shown();
    document.documentElement.setAttribute('data-reduced-motion', '');
    scrollTo(500);
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'p' })).toBe(true);
    expect(scroller.scrollTo).toHaveBeenCalledWith({ top: 0, behavior: 'auto' });
  });

  it('leaves another page, a lifted block and a page that is gone alone', () => {
    const { bridge, kit } = shown();
    scrollTo(500);
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'other' })).toBe(false);
    const ghost = document.createElement('div');
    ghost.className = 'block-ghost';
    document.body.append(ghost);
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'p' })).toBe(false);
    ghost.remove();
    bridge.receive({ type: 'unloadPage', pageId: 'p' });
    expect(bridge.receive({ type: 'scrollToTop', pageId: 'p' })).toBe(false);
    expect(scroller.scrollTo).not.toHaveBeenCalled();
    kit.destroy();
  });

  it('keeps the selection and ends the follow-up of a restore', () => {
    const { bridge, kit } = shown();
    kit.editor.commands.setTextSelection({ from: 2, to: 4 });
    scrollTo(500);
    bridge.receive({ type: 'scrollToTop', pageId: 'p' });
    expect(kit.editor.state.selection).toMatchObject({ from: 2, to: 4 });
  });
});
