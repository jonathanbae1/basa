// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import type { JSONContent } from '@tiptap/core';
import { NodeSelection, TextSelection } from '@tiptap/pm/state';
import { afterEach, describe, expect, it, vi } from 'vitest';
import blockCases from '../../../../spec/cases/blocks/blocks-input.json';
import findCases from '../../../../spec/cases/blocks/find.json';
import listCases from '../../../../spec/cases/blocks/list-keys.json';
import structureCases from '../../../../spec/cases/blocks/structure.json';
import { getHost } from '../../host/EditorHost';
import { BridgeHost } from '../../host/bridgeHost';
import { dropTargetAt, moveBlockTo } from '../../touch/blockTouch';
import { setNativeFormatBar } from '../../touch/keyboardBar';
import { blockCounts, blockShortcuts, copyBlockLink, duplicateBlocks, linkable } from './BlockActions';
import { blockMenuAt, moveBlock } from './BlockHandle';
import type { BlockMenuRequest } from './BlockHandle';
import { selectBlockRange, selectedBlocks } from './BlockSelect';
import { findMatches, getFindState, replaceAll, replaceCurrent, setFindQuery, stepFind } from './Blocks';
import { createExtensions } from './extensions';
import { DateMention, dateSuggestions } from './Structure';
import { lineContent, listItemAtCursor, turnListItem } from './turnInto';
import type { TurnTarget } from './turnInto';

const fixtures: { page: HTMLElement; editor: Editor }[] = [];
const p = (text = ''): JSONContent => text ? { type: 'paragraph', content: [{ type: 'text', text }] } : { type: 'paragraph' };

function mount(content: JSONContent[] | string, onBlockMenu: (request: BlockMenuRequest) => void = () => {}, dateOptions?: Parameters<typeof DateMention.configure>[0]) {
  const page = document.body.appendChild(document.createElement('div'));
  page.className = 'page-scroll';
  const surface = page.appendChild(document.createElement('div'));
  const options = {
    getTitle: () => null, subscribe: () => () => {}, open: () => {}, findPages: () => [],
    createPage: () => null, resolveTarget: () => null, createFromTarget: () => null, renderEmbed: () => null,
    openTag: () => {}, createChild: () => null, openDate: () => {}, onBlockMenu, resolvePage: () => null,
  };
  const extensions = createExtensions(options);
  const editor = new Editor({ element: surface,
    extensions: [...extensions.map((item) => item.name === 'dateMention' && dateOptions ? DateMention.configure(dateOptions) : item),
      blockShortcuts(() => 'Page')],
    content: typeof content === 'string' ? content : { type: 'doc', content },
  });
  fixtures.push({ page, editor });
  return { page, surface, editor };
}

afterEach(() => {
  for (const { editor, page } of fixtures.splice(0)) { editor.destroy(); page.remove(); }
  setNativeFormatBar(false);
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const selection = (editor: Editor) => {
  const sel = editor.state.selection;
  return [sel.constructor.name, sel.from, sel.to];
};
function canonical(editor: Editor, node: JSONContent): unknown {
  const { attrs, content, marks, ...rest } = node;
  const defaults = (editor.schema.nodes[node.type!] ?? editor.schema.marks[node.type!])?.spec.attrs;
  const written = Object.entries(attrs ?? {}).filter(([key, value]) => value !== null && value !== defaults?.[key]?.default);
  return { ...rest,
    ...(written.length ? { attrs: Object.fromEntries(written) } : {}),
    ...(content?.length ? { content: content.map((child) => canonical(editor, child)) } : {}),
    ...(marks?.length ? { marks: marks.map((mark) => canonical(editor, mark)) } : {}),
  };
}

function checkBody(editor: Editor, expected: JSONContent[]) {
  const body = (editor.getJSON() as JSONContent).content;
  expect(body?.map((node) => canonical(editor, node))).toEqual(expected.map((node) => canonical(editor, node)));
}

function press(editor: Editor, key: string, init: KeyboardEventInit = {}): boolean {
  return !!editor.view.someProp('handleKeyDown', (handler) => handler(editor.view, new KeyboardEvent('keydown', { key, ...init })));
}

function rect(element: Element, x: number, y: number, width: number, height: number) {
  vi.spyOn(element, 'getBoundingClientRect').mockReturnValue(new DOMRect(x, y, width, height));
}

function flatGeometry(page: HTMLElement, surface: HTMLElement, editor: Editor) {
  rect(page, 0, 0, 800, 500);
  rect(surface, 100, 40, 400, 300);
  rect(editor.view.dom, 100, 40, 400, 300);
  [...editor.view.dom.children].forEach((el, i) => rect(el, 100, 60 + 40 * i, 400, 30));
}

function mouse(target: EventTarget, type: string, x: number, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y });
  target.dispatchEvent(event);
  return event;
}

function touch(target: EventTarget, type: string, x: number, y: number, pointerId = 1) {
  target.dispatchEvent(new PointerEvent(type, { pointerType: 'touch', pointerId,
    bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y }));
}

