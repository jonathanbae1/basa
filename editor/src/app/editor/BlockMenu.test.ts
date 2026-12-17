// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { NodeSelection, TextSelection } from '@tiptap/pm/state';
import { act, createElement, useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DocNode } from '../../core/model';
import { getHost } from '../../host/EditorHost';
import { dateLocale } from '../i18n';
import { blockCounts, blockShortcuts } from './BlockActions';
import { blockMenuAt } from './BlockHandle';
import type { BlockMenuRequest } from './BlockHandle';
import { selectBlockRange } from './BlockSelect';
import { BlockMenu, TableGripMenu } from './EditorMenus';
import { createExtensions } from './extensions';

const p = (text: string) => ({ type: 'paragraph', content: text ? [{ type: 'text', text }] : [] });
const texts = (editor: Editor) => (editor.getJSON() as DocNode).content!.map((block) => block.content?.[0]?.text);

let editor: Editor;
let root: Root;
let container: HTMLDivElement;
const onClose = vi.fn();
const UPDATED_AT = Date.UTC(2026, 7, 7, 17, 56);

describe('the table grip menu', () => {
  it('disables removal of the sole row and inserts after the requested row', async () => {
    make([{ type: 'table', content: [{ type: 'tableRow', content: [{ type: 'tableHeader', content: [p('Title')] }] }] }]);
    await act(async () => {
      root.render(createElement(TableGripMenu, { editor, request: { axis: 'row', tablePos: 0, index: 0, rect: new DOMRect() }, onClose }));
    });
    expect(menus()[0]?.getAttribute('aria-label')).toBe('Row options');
    expect(item('Move up').disabled).toBe(true);
    expect(item('Delete row').disabled).toBe(true);
    act(() => item('Insert below').click());
    const table = editor.state.doc.firstChild!;
    expect(table.childCount).toBe(2);
    expect(table.child(1).firstChild?.type.name).toBe('tableCell');
    expect(editor.state.selection.$from.node(3)).toBe(table.child(1).firstChild);
  });
});

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  onClose.mockClear();
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  editor.destroy();
  container.remove();
  vi.restoreAllMocks();
});

function make(content: unknown[]): Editor {
  const element = document.createElement('div');
  container.append(element);
  editor = new Editor({
    element,
    extensions: [
      ...createExtensions({
        onBlockMenu: () => {},
        resolvePage: () => null,
        openTag: () => {},
        createChild: () => null,
        openDate: () => {},
        pages: () => [],
        createPage: () => null,
        renderEmbed: () => {},
      } as never),
      blockShortcuts(() => 'Page'),
    ],
    content: { type: 'doc', content } as never,
  });
  return editor;
}

// a right click on the block at this index, through the handler the editor's contextmenu event runs
function rightClick(index: number, init: MouseEventInit = {}): BlockMenuRequest | null {
  const target = editor.view.dom.children[index]!;
  let request: BlockMenuRequest | null = null;
  const listen = (event: Event) => {
    request = blockMenuAt(editor.view, event as MouseEvent);
  };
  target.addEventListener('contextmenu', listen);
  target.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 30, clientY: 40, ...init }));
  target.removeEventListener('contextmenu', listen);
  return request;
}

async function open(request: BlockMenuRequest, updatedAt: number | null = UPDATED_AT) {
  await act(async () => {
    root.render(createElement(BlockMenu, { editor, request, pageTitle: 'Page', updatedAt, onClose }));
  });
  // the menu is placed once its position is computed
  await act(async () => {});
}

const menus = () => Array.from(document.querySelectorAll<HTMLElement>('[role="menu"]'));
const items = (menu = menus()[0]!) => Array.from(menu.querySelectorAll<HTMLButtonElement>('button'));
const labelOf = (button: HTMLElement) => button.querySelector('.menu-label')?.textContent;
const item = (label: string, menu = menus()[0]!) => items(menu).find((button) => labelOf(button) === label)!;

