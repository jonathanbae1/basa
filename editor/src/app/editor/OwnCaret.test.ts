// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { OwnCaret, paintsTallCaret } from './OwnCaret';

let editor: Editor | undefined;
afterEach(() => {
  editor?.destroy();
  editor = undefined;
  vi.restoreAllMocks();
});

// happy-dom has neither layout nor focus: the lines are stubbed, one 20px box per side of the position
function mount(box: (side: number) => { top: number; bottom: number }) {
  const element = document.createElement('div');
  document.body.append(element);
  editor = new Editor({
    element,
    content: { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'hello world' }] }] },
    extensions: [StarterKit.configure({ trailingNode: false }), OwnCaret.configure({ enabled: true })],
  });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.spyOn(editor.view, 'hasFocus').mockReturnValue(true);
  vi.spyOn(editor.view, 'coordsAtPos').mockImplementation((_pos, side = 1) => ({ left: 40, right: 40, ...box(side) }));
  return { editor, element, bar: element.querySelector('.own-caret')! };
}

describe('paintsTallCaret', () => {
  it('is WebKit without Chromium, whose user agent also says AppleWebKit', () => {
    const safari = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15';
    const edge = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0';
    expect(paintsTallCaret(safari)).toBe(true);
    expect(paintsTallCaret(edge)).toBe(false);
    expect(paintsTallCaret('Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0')).toBe(false);
  });
});

describe('OwnCaret', () => {
  it('draws the bar for a collapsed selection and hides the native caret with it', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    expect(bar.classList.contains('is-visible')).toBe(true);
    expect((bar as HTMLElement).style.height).toBe('20px');
    expect(element.classList.contains('has-own-caret')).toBe(true);
  });

  it('is not drawn for a range, so that the selection shows alone', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    editor.commands.setTextSelection({ from: 2, to: 6 });
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
  });

  it('gives the caret back to the browser while a composition is open', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    editor.view.dom.dispatchEvent(new Event('compositionstart'));
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
    editor.view.dom.dispatchEvent(new Event('compositionend'));
    expect(bar.classList.contains('is-visible')).toBe(true);
  });

  it('leaves a soft wrap to the native caret, as the DOM cannot say which line the browser shows it on', () => {
    const { editor, element, bar } = mount(side => (side < 0 ? { top: 10, bottom: 30 } : { top: 38, bottom: 58 }));
    editor.commands.setTextSelection(4);
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
  });

  it('removes the bar with the editor', () => {
    const { editor, element } = mount(() => ({ top: 10, bottom: 30 }));
    editor.destroy();
    expect(element.querySelector('.own-caret')).toBeNull();
  });
});
