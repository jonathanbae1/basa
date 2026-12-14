// @vitest-environment happy-dom
import { Editor, type JSONContent } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it } from 'vitest';
import { Image } from './Media';

let editor: Editor;
afterEach(() => editor?.destroy());

const image = { type: 'image', attrs: { src: 'https://example.com/a.png', alt: 'A' } };
function make(content: object) {
  editor = new Editor({ element: document.createElement('div'), extensions: [StarterKit.configure({ trailingNode: false }), Image], content });
  return editor;
}

describe('image figures', () => {
  it('loads a remote image only on request and offers a retry without losing the caption', () => {
    const target = make({ type: 'doc', content: [image] });
    const dom = target.view.dom;
    const img = dom.querySelector('img')!;
    expect(img.hasAttribute('src')).toBe(false);
    dom.querySelector('button')!.click();
    expect(img.src).toBe(image.attrs.src);
    img.dispatchEvent(new Event('error'));
    expect(dom.querySelector('[role=status]')?.textContent).toContain('Retry');
    expect(dom.querySelector('[role=status]')?.textContent).not.toContain(image.attrs.src);
    dom.querySelector('button')!.click();
    img.dispatchEvent(new Event('load'));
    expect(dom.querySelector('[role=status]')).toBeNull();
    expect(img.alt).toBe('A');
    expect(target.getJSON().content?.[0]?.attrs?.src).toBe(image.attrs.src);
  });

  it('round-trips a figure with inline formatted caption through HTML', () => {
    const target = make({ type: 'doc', content: [{ type: 'figure', attrs: { align: 'right' }, content: [image, {
      type: 'figcaption', content: [{ type: 'text', text: 'bold', marks: [{ type: 'bold' }] }, { type: 'text', text: ' caption' }],
    }] }] });
    const before = target.getJSON();
    const html = target.getHTML();
    expect(html).toContain('<figcaption>');
    expect(html).toContain('data-align="right"');
    target.commands.setContent(html);
    expect(target.getJSON()).toEqual(before);
  });

  it('wraps a selected image, updates alignment, and edits its caption', () => {
    const target = make({ type: 'doc', content: [image] });
    target.commands.setNodeSelection(0);
    expect(target.commands.setImageAlign('left')).toBe(true);
    expect(target.getJSON().content?.[0]?.attrs?.align).toBe('left');
    target.commands.setNodeSelection(1);
    expect(target.commands.addCaption()).toBe(true);
    target.commands.insertContent('Hello');
    expect((target.getJSON() as JSONContent).content?.[0]?.content?.[1]?.content?.[0]?.text).toBe('Hello');
    expect(target.commands.setImageAlign('center')).toBe(true);
    expect(target.getJSON().content?.[0]?.attrs?.align).toBe('center');
  });

  it('adds an editable caption to a bare image without changing the image', () => {
    const target = make({ type: 'doc', content: [image] });
    target.commands.setNodeSelection(0);
    expect(target.commands.addCaption()).toBe(true);
    target.commands.insertContent('Caption');
    const figure = (target.getJSON() as JSONContent).content?.[0];
    expect(figure?.attrs?.align).toBeNull();
    expect(figure?.content?.[0]?.attrs?.src).toBe(image.attrs.src);
    expect(figure?.content?.[1]?.content?.[0]?.text).toBe('Caption');
  });

  it('does not act on unrelated text and leaves bare images alone', () => {
    const target = make({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'text' }] }, image] });
    target.commands.setTextSelection(1);
    expect(target.commands.addCaption()).toBe(false);
    expect(target.commands.setImageAlign('right')).toBe(false);
    expect(target.getJSON().content?.[1]?.type).toBe('image');
  });
});