function typeInSearch(value: string) {
  const input = document.querySelector<HTMLInputElement>('.menu-search')!;
  act(() => {
    // React tracks the value through the prototype setter, so the event is not seen as a no-op
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

const highlighted = () => document.querySelector<HTMLElement>('[role="menu"] [data-highlighted]');
// Base UI opens and closes a submenu after the pointer or the key, not in the same turn
const until = (check: () => void) => act(async () => { await vi.waitFor(check); });

function press(target: Element, init: KeyboardEventInit) {
  act(() => {
    target.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  });
}

// a shortcut through the editor's own key handlers, the way the keyboard reaches them
function shortcut(init: KeyboardEventInit): boolean {
  const mac = /Mac|iP(hone|[oa]d)/.test(navigator.platform);
  const event = new KeyboardEvent('keydown', { ctrlKey: !mac, metaKey: mac, bubbles: true, cancelable: true, ...init });
  return editor.view.someProp('handleKeyDown', (handler) => handler(editor.view, event)) ?? false;
}

describe('a right click on a block', () => {
  it('opens the block menu for the block under the pointer and picks that block', async () => {
    make([p('First'), p('Second'), p('Third')]);
    const request = rightClick(1)!;
    expect(request).not.toBeNull();
    const first = editor.state.doc.child(0).nodeSize;
    expect(request.pos).toBe(first);
    expect(editor.state.selection).toBeInstanceOf(NodeSelection);
    expect(editor.state.selection.from).toBe(first);
    expect(request.rect.x).toBe(30);
    expect(request.rect.y).toBe(40);

    await open(request);
    expect(menus()).toHaveLength(1);
    expect(menus()[0]!.getAttribute('aria-label')).toBe('Block options');
    expect(document.querySelector('.menu-section')?.textContent).toBe('Text');
  });

  it('is left to the system menu inside a link and inside picked words', () => {
    make([
      {
        type: 'paragraph',
        content: [
          { type: 'text', text: 'see ' },
          { type: 'text', text: 'the docs', marks: [{ type: 'link', attrs: { href: 'https://example.com' } }] },
        ],
      },
      p('Some words to pick'),
    ]);
    const link = editor.view.dom.querySelector('a')!;
    let onLink: BlockMenuRequest | null | undefined;
    const listen = (event: Event) => {
      onLink = blockMenuAt(editor.view, event as MouseEvent);
    };
    link.addEventListener('contextmenu', listen);
    link.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(onLink).toBeNull();

    // the pointer is at a position inside the words picked
    const second = editor.state.doc.child(0).nodeSize;
    editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, second + 2, second + 8)));
    vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: second + 4, inside: second });
    expect(rightClick(1)).toBeNull();
    // and outside them the block menu opens
    vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: second + 12, inside: second });
    expect(rightClick(1)).not.toBeNull();
  });

  it('acts on the blocks picked in the margin together when the pointer is among them', async () => {
    make([p('One'), p('Two'), p('Three')]);
    const second = editor.state.doc.child(0).nodeSize;
    const third = second + editor.state.doc.child(1).nodeSize;
    selectBlockRange(editor.view, { from: 0, to: third });
    const request = rightClick(1)!;
    expect(request.pos).toBe(second);
    await open(request);
    act(() => item('Duplicate').click());
    expect(texts(editor)).toEqual(['One', 'Two', 'One', 'Two', 'Three']);
  });

  it('does not open on a page that cannot be edited', () => {
    make([p('Locked')]);
    editor.setEditable(false);
    expect(rightClick(0)).toBeNull();
  });
});