describe('observed find transactions', () => {
  it('maps UTF-16 and placeholders over marked text and nested blocks', () => {
    const { editor } = mount([p('Cat cat . CAT'), { type: 'paragraph', content: [
      { type: 'text', text: 'xo' }, { type: 'text', text: 'XoX', marks: [{ type: 'bold' }] }, { type: 'hardBreak' },
      { type: 'text', text: 'cat' },
    ] }, { type: 'paragraph', content: [{ type: 'text', text: 'ca' }, { type: 'pageLink', attrs: { id: 'one', label: 'link' } },
      { type: 'text', text: 't' }] }, p('한국어 😀 abcABC'), p('a+b a+b aaab'), p('aaaa')]);
    for (const [query, regex, spans] of findCases.find as [string, boolean, [number, number, unknown][]][]) {
      const matches = findMatches(editor.state, query, regex);
      expect(matches, query).toEqual(spans.map(([from, to]) => ({ from, to })));
    }
  });

  it('retains the indexed hit independently of the selection and advances after replacement', () => {
    const { editor } = mount([p('cat cat cat'), p('cat dog')]);
    const cases = findCases.findTransitions;
    const capture = (index: number) => {
      expect(getFindState(editor.state)).toEqual(cases[index]!.find);
      expect(selection(editor)).toEqual(cases[index]!.selection);
      expect([...editor.view.dom.querySelectorAll('.find-match')].map((el) => [el.textContent, el.className])).toEqual(cases[index]!.matchDoms);
    };
    capture(0);
    editor.commands.setTextSelection(7);
    setFindQuery(editor.state, editor.view.dispatch, 'cat');
    capture(1);
    for (const [step, direction] of [[2, 1], [3, 1], [4, 1], [5, -1]] as const) {
      stepFind(editor.state, editor.view.dispatch, direction);
      capture(step);
    }
    editor.commands.setTextSelection(2);
    capture(6);
    editor.view.dispatch(editor.state.tr.insertText('dog ', 1));
    capture(7);
    replaceCurrent(editor.state, editor.view.dispatch, 'new');
    capture(8);
    expect(replaceAll(editor.state, editor.view.dispatch, '')).toBe(3);
    capture(9);
    setFindQuery(editor.state, editor.view.dispatch, '[', true);
    capture(10);
    setFindQuery(editor.state, editor.view.dispatch, '');
    capture(11);
  });

  it('replays captures, literal replacements and localized lookaround refusal', () => {
    for (const row of findCases.replacements) {
      const [regex, replacement, result] = row as [boolean, string, { body: JSONContent[]; result: number; selection: unknown; find: unknown }];
      const { editor } = mount([p('Cat cat')]);
      setFindQuery(editor.state, editor.view.dispatch, regex ? '(c)(at)' : 'cat', regex);
      expect(replaceAll(editor.state, editor.view.dispatch, replacement)).toBe(result.result);
      checkBody(editor, result.body);
      expect(selection(editor)).toEqual(result.selection);
      expect(getFindState(editor.state)).toEqual(result.find);
    }
    for (const { q, found, count, body: expected } of findCases.findLookaround) {
      const { editor } = mount([p('abc abc')]);
      setFindQuery(editor.state, editor.view.dispatch, q, true);
      expect(getFindState(editor.state)).toEqual(found);
      expect(replaceAll(editor.state, editor.view.dispatch, '<$&>')).toBe(count);
      checkBody(editor, expected);
    }
  });
});

