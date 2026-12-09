// @vitest-environment happy-dom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Mock } from 'vitest';
import { makeKit } from '../../bridge/testkit';
import type { Kit } from '../../bridge/testkit';
import type { PageWidth } from '../../host/preferences';
import { collectHeadings, currentSection, TableOfContents, tocVisible } from './TableOfContents';

const WIDE_VIEW = 1400;

let kit: Kit | null = null;
let root: Root;
let host: HTMLDivElement;
let scroller: HTMLDivElement;
let scrollTo: Mock;

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  host = document.createElement('div');
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  kit?.destroy();
  kit = null;
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

// the outline reads the page's editor and finds the scrolling area around it
function mount(markdown: string, viewWidth: number, width: PageWidth = 'comfortable') {
  const page = makeKit(markdown);
  kit = page;
  scroller = document.createElement('div');
  scroller.className = 'page-scroll';
  Object.defineProperty(scroller, 'clientWidth', { value: viewWidth, configurable: true });
  scrollTo = vi.fn();
  scroller.scrollTo = scrollTo as unknown as typeof scroller.scrollTo;
  scroller.append(page.editor.view.dom.parentNode as Node);
  host.append(scroller);
  const render = (nextWidth: PageWidth) => act(() => root.render(createElement(TableOfContents, { editor: page.editor, width: nextWidth })));
  render(width);
  return { editor: page.editor, render };
}

const HEADINGS = '# Intro\n\ntext\n\n## Setup\n\nmore\n\n### Detail\n\n#### Too deep\n\n## Usage\n';

describe('collectHeadings', () => {
  it('lists H1 to H3 in order with their levels and text', () => {
    const { editor } = mount(HEADINGS, WIDE_VIEW);
    const found = collectHeadings(editor.state.doc);
    expect(found.map((heading) => [heading.level, heading.text])).toEqual([
      [1, 'Intro'],
      [2, 'Setup'],
      [3, 'Detail'],
      [2, 'Usage'],
    ]);
    // a position names the heading's own node, which the outline moves the caret into
    for (const heading of found) expect(editor.state.doc.nodeAt(heading.pos)?.textContent).toBe(heading.text);
  });

  it('leaves out headings with no text', () => {
    const { editor } = mount('# One\n\n## \n\n## Two\n', WIDE_VIEW);
    expect(collectHeadings(editor.state.doc).map((heading) => heading.text)).toEqual(['One', 'Two']);
  });
});

describe('currentSection', () => {
  it('picks the last heading that has reached the reading line', () => {
    expect(currentSection([-500, -40, 120, 900], 200)).toBe(2);
    expect(currentSection([-500, -40, 120, 900], 900)).toBe(3);
  });

  it('stands for the start of the page with the first heading while none has reached the line', () => {
    expect(currentSection([300, 700], 200)).toBe(0);
  });

  it('has no section without headings, and skips headings that have no box', () => {
    expect(currentSection([], 200)).toBe(-1);
    expect(currentSection([-100, Number.POSITIVE_INFINITY], 200)).toBe(0);
  });
});

describe('tocVisible', () => {
  it('needs two headings', () => {
    expect(tocVisible(1, WIDE_VIEW, 'comfortable')).toBe(false);
    expect(tocVisible(2, WIDE_VIEW, 'comfortable')).toBe(true);
  });

  it('is hidden where the page fills the width', () => {
    expect(tocVisible(5, WIDE_VIEW, 'full')).toBe(false);
  });

  it('needs room to the right of the centred text column for the rail, and no more', () => {
    // (view - 720) / 2 >= 60
    expect(tocVisible(5, 839, 'comfortable')).toBe(false);
    expect(tocVisible(5, 840, 'comfortable')).toBe(true);
    // a window of 1280 with the sidebar open leaves the web view about 1000 wide
    expect(tocVisible(3, 1000, 'comfortable')).toBe(true);
  });

  it('keeps clear of a wide page column', () => {
    expect(tocVisible(5, 1100, 'wide')).toBe(false);
    expect(tocVisible(5, 1300, 'wide')).toBe(true);
  });
});

