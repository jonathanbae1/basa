import { describe, expect, it } from 'vitest';
import { basaPageLink, parseBasaPageLink } from './BasaLink';

describe('basa page links', () => {
  it('round-trips a page id and a block anchor', () => {
    expect(basaPageLink('k3f9', null)).toBe('basa://page/k3f9');
    const link = basaPageLink('k3f9', '^a b');
    expect(parseBasaPageLink(link)).toEqual({ id: 'k3f9', anchor: '^a b' });
  });

  it('ignores other addresses', () => {
    for (const href of ['https://ex.test/page/k3f9', 'basa://files/a.png', 'basa://page/', '[[x]]']) {
      expect(parseBasaPageLink(href), href).toBeNull();
    }
  });
});
