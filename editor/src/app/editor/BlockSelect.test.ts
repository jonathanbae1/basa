// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, expect, it, vi } from 'vitest';
import { BlockSelect } from './BlockSelect';

let editor: Editor | null = null;
afterEach(() => { editor?.destroy(); editor = null; document.body.replaceChildren(); });

/** A page 600px wide: the title ends at 100, the text runs from 130 to 400. */
function page(kind = '') {
  document.body.innerHTML = `<div class="page-scroll"><article class="page ${kind}"><h1 class="page-title-heading">T</h1><div id="body"></div></article></div>`;
  editor = new Editor({
    element: document.querySelector('#body')!,
    content: '<p>First</p><p>Last</p>',
    extensions: [StarterKit.configure({ trailingNode: false }), BlockSelect],
  });
  vi.spyOn(editor.view.dom, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 130, 600, 270));
  vi.spyOn(document.querySelector('h1')!, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 60, 600, 40));
  editor.commands.setTextSelection(9);
  return editor;
}

function press(clientY: number, selector = 'article') {
  const event = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0, clientX: 300, clientY });
  document.querySelector(selector)!.dispatchEvent(event);
  return event.defaultPrevented;
}

it('starts typing at the top after a press between the title and the text', () => {
  const view = page();
  expect(press(115)).toBe(true);
  view.commands.insertContent('x');
  expect(view.getText({ blockSeparator: '|' })).toBe('xFirst|Last');
});

it('starts typing on a new last line after a press under the text', () => {
  const view = page();
  expect(press(450)).toBe(true);
  view.commands.insertContent('x');
  expect(view.getText({ blockSeparator: '|' })).toBe('First|Last|x');
});

it('leaves presses above or on the title, and on a database page, alone', () => {
  page();
  expect(press(20)).toBe(false);
  expect(press(80, 'h1')).toBe(false);
  editor!.destroy();
  const database = page('page-database');
  expect(press(450)).toBe(false);
  expect(database.getText({ blockSeparator: '|' })).toBe('First|Last');
});