describe('TableOfContents', () => {
  const rail = () => host.querySelector<HTMLButtonElement>('.toc-rail');
  const panel = () => host.querySelector('nav');
  const hover = () => act(() => void rail()!.dispatchEvent(new MouseEvent('pointerover', { bubbles: true })));
  const unhover = () =>
    act(() => void rail()!.dispatchEvent(new MouseEvent('pointerout', { bubbles: true, relatedTarget: document.body })));

  it('draws nothing for a page with fewer than two headings', () => {
    mount('# Only\n\ntext\n', WIDE_VIEW);
    expect(host.querySelector('.toc')).toBeNull();
  });

  it('draws nothing in a narrow view, and for the full page width', () => {
    const { render } = mount(HEADINGS, 800);
    expect(host.querySelector('.toc')).toBeNull();
    Object.defineProperty(scroller, 'clientWidth', { value: WIDE_VIEW, configurable: true });
    render('full');
    expect(host.querySelector('.toc')).toBeNull();
  });

  it('draws one dash per heading, longer for the higher level', () => {
    mount(HEADINGS, WIDE_VIEW);
    const dashes = [...host.querySelectorAll('.toc-dash')].map((dash) => dash.className);
    expect(dashes).toHaveLength(4);
    expect(dashes[0]).toContain('level-1');
    expect(dashes[1]).toContain('level-2');
    expect(dashes[2]).toContain('level-3');
    expect(dashes[0]).toContain('is-current');
    expect(panel()).toBeNull();
  });

  it('lists the headings in a labelled navigation while the pointer is on the dashes, and closes after it leaves', () => {
    vi.useFakeTimers();
    mount(HEADINGS, WIDE_VIEW);
    hover();
    const nav = panel()!;
    expect(nav.getAttribute('role')).toBe('navigation');
    expect(nav.getAttribute('aria-label')).toBe('Table of contents');
    expect([...nav.querySelectorAll('button')].map((button) => button.textContent)).toEqual(['Intro', 'Setup', 'Detail', 'Usage']);
    unhover();
    act(() => void vi.advanceTimersByTime(150));
    expect(panel()).not.toBeNull();
    act(() => void vi.advanceTimersByTime(60));
    expect(panel()).toBeNull();
  });

  it('opens with the keyboard on the dashes', () => {
    mount(HEADINGS, WIDE_VIEW);
    act(() => rail()!.focus());
    expect(panel()).not.toBeNull();
  });

  it('puts the caret at the start of the heading and scrolls to it', () => {
    const { editor } = mount(HEADINGS, WIDE_VIEW);
    hover();
    const items = host.querySelectorAll<HTMLButtonElement>('.toc-item');
    act(() => items[3]!.click());
    const usage = collectHeadings(editor.state.doc)[3]!;
    expect(editor.state.selection.from).toBe(usage.pos + 1);
    expect(scrollTo).toHaveBeenCalledTimes(1);
    expect(host.querySelectorAll('.toc-item')[3]!.className).toContain('is-current');
  });

  it('keeps the active dash visible and reaches the last of 200 headings', () => {
    const { editor } = mount(Array.from({ length: 200 }, (_, i) => `## Heading ${i + 1}`).join('\n\n'), WIDE_VIEW);
    const railElement = rail()!;
    const dashes = railElement.querySelectorAll<HTMLElement>('.toc-dash');
    expect(dashes).toHaveLength(200);
    Object.defineProperty(railElement, 'clientHeight', { value: 400 });
    Object.defineProperty(dashes[199]!, 'offsetTop', { value: 1990 });
    Object.defineProperty(dashes[199]!, 'offsetHeight', { value: 2 });
    hover();
    const items = host.querySelectorAll<HTMLButtonElement>('.toc-item');
    expect(items).toHaveLength(200);
    expect(items[199]!.textContent).toBe('Heading 200');
    act(() => items[199]!.click());
    expect(editor.state.selection.from).toBe(collectHeadings(editor.state.doc)[199]!.pos + 1);
    expect(dashes[199]!.className).toContain('is-current');
    expect(railElement.scrollTop).toBe(1592);
  });

  it('follows the document as headings are added', () => {
    vi.useFakeTimers();
    const { editor } = mount(HEADINGS, WIDE_VIEW);
    act(() => {
      editor.commands.insertContentAt(editor.state.doc.content.size, { type: 'heading', attrs: { level: 1 }, content: [{ type: 'text', text: 'Appendix' }] });
      vi.advanceTimersByTime(160);
    });
    expect(host.querySelectorAll('.toc-dash')).toHaveLength(5);
  });
});
