import { afterEach, describe, expect, it } from 'vitest';
import { newId, newPageId } from './files';
import { applyMirror } from './mirror';

// FORMAT ID-2: 12 random bytes in base64url without padding, 16 characters that ID-1 accepts
const PAGE_ID = /^[A-Za-z0-9_-]{16}$/;

afterEach(() => applyMirror([]));

describe('newId', () => {
  it('makes the 16-character URL-safe id of the vault', () => {
    for (let i = 0; i < 200; i++) expect(newId()).toMatch(PAGE_ID);
  });

  it('is not a UUID, the 36-character id the editor used to mint beside the vault\'s own', () => {
    expect(newId()).not.toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-/);
    expect(crypto.randomUUID()).not.toMatch(PAGE_ID);
  });

  it('does not repeat', () => {
    expect(new Set(Array.from({ length: 1000 }, () => newId())).size).toBe(1000);
  });

  it('encodes the bytes it draws as base64url without padding', () => {
    const real = crypto.getRandomValues.bind(crypto);
    // 0xfb 0xff 0xbe is "-_--" in base64url ("+/++" in base64), so both substitutions and no "=" show
    crypto.getRandomValues = ((array: Uint8Array) => {
      array.set([0xfb, 0xff, 0xbe, 0, 0, 0, 0xff, 0xff, 0xff, 1, 2, 3]);
      return array;
    }) as typeof crypto.getRandomValues;
    try {
      expect(newId()).toBe('-_--AAAA____AQID');
    } finally {
      crypto.getRandomValues = real;
    }
  });
});

describe('newPageId', () => {
  it('is a newId that no page of the index has', () => {
    const real = crypto.getRandomValues.bind(crypto);
    let draws = 0;
    // the first draw is the id of a page that exists
    crypto.getRandomValues = ((array: Uint8Array) => {
      if (draws++ === 0) array.fill(0);
      else real(array as never);
      return array;
    }) as typeof crypto.getRandomValues;
    try {
      applyMirror([{ id: 'AAAAAAAAAAAAAAAA', path: 'a.md', title: 'A', icon: null, parent: null }] as unknown as Parameters<typeof applyMirror>[0]);
      const id = newPageId();
      expect(id).toMatch(PAGE_ID);
      expect(id).not.toBe('AAAAAAAAAAAAAAAA');
      expect(draws).toBe(2);
    } finally {
      crypto.getRandomValues = real;
    }
  });
});
