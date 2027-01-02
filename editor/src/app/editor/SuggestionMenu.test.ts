// @vitest-environment happy-dom
import { Editor, type JSONContent } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import type { SuggestionProps } from '@tiptap/suggestion';
import { act, createElement, createRef } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SlashCommand } from './SlashCommand';
import { renderSuggestion, SuggestionMenu, type MenuItem, type SuggestionMenuHandle } from './SuggestionMenu';

let root: Root;
let mount: HTMLElement;
let editor: Editor | undefined;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mount = document.createElement('div');
  document.body.append(mount);
  root = createRoot(mount);
});
afterEach(() => {
  act(() => { editor?.destroy(); root.unmount(); });
  editor = undefined;
  mount.remove();
});

const rows = () => Array.from(document.querySelectorAll<HTMLButtonElement>('.suggestion-item'));
const active = () => document.querySelector('.suggestion-item[aria-selected=true] .suggestion-title')?.textContent;
const sections = () => Array.from(document.querySelectorAll('.suggestion-section'), (item) => item.textContent);

it('routes keyboard and pointer to the right row, with independent sections and identity-based reset', () => {
  const ref = createRef<SuggestionMenuHandle>();
  const onSelect = vi.fn();
  const items: MenuItem[] = [
    { id: 'a', title: 'Alpha', section: 'One', description: 'Desc', emoji: '🙂', hint: '?' },
    { id: 'b', title: 'Beta', section: 'One' },
    { id: 'c', title: 'Gamma' },
    { id: 'd', title: 'Delta', section: 'One' },
    { id: 'e', title: 'Epsilon', section: 'Two' },
  ];
  const show = (list: MenuItem[], action: string, emptyText = 'No matches') => act(() => root.render(
    createElement(SuggestionMenu, { items: list, ref, onSelect, emptyText, label: 'Examples', action }),
  ));
  const key = (key: string) => {
    const event = new KeyboardEvent('keydown', { key, cancelable: true });
    let handled: boolean | undefined;
    act(() => { handled = ref.current?.onKeyDown(event); });
    expect(event.defaultPrevented).toBe(false);
    return handled;
  };
  show(items, 'insert');
  expect(sections()).toEqual(['One', 'One', 'Two']);
  expect(rows()[0]!.textContent).toBe('🙂AlphaDesc?');
  expect(rows()[1]!.textContent).toBe('Beta');
  expect(key('ArrowUp')).toBe(true);
  expect(active()).toBe('Epsilon');
  expect(key('ArrowDown')).toBe(true);
  expect(key('ArrowDown')).toBe(true);
  expect(active()).toBe('Beta');
  show(items, 'weird');
  expect(active()).toBe('Beta');
  expect(document.querySelector('.suggestion-footer')?.textContent).toContain('↵ to weird');
  expect(key('Tab')).toBe(true);
  expect(onSelect).toHaveBeenLastCalledWith(items[1]);
  show([...items], 'choose');
  expect(active()).toBe('Alpha');
  const delta = rows()[3]!;
  const mouseDown = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
  act(() => delta.dispatchEvent(mouseDown));
  expect(mouseDown.defaultPrevented).toBe(true);
  expect(onSelect).toHaveBeenCalledTimes(1);
  act(() => delta.click());
  expect(onSelect).toHaveBeenLastCalledWith(items[3]);
  act(() => delta.dispatchEvent(new MouseEvent('mousemove', { bubbles: true })));
  expect(active()).toBe('Delta');
  expect(key('Enter')).toBe(true);
  expect(onSelect).toHaveBeenCalledTimes(3);
  expect(key('Home')).toBe(false);
  show([], 'choose');
  expect(document.querySelector('.suggestion-empty')?.textContent).toBe('No matches');
  expect(document.querySelector('.suggestion-footer')).toBeNull();
  expect(key('Enter')).toBe(false);
  show([], 'choose', '');
  expect(document.querySelector('[role=listbox]')).toBeNull();
});

function start(content: string | JSONContent = '<p></p>') {
  editor = new Editor({ element: mount, content, extensions: [StarterKit.configure({ trailingNode: false }), SlashCommand] });
  editor.view.focus();
  editor.commands.setTextSelection(editor.state.doc.content.size - 1);
  return editor;
}