describe('observed block editing surfaces', () => {
  it('counts child textblocks separately in one list, with no wrapper recount', () => {
    const { editor } = mount('<ul><li><p>one</p></li><li><p>two</p></li></ul><p>한국어 문장 😀</p>');
    const list = editor.state.doc.firstChild!;
    expect(blockCounts(editor, 0, null)).toEqual({ words: 2, characters: 6 });
    expect(blockCounts(editor, 0, { from: 1, to: list.nodeSize - 1 })).toEqual({ words: 2, characters: 6 });
    expect(blockCounts(editor, 0, { from: 0, to: editor.state.doc.content.size })).toEqual({ words: 5, characters: 14 });
  });

  it('preserves existing links, copies an addressable child, and strips IDs from duplicate descendants', async () => {
    const host = getHost();
    const copied = vi.spyOn(host, 'copyText').mockResolvedValue(false);
    const toast = vi.spyOn(host, 'toast').mockImplementation(() => {});
    const { editor } = mount([{ type: 'blockquote', attrs: { blockId: 'quote' }, content: [p('Content')] }, p()]);
    expect(linkable(editor, 0)).toBe(false);
    expect(linkable(editor, 1)).toBe(true);
    copyBlockLink(editor, 0, ' [Work] | # docs ^ v2 ');
    const linkId = editor.state.doc.nodeAt(1)!.attrs.blockId;
    expect(linkId).toMatch(/^[a-z0-9]+$/);
    expect(copied).toHaveBeenCalledWith(`[[Work      docs   v2#^${linkId}]]`);
    await Promise.resolve();
    expect(toast).toHaveBeenCalledWith('Could not copy.', { tone: 'error' });
    copyBlockLink(editor, 1, 'Title');
    expect(copied).toHaveBeenLastCalledWith(`[[Title#^${linkId}]]`);
    duplicateBlocks(editor, 0, null);
    const source = editor.state.doc.child(0);
    const duplicate = editor.state.doc.child(1);
    expect(source.attrs.blockId).toBe('quote');
    expect(source.firstChild?.attrs.blockId).toBe(linkId);
    expect(duplicate.attrs.blockId).toBeNull();
    expect(duplicate.firstChild?.attrs.blockId).toBeNull();
    expect(duplicate.firstChild?.textContent).toBe('Content');

    const headingPos = editor.state.doc.content.size;
    editor.commands.insertContentAt(headingPos, { type: 'heading', attrs: { level: 1 }, content: [{ type: 'text', text: 'Heading' }] });
    expect(linkable(editor, headingPos)).toBe(true);
    copyBlockLink(editor, headingPos, 'Title');
    const headingId = editor.state.doc.nodeAt(headingPos)!.attrs.blockId;
    expect(headingId).toMatch(/^[a-z0-9]+$/);
    expect(copied).toHaveBeenLastCalledWith(`[[Title#^${headingId}]]`);
  });

  it('matches both margin directions and clips the rectangle lifetime to the drag', () => {
    for (const test of blockCases.margin) {
      const { page, surface, editor } = mount([p('A'), p('BB'), p('CCC')]);
      flatGeometry(page, surface, editor);
      const [x, y, toX, toY] = test.at as [number, number, number, number];
      expect(mouse(page, 'mousedown', x, y).defaultPrevented).toBe(test.prevented);
      mouse(document, 'mousemove', toX, toY);
      expect(!!document.querySelector('.block-select-box')).toBe(test.mid.box);
      expect(selectedBlocks(editor.state)).toEqual(test.mid.range);
      expect(selection(editor)).toEqual(test.mid.selection);
      mouse(document, 'mouseup', toX, toY);
      expect(document.querySelector('.block-select-box')).toBeNull();
      if (test.after.range) {
        expect(press(editor, 'Escape')).toBe(true);
        expect(editor.view.dom.querySelector('.is-block-selected')).toBeNull();
        expect(selection(editor)).toEqual(test.after.selection);
      }
    }
  });

  it('uses a nested list hit or a whole outer item and keeps the complete clipboard span', () => {
    const html = '<ul><li><p>Start</p><ul><li><p>Sub</p></li><li><p>Sub2</p></li></ul></li><li><p>Second</p></li></ul><p>After</p>';
    const { page, surface, editor } = mount(html);
    flatGeometry(page, surface, editor);
    const root = editor.view.dom;
    const ul = root.querySelector('ul')!;
    rect(ul, 100, 60, 400, 140);
    rect(ul.querySelector('ul')!, 125, 95, 375, 65);
    const itemBoxes = [[110, 60, 390, 100], [125, 95, 375, 30], [125, 135, 375, 25], [110, 174, 390, 24]];
    const lineBoxes = [[110, 60, 390, 25], [125, 95, 375, 30], [125, 135, 375, 25], [110, 174, 390, 24], [100, 230, 400, 35]];
    [...root.querySelectorAll('li')].forEach((el, i) => rect(el, ...(itemBoxes[i] as [number, number, number, number])));
    [...root.querySelectorAll('p')].forEach((el, i) => rect(el, ...(lineBoxes[i] as [number, number, number, number])));
    const cases = blockCases.nestedMargins[0]![1];
    if (!Array.isArray(cases)) throw new Error('Missing list geometry fixture');
    for (const example of [cases[0]!, cases[1]!, cases[4]!, cases[8]!]) {
      const [x, y, endX, endY] = example.input as [number, number, number, number];
      mouse(page, 'mousedown', x, y);
      mouse(document, 'mousemove', endX, endY);
      mouse(document, 'mouseup', endX, endY);
      expect(selectedBlocks(editor.state)).toEqual(example.range);
      expect([...root.querySelectorAll('.is-block-selected')].map((el) => [el.tagName, el.textContent])).toEqual(example.hits);
    }
    editor.commands.setContent([p('Before'), { type: 'image', attrs: { src: 'https://example.org/cat.png' } }]);
    selectBlockRange(editor.view, { from: 0, to: editor.state.doc.content.size });
    const data = new DataTransfer();
    root.dispatchEvent(new ClipboardEvent('copy', { bubbles: true, cancelable: true, clipboardData: data }));
    expect(data.getData('text/plain')).toContain('Before');
    expect(data.getData('text/html')).toContain('cat.png');
    expect(press(editor, 'Delete')).toBe(true);
    checkBody(editor, [p()]);
    expect(selectedBlocks(editor.state)).toBeNull();
  });

  it('uses horizontal overlap to pick one column line after leaving the margin', () => {
    const { page, surface, editor } = mount(`<div data-columns>
      <div data-column><p>Left1</p><p>Left2</p></div>
      <div data-column><p>Right1</p><p>Right2</p></div></div><p>After</p>`);
    flatGeometry(page, surface, editor);
    const root = editor.view.dom;
    rect(root.querySelector('.columns')!, 100, 60, 400, 140);
    [...root.querySelectorAll('.column')].forEach((el, i) => rect(el, 100 + 200 * i, 60, 190, 140));
    [...root.querySelectorAll('.column p')].forEach((el, i) => rect(el, 100 + 200 * Math.floor(i / 2), i % 2 ? 140 : 70, 190, 32));
    for (const [endX, expectedRange, expectedText] of [
      [75, { from: 1, to: 35 }, ['Left1Left2', 'Right1Right2']],
      [210, { from: 9, to: 16 }, ['Left2']],
    ] as const) {
      mouse(page, 'mousedown', 75, 145);
      mouse(document, 'mousemove', endX, 170);
      mouse(document, 'mouseup', endX, 170);
      expect(selectedBlocks(editor.state)).toEqual(expectedRange);
      expect([...root.querySelectorAll('.is-block-selected')].map((el) => el.textContent)).toEqual(expectedText);
    }
  });

  it('ignores child presses and makes only one blank paragraph below a final atom', () => {
    const { page, surface, editor } = mount([p('One'), { type: 'horizontalRule' }]);
    flatGeometry(page, surface, editor);
    const root = editor.view.dom;
    expect(mouse(root.lastElementChild!, 'mousedown', 200, 140).defaultPrevented).toBe(false);
    expect(mouse(root, 'mousedown', 200, 125).defaultPrevented).toBe(false);
    expect(mouse(root, 'mousedown', 200, 140).defaultPrevented).toBe(true);
    checkBody(editor, [p('One'), { type: 'horizontalRule' }, p()]);
    expect(selection(editor)).toEqual(['TextSelection', 7, 7]);
    rect(root.lastElementChild!, 100, 140, 400, 30);
    mouse(root, 'mousedown', 200, 180);
    editor.commands.insertContent('resume');
    checkBody(editor, [p('One'), { type: 'horizontalRule' }, p('resume')]);
  });
});

