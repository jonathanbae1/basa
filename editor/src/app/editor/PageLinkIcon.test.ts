// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it } from 'vitest';
import { PageLink } from './PageLink';

let editor: Editor | undefined;
afterEach(() => { editor?.destroy(); editor = undefined; });

const content = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'pageLink', attrs: { id: 'p', label: 'Imported spec' } }] }] };

// the icon the chip of a link to page `p` draws, for a page whose icon is `icon`
function chipIcon(icon: string | null): Element | null {
  const element = document.createElement('div');
  document.body.append(element);
  editor = new Editor({
    element, content,
    extensions: [StarterKit.configure({ trailingNode: false }), PageLink.configure({ getTitle: () => 'Imported spec', getIcon: () => icon })],
  });
  return editor.view.dom.querySelector('a.page-link > .page-link-icon');
}

describe('the icon of a page link', () => {
  it.each([null, '', '📄', '📄\uFE0F'])('is the line icon for the page icon %j, drawn in the colour of the link', (icon) => {
    const drawn = chipIcon(icon)!;
    expect(drawn.tagName.toLowerCase()).toBe('svg');
    expect(drawn.getAttribute('stroke')).toBe('currentColor');
    expect(drawn.getAttribute('aria-hidden')).toBe('true');
    expect(drawn.textContent).toBe('');
  });

  it('is the emoji the page chose, when it chose one', () => {
    const drawn = chipIcon('📘')!;
    expect(drawn.tagName.toLowerCase()).not.toBe('svg');
    expect(drawn.getAttribute('aria-hidden')).toBe('true');
    expect(drawn.textContent + (drawn.getAttribute('alt') ?? '')).toContain('📘');
  });

  it('leaves the link in the document as it was written', () => {
    chipIcon('📄');
    expect(editor!.getJSON().content![0]!.content).toEqual([
      { type: 'pageLink', attrs: { id: 'p', label: 'Imported spec', target: null, anchor: null, alias: null, embed: null } },
    ]);
  });
});