function press(key: string) {
  act(() => editor!.view.dom.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
}

it('opens on a populated update with no anchor, uses the latest command, and stays detached after Escape', () => {
  const live = start();
  const renderer = renderSuggestion('Choose a page', '', 'link')();
  const firstCommand = vi.fn();
  const nextCommand = vi.fn();
  const range = { from: 1, to: 1 };
  const props: SuggestionProps<MenuItem, MenuItem> = {
    editor: live, items: [], range, text: '', query: '', command: firstCommand,
    decorationNode: null, clientRect: () => null, placement: 'bottom-start',
    offset: { mainAxis: 6, crossAxis: 0 }, flip: true,
    floatingUi: { placement: 'bottom-start', strategy: 'fixed', middleware: [] },
    mount: () => { throw new Error('This renderer owns its standalone layer'); },
    loading: true,
  };
  const choice = { id: 'page', title: 'Plan' };
  const update = { ...props, items: [choice], command: nextCommand, loading: false };
  const key = (key: string) => renderer.onKeyDown({ view: live.view, event: new KeyboardEvent('keydown', { key }), range });
  try {
    act(() => renderer.onStart(props));
    // the list is drawn by the popover in the body of the page, and its React root has a node of its own
    const layer = document.body.querySelector('.react-renderer');
    expect(layer?.parentElement).toBe(document.body);
    expect(document.querySelector('[role=listbox]')).toBeNull();
    act(() => renderer.onUpdate(update));
    expect(active()).toBe('Plan');
    expect(document.querySelector('[role=listbox]')?.closest('.suggestion-layer')).not.toBeNull();
    expect(document.querySelector('[role=listbox]')?.closest('.tiptap')).toBeNull();
    act(() => { expect(key('Enter')).toBe(true); });
    expect(nextCommand).toHaveBeenCalledWith(choice);
    expect(firstCommand).not.toHaveBeenCalled();
    expect(layer?.isConnected).toBe(true);
    act(() => { expect(key('Escape')).toBe(true); });
    act(() => renderer.onUpdate(update));
    expect(document.body.querySelector('.react-renderer')).toBeNull();
    expect(document.querySelector('[role=listbox]')).toBeNull();
    expect(key('Enter')).toBe(false);
  } finally {
    act(() => renderer.onExit());
  }
});

const title = (row: HTMLButtonElement) => row.querySelector('.suggestion-title')?.textContent;

describe('the slash suggestion adapter', () => {
  it('does not open when the caret enters an existing slash paragraph', async () => {
    const live = start('<p>/heading</p><p>Next</p>');
    await act(async () => { live.commands.setTextSelection(2); });
    expect(document.querySelector('[role=listbox]')).toBeNull();
    expect(live.view.dom.querySelector('.suggestion')).toBeNull();
  });

  it('renders the observed blank groups and converts the live range selected by Tab', async () => {
    const live = start({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'prefix ' }] }] });
    await act(async () => { live.commands.insertContent('/'); });
    expect(rows()).toHaveLength(47);
    expect(sections()).toEqual(['Basic blocks', 'Media', 'Layout', 'Pages and data', 'Maths and diagrams', 'Charts and cards']);
    expect(title(rows()[22]!)).toBe('Image');
    expect(document.querySelector('.suggestion-menu')?.closest('.suggestion-layer')).not.toBeNull();
    expect(document.querySelector('.suggestion-menu')?.closest('.tiptap')).toBeNull();
    await act(async () => { live.commands.insertContent('héad'); });
    expect(rows()).toHaveLength(13);
    expect(sections()).toEqual([]);
    expect(active()).toBe('Heading 1');
    press('ArrowDown');
    expect(active()).toBe('Heading 2');
    press('Tab');
    expect(live.getJSON().content?.[0]).toMatchObject({
      type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'prefix ' }],
    });
    expect(rows()).toHaveLength(0);
  });

  it('keeps the empty menu for a query containing slashes and does not reopen after Escape', async () => {
    const live = start();
    await act(async () => { live.commands.insertContent('//'); });
    expect(document.querySelector('.suggestion-empty')?.textContent).toBe('No matching blocks');
    press('Escape');
    expect(live.getText()).toBe('//');
    await act(async () => { live.commands.insertContent('still dismissed'); });
    expect(document.querySelector('[role=listbox]')).toBeNull();
  });

  it.each(['<p>ab</p>', '<p>ab\u00a0</p>', '<pre><code>ab</code></pre>'])('does not open from %s', async (content) => {
    const live = start(content);
    await act(async () => { live.commands.insertContent('/'); });
    expect(document.querySelector('[role=listbox]')).toBeNull();
  });
});