describe('the block menu', () => {
  it('turns the selected list item into text without changing its siblings', async () => {
    make([{ type: 'bulletList', content: [
      { type: 'listItem', content: [p('First')] },
      { type: 'listItem', content: [p('Second')] },
    ] }]);
    const pos = 1;
    const before = editor.state.selection;
    editor.view.dispatch(editor.state.tr.setSelection(NodeSelection.create(editor.state.doc, pos)));
    await open({ pos, before, rect: new DOMRect() });
    const search = document.querySelector<HTMLInputElement>('.menu-search')!;
    press(search, { key: 'ArrowDown' });
    press(search, { key: 'ArrowRight' });
    await until(() => expect(menus()).toHaveLength(2));
    act(() => item('Text', menus()[1]!).click());
    expect(editor.getJSON().content).toMatchObject([
      { type: 'paragraph', content: [{ text: 'First' }] },
      { type: 'bulletList', content: [{ type: 'listItem', content: [{ content: [{ text: 'Second' }] }] }] },
    ]);
  });

  it('lists turn into and colour as submenus, then the block actions', async () => {
    make([p('Hello brave new world')]);
    await open(rightClick(0)!);
    const rows = items().map(labelOf);
    expect(rows).toEqual(['Turn into', 'Colour', 'Copy link to block', 'Duplicate', 'Move up', 'Move down', 'Delete']);
    expect(item('Turn into').getAttribute('aria-haspopup')).toBe('menu');
    expect(item('Colour').getAttribute('aria-haspopup')).toBe('menu');
    expect(item('Duplicate').querySelector('.menu-shortcut')?.textContent).toBe('Ctrl+D');
    expect(item('Delete').querySelector('.menu-shortcut')?.textContent).toBe('Del');
  });

  it('offers a link to a block that can be linked to', async () => {
    make([p('Linkable'), p('')]);
    await open(rightClick(0)!);
    expect(item('Copy link to block').querySelector('.menu-shortcut')?.textContent).toBe('Ctrl+L');
    act(() => root.render(null));
    editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, 1)));
    await open(rightClick(1)!);
    expect(items().map(labelOf)).not.toContain('Copy link to block');
  });

  it('opens a submenu on the right arrow, and the left arrow or Escape closes only that submenu', async () => {
    make([p('Hello')]);
    await open(rightClick(0)!);
    const search = document.querySelector<HTMLInputElement>('.menu-search')!;
    press(search, { key: 'ArrowDown' });
    expect(highlighted()).toBe(item('Turn into'));
    press(search, { key: 'ArrowRight' });
    await until(() => expect(menus()).toHaveLength(2));
    const sub = menus()[1]!;
    expect(sub.getAttribute('aria-label')).toBe('Turn into');
    expect(labelOf(items(sub)[0]!)).toBe('Text');
    await until(() => expect(document.activeElement).toBe(items(sub)[0]));

    press(items(sub)[0]!, { key: 'ArrowLeft' });
    await until(() => expect(menus()).toHaveLength(1));

    press(document.activeElement!, { key: 'ArrowRight' });
    await until(() => expect(menus()).toHaveLength(2));
    await until(() => expect(document.activeElement).toBe(items(menus()[1]!)[0]));
    press(document.activeElement!, { key: 'Escape' });
    await until(() => expect(menus()).toHaveLength(1));
    expect(onClose).not.toHaveBeenCalled();
    press(document.activeElement!, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('opens a submenu when the pointer enters its row, and closes it for another row', async () => {
    make([p('Hello')]);
    await open(rightClick(0)!);
    act(() => item('Colour').dispatchEvent(new MouseEvent('mousemove', { bubbles: true, clientX: 5, clientY: 5 })));
    await until(() => expect(menus()).toHaveLength(2));
    expect(menus()[1]!.getAttribute('aria-label')).toBe('Colour');
    act(() => item('Duplicate').dispatchEvent(new MouseEvent('mousemove', { bubbles: true, clientX: 6, clientY: 6 })));
    await until(() => expect(menus()).toHaveLength(1));
  });

  it('has a search field with focus that filters every action by label, submenus included', async () => {
    make([p('Hello')]);
    await open(rightClick(0)!);
    const search = document.querySelector<HTMLInputElement>('.menu-search')!;
    expect(search.placeholder).toBe('Search actions…');
    expect(document.activeElement).toBe(search);

    typeInSearch('heading 2');
    const found = items().map(labelOf);
    expect(found).toContain('Heading 2');
    expect(found).toContain('Toggle heading 2');
    expect(found).not.toContain('Duplicate');
    expect(found).not.toContain('Turn into');
    expect(item('Heading 2').querySelector('.menu-trail')?.textContent).toBe('Turn into');

    typeInSearch('grey');
    expect(items().map(labelOf)).toEqual(['Grey text', 'Grey highlight']);

    typeInSearch('nothing like this');
    expect(items()).toHaveLength(0);
    expect(document.querySelector('.menu-empty')?.textContent).toBe('No results');

    typeInSearch('');
    expect(items().map(labelOf)).toContain('Duplicate');
  });

  it('deletes the block on Backspace while the search field is empty, and edits the search once it has text', async () => {
    make([p('Hello'), p('World')]);
    await open(rightClick(0)!);
    typeInSearch('x');
    press(document.querySelector('.menu-search')!, { key: 'Backspace' });
    expect(texts(editor)).toEqual(['Hello', 'World']);
    typeInSearch('');
    press(document.querySelector('.menu-search')!, { key: 'Backspace' });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(texts(editor)).toEqual(['World']);
  });

  it('runs the first match on Return and an item on click', async () => {
    make([p('Hello'), p('World')]);
    await open(rightClick(0)!);
    typeInSearch('heading 2');
    press(document.querySelector('.menu-search')!, { key: 'Enter' });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect((editor.getJSON() as DocNode).content![0]).toMatchObject({ type: 'heading', attrs: { level: 2 } });

    act(() => root.render(null));
    await open(rightClick(1)!);
    act(() => item('Delete').click());
    expect(texts(editor)).toEqual(['Hello']);
  });

  it('moves the highlight through the items with the arrows while the search field keeps focus and the typing', async () => {
    make([p('Hello')]);
    await open(rightClick(0)!);
    const search = document.querySelector<HTMLInputElement>('.menu-search')!;
    press(search, { key: 'ArrowDown' });
    expect(highlighted()).toBe(item('Turn into'));
    press(search, { key: 'ArrowDown' });
    expect(highlighted()).toBe(item('Colour'));
    press(search, { key: 'ArrowUp' });
    expect(highlighted()).toBe(item('Turn into'));
    expect(document.activeElement).toBe(search);

    press(search, { key: 'd' });
    typeInSearch('d');
    expect(search.value).toBe('d');
    expect(document.activeElement).toBe(search);
    expect(items().map(labelOf)).toContain('Duplicate');
    expect(items().map(labelOf)).not.toContain('Move up');
  });

  // A block picked by the right click is a node selection, and a character typed over one replaces the block. A menu that
  // closes without an action has to leave a text selection in the block, so that the next key typed adds to it.
  describe.each([
    ['Escape', 'Escape'],
    ['a press outside', 'outside'],
  ] as const)('closing with %s', (_name, way) => {
    const heading = { type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'This week', marks: [{ type: 'textColor', attrs: { color: 'gray' } }] }] };

    async function closeMenu(before: number | null) {
      make([heading, p('World')]);
      // happy-dom focuses a contenteditable only when it has a tab index
      editor.view.dom.tabIndex = 0;
      editor.view.dom.focus();
      // the caret the page had when the menu was asked for: inside the block, or else in the block after it
      editor.commands.setTextSelection(before ?? 14);
      const request = rightClick(0)!;
      expect(editor.state.selection).toBeInstanceOf(NodeSelection);
      function Host() {
        const [shown, setShown] = useState(true);
        return shown ? createElement(BlockMenu, { editor, request, pageTitle: 'Page', updatedAt: UPDATED_AT, onClose: () => { onClose(); setShown(false); } }) : null;
      }
      // a root of its own: rendering into the container would clear the editor out of it
      const place = document.createElement('div');
      document.body.append(place);
      const menuRoot = createRoot(place);
      await act(async () => menuRoot.render(createElement(Host)));
      await act(async () => {});
      expect(document.activeElement).toBe(document.querySelector('.menu-search'));
      if (way === 'Escape') press(document.activeElement!, { key: 'Escape' });
      else await act(async () => void document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse', button: 0 })));
      await act(async () => {});
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(menus()).toHaveLength(0);
      act(() => menuRoot.unmount());
      place.remove();
    }

    // the character typed, through ProseMirror's own text input handling, as the browser's typing reaches it
    const type = (text: string) => {
      const { from, to } = editor.state.selection;
      const handled = editor.view.someProp('handleTextInput', (handler) => handler(editor.view, from, to, text, () => editor.state.tr.insertText(text, from, to)));
      if (!handled) editor.view.dispatch(editor.state.tr.insertText(text, from, to));
    };
    const first = () => (editor.getJSON() as DocNode).content![0]!;

    it('puts the caret at the end of the block and a typed character joins its text', async () => {
      await closeMenu(null);
      expect(document.activeElement).toBe(editor.view.dom);
      expect(editor.state.selection).toBeInstanceOf(TextSelection);
      expect(editor.state.selection.empty).toBe(true);
      expect(editor.state.selection.from).toBe(1 + 'This week'.length);
      type('Z');
      expect(first()).toMatchObject({ type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'This weekZ', marks: [{ type: 'textColor', attrs: { color: 'gray' } }] }] });
      expect(texts(editor)).toEqual(['This weekZ', 'World']);
    });

    it('goes back to the caret the page had inside the block', async () => {
      await closeMenu(4);
      expect(editor.state.selection).toBeInstanceOf(TextSelection);
      expect(editor.state.selection.from).toBe(4);
      type('Z');
      expect(first()).toMatchObject({ type: 'heading', attrs: { level: 2 } });
      expect(texts(editor)).toEqual(['ThiZs week', 'World']);
    });
  });

  it('colours the whole block from the colour submenu and keeps the block picked', async () => {
    make([p('Hello brave'), p('World')]);
    await open(rightClick(0)!);
    typeInSearch('grey text');
    act(() => item('Grey text').click());
    const first = (editor.getJSON() as DocNode).content![0]!;
    expect(first.content![0]!.marks).toEqual([{ type: 'textColor', attrs: { color: 'gray' } }]);
    expect((editor.getJSON() as DocNode).content![1]!.content![0]!.marks).toBeUndefined();
    expect(editor.state.selection).toBeInstanceOf(NodeSelection);
  });

  it('names the kind of the block in its heading', async () => {
    make([{ type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'Title' }] }]);
    await open(rightClick(0)!);
    expect(document.querySelector('.menu-section')?.textContent).toBe('Heading 2');
  });

  it('uses the slash title for the callout heading, separately from its action labels', async () => {
    make([{ type: 'callout', attrs: { tone: 'note' }, content: [p('Note text')] }]);
    await open(rightClick(0)!, null);
    expect(document.querySelector('.menu-section')?.textContent).toBe('Callout');
    expect(item('Note')).toBeDefined();
    expect(item('Change icon')).toBeDefined();
  });

  it('ends with when the page was last edited and the words and characters of the block', async () => {
    make([p('Hello brave new world'), p('one')]);
    await open(rightClick(0)!);
    const footer = Array.from(document.querySelectorAll('.menu-footer > div')).map((line) => line.textContent);
    const edited = new Date(UPDATED_AT).toLocaleString(dateLocale(), { dateStyle: 'medium', timeStyle: 'short' });
    expect(footer).toEqual(['Last edited', edited, '4 words, 21 characters']);
  });

  it('counts two adjacent list textblocks without treating their boundary as a character', async () => {
    make([{ type: 'bulletList', content: ['one', 'two'].map((word) => ({ type: 'listItem', content: [p(word)] })) }]);
    await open(rightClick(0)!, null);
    expect(Array.from(document.querySelectorAll('.menu-footer > div'), (line) => line.textContent))
      .toEqual(['2 words, 6 characters']);
  });

  it('leaves out the edit date when the index does not know it, and counts one word in the singular', async () => {
    make([p('one')]);
    await open(rightClick(0)!, null);
    expect(Array.from(document.querySelectorAll('.menu-footer > div')).map((line) => line.textContent)).toEqual([
      '1 word, 3 characters',
    ]);
  });
});

