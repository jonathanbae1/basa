// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { fallbackPageIcon, ownIcon } from './ownIcon';

describe('ownIcon', () => {
  it.each(['😀', '📘', '❤️', '👍🏽', '🇰🇷', 'Hi'])('keeps %s, which a page chose for itself', (icon) => {
    expect(ownIcon(icon)).toBe(icon);
  });

  it.each([null, undefined, '', '   '])('takes %j for no icon', (icon) => {
    expect(ownIcon(icon)).toBeNull();
  });

  it('takes the document emoji of an imported page for no icon, with or without its emoji selector', () => {
    expect(ownIcon('📄')).toBeNull();
    expect(ownIcon('📄\uFE0F')).toBeNull();
    expect(ownIcon(' 📄 ')).toBeNull();
  });

  it('leaves other documents and pages alone, since only the one Notion adds is meant', () => {
    for (const icon of ['📃', '📑', '📝', '📄📄']) expect(ownIcon(icon), icon).toBe(icon);
  });
});

describe('fallbackPageIcon', () => {
  it('draws the line icon in the colour of the text around it', () => {
    const svg = fallbackPageIcon();
    expect(svg.namespaceURI).toBe('http://www.w3.org/2000/svg');
    expect(svg.getAttribute('stroke')).toBe('currentColor');
    expect(svg.getAttribute('fill')).toBe('none');
    expect(svg.querySelectorAll('path')).toHaveLength(5);
  });
});
