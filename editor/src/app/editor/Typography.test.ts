// @vitest-environment happy-dom
import { Editor, type JSONContent } from '@tiptap/core';
import { afterEach, describe, expect, it } from 'vitest';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { DEFAULT_PREFERENCES } from '../../host/preferences';
import { createExtensions } from './extensions';

const originalHost = getHost();
const open: Editor[] = [];

afterEach(() => {
  for (const editor of open.splice(0)) editor.destroy();
  document.body.replaceChildren();
  setHost(originalHost);
});

function setTypography(on: boolean): void {
  setHost({ ...originalHost, getPreferences: () => ({ ...DEFAULT_PREFERENCES, typography: on }) } as unknown as EditorHost);
}

const text = (value: string, marks?: { type: string }[]): JSONContent => ({ type: 'text', text: value, ...(marks ? { marks } : {}) });
const para = (...content: JSONContent[]): JSONContent => ({ type: 'paragraph', content });

function mount(...content: JSONContent[]): Editor {
  const element = document.createElement('div');
  document.body.append(element);
  const editor = new Editor({
    element,
    extensions: createExtensions({
      onBlockMenu: () => {}, resolvePage: () => null, openTag: () => {}, createChild: () => null,
      openDate: () => {}, pages: () => [], createPage: () => null, renderEmbed: () => {},
    } as never),
    content: { type: 'doc', content },
  });
  open.push(editor);
  return editor;
}

// keystrokes reach the input rules through the text-input hook, as a browser's typing does
function type(editor: Editor, keys: string): void {
  const { view } = editor;
  for (const key of keys) {
    const { from, to } = view.state.selection;
    const handled = view.someProp('handleTextInput', (handler) => handler(view, from, to, key, () => view.state.tr.insertText(key, from, to)));
    if (!handled) view.dispatch(view.state.tr.insertText(key, from, to));
  }
}

function press(editor: Editor, key: string): boolean {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  return editor.view.someProp('handleKeyDown', (handler) => handler(editor.view, event)) ?? false;
}

const paragraphText = (editor: Editor): string => editor.state.doc.child(0).textContent;

describe('Typography', () => {
  it.each([
    ['->', '→'],
    ['<-', '←'],
    ['<->', '↔'],
    ['=>', '⇒'],
    ['...', '…'],
    ['-- ', '— '],
  ])('replaces %s with %s', (keys, expected) => {
    const editor = mount(para());
    type(editor, keys);
    expect(paragraphText(editor)).toBe(expected);
  });

  it('leaves two dashes until a space follows', () => {
    const editor = mount(para());
    type(editor, '--');
    expect(paragraphText(editor)).toBe('--');
    type(editor, ' ');
    expect(paragraphText(editor)).toBe('— ');
  });

  it('makes a divider for three dashes and a space', () => {
    const editor = mount(para());
    type(editor, '--- ');
    expect(editor.getJSON().content?.map((node) => node.type)).toContain('horizontalRule');
    expect(editor.state.doc.textContent).not.toContain('—');
  });

  it('replaces nothing inside a code block', () => {
    const editor = mount({ type: 'codeBlock' });
    editor.commands.setTextSelection(2);
    type(editor, '->');
    expect(editor.state.doc.textContent).toBe('->');
  });

  it('replaces nothing inside inline code', () => {
    const editor = mount(para(text('x', [{ type: 'code' }])));
    editor.commands.setTextSelection(2);
    type(editor, '->');
    expect(paragraphText(editor)).toBe('x->');
  });

  it('undoes a replacement on Backspace right after it', () => {
    const editor = mount(para());
    type(editor, '->');
    expect(paragraphText(editor)).toBe('→');
    expect(press(editor, 'Backspace')).toBe(true);
    expect(paragraphText(editor)).toBe('->');
  });

  it('does nothing while a composition is open', () => {
    const editor = mount(para());
    editor.view.dom.dispatchEvent(new Event('compositionstart'));
    type(editor, '->');
    expect(paragraphText(editor)).toBe('->');
  });

  it('reads the preference on each keystroke, so turning it off needs no reload', () => {
    const editor = mount(para());
    setTypography(false);
    type(editor, '->');
    expect(paragraphText(editor)).toBe('->');
    setTypography(true);
    type(editor, '<-');
    expect(paragraphText(editor)).toBe('->←');
  });

  it('is on by default', () => {
    expect(DEFAULT_PREFERENCES.typography).toBe(true);
  });
});
