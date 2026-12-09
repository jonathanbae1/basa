// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { afterEach, expect, it, vi } from 'vitest';
import type { DocNode } from '../../core/model';
import { createExtensions } from './extensions';
import { titleHandoff } from './titleHandoff';

let editor: Editor | null = null;

afterEach(() => {
  editor?.destroy();
  editor = null;
});

function make(content: unknown, onExitTop: () => void): Editor {
  editor = new Editor({
    element: document.createElement('div'),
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
      titleHandoff(onExitTop),
    ],
    content: content as never,
  });
  return editor;
}

// presses a key the way the keyboard does, through the editor's keydown handlers
function press(target: Editor, key: string): boolean {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  return target.view.someProp('handleKeyDown', (handler) => handler(target.view, event)) ?? false;
}

const p = (text: string) => ({ type: 'paragraph', content: [{ type: 'text', text }] });

it('backspace at the start of the first line moves to the title and keeps the line', () => {
  const onExitTop = vi.fn();
  const target = make({ type: 'doc', content: [p('First line'), p('Second line')] }, onExitTop);
  target.commands.setTextSelection(1);
  expect(press(target, 'Backspace')).toBe(true);
  expect(onExitTop).toHaveBeenCalledTimes(1);
  expect((target.getJSON() as DocNode).content!.map((block) => block.content?.[0]?.text)).toEqual([
    'First line',
    'Second line',
  ]);
});

it('backspace inside the first line is left to the editor', () => {
  const onExitTop = vi.fn();
  const target = make({ type: 'doc', content: [p('First line')] }, onExitTop);
  target.commands.setTextSelection(3);
  press(target, 'Backspace');
  expect(onExitTop).not.toHaveBeenCalled();
});
