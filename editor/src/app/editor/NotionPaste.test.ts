import { describe, expect, it } from 'vitest';
import { looksLikeMarkdown, normalizeNotionCallouts } from './MarkdownPaste';

describe('pasting from Notion', () => {
  it('reads an aside on its own as Markdown', () => {
    expect(looksLikeMarkdown('<aside>\n💡 Tip\n\n</aside>')).toBe(true);
  });

  it('turns an indented callout into an aside with its icon and body', () => {
    const source = 'Before\n<callout icon="💡" color="gray_bg">\n\tFirst line\n\tSecond line\n</callout>\nAfter';
    expect(normalizeNotionCallouts(source)).toBe('Before\n<aside>\n💡 First line\nSecond line\n\n</aside>\nAfter');
  });

  it('leaves text without callouts alone', () => {
    expect(normalizeNotionCallouts('plain <b>text</b>')).toBe('plain <b>text</b>');
  });
});