describe('block counts', () => {
  it('count words by whitespace and characters by code point, over every picked block', () => {
    make([p('한국어 문장 😀'), p('two words'), p('')]);
    const first = editor.state.doc.child(0).nodeSize;
    expect(blockCounts(editor, 0, null)).toEqual({ words: 3, characters: 8 });
    const range = { from: 0, to: first + editor.state.doc.child(1).nodeSize };
    expect(blockCounts(editor, 0, range)).toEqual({ words: 5, characters: 17 });
    expect(blockCounts(editor, range.to, null)).toEqual({ words: 0, characters: 0 });
  });
});

describe('the keys the menu shows', () => {
  it('Mod-D duplicates the block the caret is in', () => {
    make([p('First'), p('Second')]);
    editor.commands.setTextSelection(editor.state.doc.child(0).nodeSize + 3);
    expect(shortcut({ key: 'd' })).toBe(true);
    expect(texts(editor)).toEqual(['First', 'Second', 'Second']);
  });

  it('Mod-D duplicates the blocks picked in the margin and a block picked by right click', async () => {
    make([p('One'), p('Two'), p('Three')]);
    const second = editor.state.doc.child(0).nodeSize;
    selectBlockRange(editor.view, { from: 0, to: second + editor.state.doc.child(1).nodeSize });
    shortcut({ key: 'd' });
    expect(texts(editor)).toEqual(['One', 'Two', 'One', 'Two', 'Three']);

    editor.commands.setContent({ type: 'doc', content: [p('A'), p('B')] });
    const request = rightClick(1)!;
    expect(request.pos).toBeGreaterThan(0);
    shortcut({ key: 'd' });
    expect(texts(editor)).toEqual(['A', 'B', 'B']);
  });

  it('Mod-Ctrl-L copies the link to the block and leaves a block without words alone', () => {
    const copy = vi.spyOn(getHost(), 'copyText').mockResolvedValue(true);
    vi.spyOn(getHost(), 'toast').mockImplementation(() => {});
    make([p('Linkable'), p('')]);
    editor.commands.setTextSelection(3);
    expect(shortcut({ key: 'l', ctrlKey: true })).toBe(true);
    expect(copy).toHaveBeenCalledExactlyOnceWith(expect.stringMatching(/^\[\[Page#\^[a-z0-9]+\]\]$/));
    editor.commands.setTextSelection(editor.state.doc.child(0).nodeSize + 1);
    expect(shortcut({ key: 'l', ctrlKey: true })).toBe(false);
  });

  it.each(['Backspace', 'Delete'])('%s removes a block picked by right click', (key) => {
    make([p('Keep'), p('Drop')]);
    rightClick(1);
    expect(shortcut({ key, ctrlKey: false, metaKey: false })).toBe(true);
    expect(texts(editor)).toEqual(['Keep']);
  });
});