describe('block handle transactions and touch', () => {
  it('keeps the handle on the nearer list item while the pointer crosses the gap between two items', () => {
    const { page, surface, editor } = mount('<ul><li><p>First</p></li><li><p>Second</p></li><li><p>Third</p></li></ul>');
    flatGeometry(page, surface, editor);
    const root = editor.view.dom;
    rect(root.querySelector('ul')!, 100, 60, 400, 102);
    // three items 30 px tall with 6 px between them
    [...root.querySelectorAll('li')].forEach((el, i) => rect(el, 110, 60 + 36 * i, 390, 30));
    [...root.querySelectorAll('p')].forEach((el, i) => rect(el, 110, 60 + 36 * i, 390, 30));
    const handle = surface.querySelector<HTMLElement>('.block-handle')!;
    const lineOf = (y: number) => {
      mouse(root, 'mousemove', 200, y);
      return handle.style.top;
    };
    const [first, second, third] = [75, 111, 147].map(lineOf);
    expect(new Set([first, second, third]).size).toBe(3);
    // 90..96 and 126..132 are gaps: the item before or after, never the first one past the top
    expect([lineOf(91), lineOf(95), lineOf(127), lineOf(131)]).toEqual([first, second, second, third]);
  });

  it('keeps the handle on a nested list\'s last item below it, before the next outer item', () => {
    const { page, surface, editor } = mount('<ul><li><p>Outer</p><ul><li><p>Inner</p></li></ul></li><li><p>Next</p></li></ul>');
    flatGeometry(page, surface, editor);
    const root = editor.view.dom;
    const [outer, inner, next] = [...root.querySelectorAll('li')];
    const [outerLine, innerLine, nextLine] = [...root.querySelectorAll('p')];
    rect(root.querySelector('ul')!, 100, 60, 400, 106);
    rect(outer!, 110, 60, 390, 76);
    rect(outerLine!, 110, 60, 390, 30);
    rect(root.querySelector('ul ul')!, 125, 96, 375, 30);
    rect(inner!, 125, 96, 375, 30);
    rect(innerLine!, 125, 96, 375, 30);
    rect(next!, 110, 142, 390, 24);
    rect(nextLine!, 110, 142, 390, 24);
    const handle = surface.querySelector<HTMLElement>('.block-handle')!;
    const lineOf = (y: number) => {
      mouse(root, 'mousemove', 200, y);
      return handle.style.top;
    };
    const innerTop = lineOf(110);
    expect(innerTop).not.toBe(lineOf(70));
    // 126..136 is the outer item's own space below its nested list, and 136..142 the gap before the next item
    expect([lineOf(130), lineOf(137)]).toEqual([innerTop, innerTop]);
    expect(lineOf(141)).toBe(lineOf(150));
  });

  it('uses the outer block for context clicks while keyboard movement retains caret offsets', () => {
    const { editor } = mount('<p>aaa</p><p>bbbb</p><blockquote><p>zz</p></blockquote>');
    let request: BlockMenuRequest | null = null;
    editor.view.dom.addEventListener('contextmenu', (event) => { request = blockMenuAt(editor.view, event); });
    mouse(editor.view.dom.querySelector('blockquote p')!, 'contextmenu', 30, 40);
    expect(request).toMatchObject({ pos: 11, rect: { x: 30, y: 40 } });
    expect(editor.state.selection).toBeInstanceOf(NodeSelection);
    editor.commands.setTextSelection({ from: 6, to: 8 });
    expect(moveBlock(editor.state, editor.view.dispatch, 1)).toBe(true);
    expect(editor.state.doc.content.child(1).type.name).toBe('blockquote');
    expect(selection(editor)).toEqual(['TextSelection', 12, 14]);
    expect(moveBlock(editor.state, undefined, 1)).toBe(false);
  });

  it('uses pre-move gaps with stable nodes and draws the observed sibling line', () => {
    const { page, surface, editor } = mount([p('A'), p('BB'), p('CCC')]);
    flatGeometry(page, surface, editor);
    const view = editor.view;
    for (const [y, drop] of blockCases.touchTargets as [number, ReturnType<typeof dropTargetAt>][]) {
      expect(dropTargetAt(view, 0, y)).toEqual(drop);
    }
    const source = editor.state.doc.firstChild;
    expect(moveBlockTo(view, 0, 12)).toBe(true);
    expect(editor.state.doc.lastChild).toBe(source);
    expect(selection(editor)).toEqual(['TextSelection', 10, 10]);
    expect(moveBlockTo(view, 9, 9)).toBe(false);
    expect(moveBlockTo(view, 9, 0)).toBe(true);
    expect(editor.state.doc.firstChild).toBe(source);
  });

  it('selects a moved divider rather than moving its caret into the next paragraph', () => {
    const { editor } = mount([p('A'), { type: 'horizontalRule' }, p('B')]);
    expect(moveBlockTo(editor.view, 3, 0)).toBe(true);
    expect(selection(editor)).toEqual(['NodeSelection', 0, 1]);
  });

  it.each([[499, 0, 0, false], [500, 10, 0, true], [500, 7, 7, true], [500, 8, 8, false]])(
    'uses a 500 ms hold and Euclidean slop (%s ms, %s x, %s y)', (hold, dx, dy, lifted) => {
      vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'requestAnimationFrame', 'cancelAnimationFrame'] });
      const onMenu = vi.fn();
      const { page, surface, editor } = mount([p('Alpha'), p('Beta'), p('Gamma')], onMenu);
      flatGeometry(page, surface, editor);
      const first = editor.view.dom.firstElementChild!;
      const handle = surface.querySelector<HTMLButtonElement>('.block-handle')!;
      touch(first, 'pointerdown', 170, 75);
      expect(handle.classList.contains('is-visible')).toBe(false);
      mouse(first, 'click', 170, 75);
      expect(handle.classList.contains('is-visible')).toBe(true);
      expect(selection(editor)).toEqual(['TextSelection', 1, 1]);
      touch(handle, 'pointerdown', 70, 75);
      expect(handle.draggable).toBe(false);
      touch(document, 'pointermove', 70 + Number(dx), 75 + Number(dy));
      vi.advanceTimersByTime(Number(hold));
      expect(handle.classList.contains('is-dragging')).toBe(lifted);
      touch(document, 'pointermove', 70, 136);
      touch(document, 'pointerup', 70, 136, 2);
      vi.advanceTimersByTime(16);
      expect(!!document.querySelector('.block-ghost')).toBe(lifted);
      if (lifted) expect(document.querySelector<HTMLElement>('.block-drop-line')?.style.top).toBe('139px');
      touch(document, 'pointerup', 70, 136);
      checkBody(editor, lifted ? [p('Beta'), p('Alpha'), p('Gamma')] : [p('Alpha'), p('Beta'), p('Gamma')]);
      mouse(handle, 'click', 70, 136);
      expect(onMenu).not.toHaveBeenCalled();
      expect(handle.draggable).toBe(true);
      expect(document.querySelector('.block-ghost')).toBeNull();
    },
  );

  it('updates touch drop feedback during edge scrolling and cancels without moving the node', () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'requestAnimationFrame', 'cancelAnimationFrame'] });
    const { page, surface, editor } = mount([p('Alpha'), p('Beta'), p('Gamma')]);
    flatGeometry(page, surface, editor);
    rect(page, 0, 0, 800, 170);
    [...editor.view.dom.children].forEach((el, i) => {
      vi.spyOn(el, 'getBoundingClientRect').mockImplementation(() => new DOMRect(100, 60 + i * 40 - page.scrollTop, 400, 30));
    });
    const handle = surface.querySelector<HTMLButtonElement>('.block-handle')!;
    const first = editor.view.dom.firstElementChild!;
    touch(first, 'pointerdown', 170, 75);
    mouse(first, 'click', 170, 75);
    touch(handle, 'pointerdown', 70, 75);
    vi.advanceTimersByTime(500);
    touch(document, 'pointermove', 70, 136);
    const line = document.querySelector<HTMLElement>('.block-drop-line')!;
    vi.advanceTimersByTime(16);
    expect(page.scrollTop).toBeGreaterThan(0);
    expect(page.scrollTop).toBeLessThan(14);
    expect(parseFloat(line.style.top)).toBeCloseTo(139 - page.scrollTop);
    const firstStep = page.scrollTop;
    touch(document, 'pointermove', 70, 168);
    vi.advanceTimersByTime(16);
    expect(page.scrollTop - firstStep).toBeGreaterThan(firstStep);
    touch(document, 'pointercancel', 70, 136);
    expect(document.querySelector('.block-drop-line')).toBeNull();
    expect(handle.draggable).toBe(true);
    checkBody(editor, [p('Alpha'), p('Beta'), p('Gamma')]);
  });

  it('picks up the row reached by keyboard navigation instead of the last tapped row', () => {
    vi.useFakeTimers();
    setNativeFormatBar(true);
    const { page, surface, editor } = mount([p('Alpha'), p('Beta'), p('Gamma')]);
    flatGeometry(page, surface, editor);
    const first = editor.view.dom.firstElementChild!;
    const handle = surface.querySelector<HTMLButtonElement>('.block-handle')!;
    touch(first, 'pointerdown', 170, 75);
    mouse(first, 'click', 170, 75);
    editor.commands.setTextSelection(8);
    touch(handle, 'pointerdown', 70, 115);
    vi.advanceTimersByTime(500);
    expect(document.querySelector('.block-ghost')?.textContent).toBe('Beta');
    touch(document, 'pointerup', 70, 170);
    checkBody(editor, [p('Alpha'), p('Gamma'), p('Beta')]);
  });

  it.each(['stale', 'blur', 'second finger', 'outside', 'same gap', 'drop'])(
    'pairs pickup with only the actual outcome and leaves no stale drag on %s', (outcome) => {
      vi.useFakeTimers();
      setNativeFormatBar(true);
      const host = getHost() as BridgeHost;
      vi.spyOn(host, 'currentPageId').mockReturnValue('page');
      const post = vi.spyOn(host.ctx.transport, 'post');
      const { page, surface, editor } = mount([p('Alpha'), p('Beta'), p('Gamma')]);
      flatGeometry(page, surface, editor);
      const first = editor.view.dom.firstElementChild!;
      const handle = surface.querySelector<HTMLButtonElement>('.block-handle')!;
      editor.commands.setTextSelection(3);
      touch(first, 'pointerdown', 170, 75);
      mouse(first, 'click', 170, 75);
      touch(handle, 'pointerdown', 70, 75);
      vi.advanceTimersByTime(500);
      expect(selection(editor)).toEqual(['TextSelection', 3, 3]);
      expect(editor.view.dom.querySelector('.is-touch-source')).toBe(first);
      touch(document, 'pointermove', 70, 136);
      if (outcome === 'stale') editor.commands.insertContent('!');
      if (outcome === 'blur') window.dispatchEvent(new Event('blur'));
      if (outcome === 'second finger') touch(document, 'pointerdown', 80, 140, 2);
      if (['stale', 'blur', 'second finger'].includes(outcome)) expect(document.querySelector('.block-ghost')).toBeNull();
      touch(document, 'pointerup', outcome === 'outside' ? -1 : 70, outcome === 'same gap' ? 75 : 136);
      const moved = outcome === 'drop';
      expect(editor.view.dom.querySelector('.is-touch-source')).toBeNull();
      if (moved) expect(selection(editor)).toEqual(['TextSelection', 9, 9]);
      expect(post.mock.calls.map(([message]) => message).filter(message => message.type === 'blockDrag')).toEqual([
        { type: 'blockDrag', pageId: 'page', phase: 'lift' },
        { type: 'blockDrag', pageId: 'page', phase: moved ? 'drop' : 'cancel' },
      ]);
      checkBody(editor, moved ? [p('Beta'), p('Alpha'), p('Gamma')] : [p(outcome === 'stale' ? 'Al!pha' : 'Alpha'), p('Beta'), p('Gamma')]);
      expect(document.querySelector('.block-ghost')).toBeNull();
    },
  );

  it('opens the anchored menu on a short tap, and sends page drag only for a solitary resolved link', () => {
    vi.useFakeTimers();
    const host = getHost() as BridgeHost;
    const post = vi.spyOn(host.ctx.transport, 'post');
    const onMenu = vi.fn();
    const { page, surface, editor } = mount([p('Tap'), { type: 'paragraph', content: [
      { type: 'text', text: ' ' }, { type: 'pageLink', attrs: { id: 'pid', label: 'Link' } }, { type: 'text', text: '  ' },
    ] }], onMenu);
    flatGeometry(page, surface, editor);
    const [first, second] = Array.from(editor.view.dom.children) as [HTMLElement, HTMLElement];
    const handle = surface.querySelector<HTMLButtonElement>('.block-handle')!;
    touch(first, 'pointerdown', 170, 70);
    mouse(first, 'click', 170, 70);
    touch(handle, 'pointerdown', 70, 70);
    vi.advanceTimersByTime(100);
    touch(document, 'pointerup', 70, 70);
    mouse(handle, 'click', 70, 70);
    expect(onMenu).toHaveBeenCalledWith({ pos: 0, rect: expect.any(DOMRect), before: expect.any(TextSelection) });
    expect(selection(editor)).toEqual(['NodeSelection', 0, 5]);
    touch(second, 'pointerdown', 170, 110);
    mouse(second, 'click', 170, 110);
    const transfer = new DataTransfer();
    const image = vi.spyOn(transfer, 'setDragImage').mockImplementation(() => {});
    const start = new DragEvent('dragstart', { bubbles: true });
    Object.defineProperty(start, 'dataTransfer', { value: transfer });
    handle.dispatchEvent(start);
    expect(image).toHaveBeenCalledWith(second, 0, 0);
    expect(transfer.getData('text/plain')).toBe(' Link  ');
    expect(transfer.getData('text/html')).toContain('data-pm-slice');
    handle.dispatchEvent(new DragEvent('dragend', { bubbles: true }));
    expect(post.mock.calls.slice(-2)).toEqual([[{ type: 'pageDrag', pageId: 'pid' }], [{ type: 'pageDrag', pageId: null }]]);
  });
});

