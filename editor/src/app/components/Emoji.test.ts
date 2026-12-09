// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, createElement, render } from './database/testkit';

afterEach(() => {
  cleanup();
  vi.doUnmock('virtual:basa-emoji');
  vi.resetModules();
});

// the keys of an emoji, whichever the build ships images for
async function load(files: string[]) {
  vi.resetModules();
  vi.doMock('virtual:basa-emoji', () => ({ EMOJI_FILES: new Set(files) }));
  return await import('./Emoji');
}

describe('emojiSrc', () => {
  it.each([
    ['😀', '1f600'],
    ['❤️', '2764-fe0f'],
    ['❤', '2764'],
    ['👍🏽', '1f44d-1f3fd'],
    ['🇰🇷', '1f1f0-1f1f7'],
    ['👨‍👩‍👧', '1f468-200d-1f469-200d-1f467'],
    ['1️⃣', '31-fe0f-20e3'],
    ['A', '41'],
    ['', ''],
  ])('names %s by the code points %s, none dropped or normalised', async (emoji, key) => {
    const { emojiSrc } = await load([key]);
    expect(emojiSrc(emoji)).toBe(`./emoji/${key}.webp`);
  });

  it('has no source for an emoji the build has no image of', async () => {
    const { emojiSrc } = await load(['1f600']);
    expect(emojiSrc('😃')).toBeNull();
    expect(emojiSrc('❤️')).toBeNull();
  });
});

describe('Emoji', () => {
  it('draws an image when there is one, with the class after the fixed one', async () => {
    const { Emoji } = await load(['1f600']);
    const container = await render(createElement(Emoji, { emoji: '😀', className: 'db-card-icon' }));
    const image = container.querySelector('img')!;
    expect(image.className).toBe('emoji-img db-card-icon');
    expect(image.getAttribute('alt')).toBe('😀');
    expect(image.getAttribute('draggable')).toBe('false');
    expect(image.getAttribute('loading')).toBe('lazy');
    expect(image.getAttribute('decoding')).toBe('async');
    expect(image.getAttribute('src')).toBe('./emoji/1f600.webp');
  });

  it('draws the text when there is none, and any string is drawn', async () => {
    const { Emoji } = await load([]);
    const container = await render(createElement('div', null, createElement(Emoji, { emoji: '😀' }), createElement(Emoji, { emoji: 'Hi', className: 'x' })));
    expect([...container.querySelectorAll('span')].map((span) => [span.className, span.textContent])).toEqual([
      ['emoji-text', '😀'],
      ['emoji-text x', 'Hi'],
    ]);
  });
});

describe('emojiElement', () => {
  it('makes a new image or text element for a node view', async () => {
    const { emojiElement } = await load(['41']);
    const image = emojiElement('A') as HTMLImageElement;
    expect(image.tagName).toBe('IMG');
    expect(image.className).toBe('emoji-img');
    expect(image.getAttribute('src')).toBe('./emoji/41.webp');
    expect(image.alt).toBe('A');
    expect(image.draggable).toBe(false);
    const text = emojiElement('😀');
    expect(text.outerHTML).toBe('<span class="emoji-text">😀</span>');
    expect(emojiElement('😀')).not.toBe(text);
  });
});