describe('conversion and structure observations', () => {
  it('locates the nearest item boundary and filters a summary without removing allowed marks', () => {
    const { editor } = mount('<p>Top</p><ul><li><p>Outer</p><ul><li><p>Inner</p></li></ul></li></ul>');
    expect(listItemAtCursor(editor)).toBeNull();
    editor.commands.setNodeSelection(0);
    expect(listItemAtCursor(editor)).toBeNull();
    const itemPositions: number[] = [];
    editor.state.doc.descendants((node, pos) => {
      if (node.type.name === 'listItem') itemPositions.push(pos);
    });
    for (const pos of itemPositions) {
      editor.commands.setTextSelection(pos + 2);
      expect(listItemAtCursor(editor)).toBe(pos);
      editor.commands.setNodeSelection(pos);
      expect(listItemAtCursor(editor)).toBe(pos);
    }
    editor.commands.setContent('<p><strong>One</strong><br>Two</p>');
    const summary = lineContent(editor.schema.nodes.detailsSummary!, editor.state.doc.firstChild!);
    expect(summary.toJSON()).toEqual([
      { type: 'text', marks: [{ type: 'bold' }], text: 'One' }, { type: 'text', text: 'Two' },
    ]);
  });

  it('splits an ordered parent around a converted item without dropping continuation blocks', () => {
    const initial: JSONContent[] = [{ type: 'orderedList', attrs: { start: 7 }, content: [
      { type: 'listItem', content: [p('pre')] },
      { type: 'listItem', content: [{ type: 'paragraph', attrs: { blockId: 'line' }, content: [
        { type: 'text', text: 'Bold', marks: [{ type: 'bold' }] }, { type: 'hardBreak' },
        { type: 'pageLink', attrs: { id: 'pid', label: '<L>' } }, { type: 'text', text: 'word' },
      ] }, p('continuation'), { type: 'bulletList', content: [{ type: 'listItem', content: [p('sub')] }] }] },
      { type: 'listItem', content: [p('post')] },
    ] }];
    for (const row of listCases.turns) {
      const [target, result] = row as [TurnTarget, { pos: number; body: JSONContent[]; selection: unknown }];
      const { editor } = mount(initial);
      expect(turnListItem(editor, result.pos + 1, target)).toBe(false);
      expect(turnListItem(editor, result.pos, target)).toBe(true);
      checkBody(editor, result.body);
      expect(selection(editor)).toEqual(result.selection);
    }
  });

  it('replays continuation keys without overriding ordinary selection handling', () => {
    for (const row of listCases.lineCases) {
      const [node, , key, result] = row as [JSONContent, string, string, { at: number; body: JSONContent[]; selection: unknown }];
      const { editor } = mount(node.type === 'doc' ? node.content! : [node]);
      editor.commands.setTextSelection(result.at);
      expect(press(editor, key === 'Shift-Tab' ? 'Tab' : key, { shiftKey: key === 'Shift-Tab' })).toBe(true);
      checkBody(editor, result.body);
      expect(selection(editor)).toEqual(result.selection);
      expect(editor.state.selection).toBeInstanceOf(TextSelection);
    }
  });

  it('parses and nests callouts and inserts a columns layout with the first caret in its first paragraph', () => {
    const { editor } = mount('<div data-callout data-tone="BOGUS" data-title=" Title " data-fold="x"><p><strong>alpha</strong></p><p>beta</p></div>');
    const callout = editor.state.doc.firstChild!;
    expect(callout.attrs).toMatchObject({ tone: 'note', title: ' Title ', fold: 'x' });
    expect(editor.commands.setCallout()).toBe(true);
    expect(editor.state.doc.firstChild?.firstChild?.type.name).toBe('callout');
    expect(editor.getHTML()).toContain('<strong>alpha</strong>');
    for (const row of structureCases.columnsCommand) {
      const [count, expected] = row as [number, { body: JSONContent[]; selection: unknown }];
      editor.commands.setContent([p('alpha'), p('end')]);
      editor.commands.setTextSelection(3);
      expect(editor.commands.setColumns(count)).toBe(true);
      checkBody(editor, expected.body);
      expect(selection(editor)).toEqual(expected.selection);
    }
  });

  it('cancels a column preview after a document revision and ignores a foreign pointer', () => {
    const { editor } = mount(`<div data-columns><div data-column data-width="2"><p>A</p></div>
      <div data-column data-width="1"><p>B</p></div><div data-column><p>C</p></div></div>`);
    const columns = () => [...editor.view.dom.querySelectorAll<HTMLElement>('.column')];
    columns().forEach((column) => rect(column, 0, 0, 100, 100));
    const pointer = (target: EventTarget, type: string, pointerId: number, clientX: number) =>
      target.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, pointerId, clientX }));
    const handle = editor.view.dom.querySelector('.columns-resize-handle')!;
    pointer(handle, 'pointerdown', 1, 0);
    pointer(document, 'pointermove', 2, 100);
    expect(columns().map((column) => Number(column.style.flexGrow))).toEqual([2, 1, 1]);
    pointer(document, 'pointermove', 1, 100);
    expect(Number(columns()[0]!.style.flexGrow)).toBeCloseTo(2.7);
    expect(editor.state.doc.firstChild!.firstChild!.attrs.width).toBe(2);
    editor.view.dispatch(editor.state.tr.setNodeAttribute(1, 'width', 4));
    pointer(document, 'pointerup', 1, 100);
    expect(columns().map((column) => Number(column.style.flexGrow))).toEqual([4, 1, 1]);
    expect(editor.state.doc.firstChild!.firstChild!.attrs.width).toBe(4);
    expect(editor.state.doc.firstChild!.child(1).attrs.width).toBe(1);
  });

  it('keeps generated TOC anchors live and never serializes them into heading HTML', () => {
    const { editor } = mount('<nav data-toc></nav><h1>One</h1><h2>Two</h2><blockquote><h4>One</h4></blockquote>');
    const rows = () => Array.from(editor.view.dom.querySelectorAll<HTMLAnchorElement>('.toc-item'));
    const second = rows()[1]!.hash;
    expect(rows().map((el) => [el.textContent, el.className])).toEqual([['One', 'toc-item toc-1'], ['Two', 'toc-item toc-2'], ['One', 'toc-item toc-3']]);
    const h2 = editor.view.dom.querySelector('h2')!;
    const scroll = vi.spyOn(h2, 'scrollIntoView');
    rows()[1]!.click();
    expect(scroll).toHaveBeenCalledWith({ behavior: 'smooth', block: 'start' });
    editor.commands.setTextSelection({ from: 7, to: 10 });
    editor.commands.insertContent('Renamed');
    expect(rows()[1]).toMatchObject({ textContent: 'Renamed', hash: second });
    expect(editor.getHTML()).not.toContain('heading-');
  });

  it('replays date query ordering and routes valid and invalid inline dates correctly', () => {
    const today = new Date(2026, 10, 12);
    for (const row of [...structureCases.dates, ...structureCases.dateQueries]) {
      const [query, expected] = row as [string, number[][]];
      expect(dateSuggestions(query, today).map((date) => [date.getFullYear(), date.getMonth() + 1, date.getDate()]), query).toEqual(expected);
    }
    const dateMenu = vi.fn();
    const openDate = vi.fn();
    const { editor } = mount('<p><time datetime="2026-11-12">ignored</time><time datetime="bogus">ignored</time></p>', undefined, { dateMenu, openDate });
    const [valid, invalid] = Array.from(editor.view.dom.querySelectorAll<HTMLButtonElement>('.date-mention'));
    valid!.click();
    invalid!.click();
    expect(dateMenu).toHaveBeenCalledExactlyOnceWith(today, valid);
    expect(openDate).not.toHaveBeenCalled();
    expect(editor.getHTML()).toContain('datetime="bogus"');
    expect(invalid!.textContent).toBe('@bogus');
  });
});
