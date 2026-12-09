// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, click, createElement, render } from './database/testkit';
import { EmojiPicker, loadEmoji, readRecent, rememberEmoji } from './EmojiPicker';

// The emoji data is imported on the first loadEmoji(). The mock holds that import until the test releases it,
// so the picker's first render is certain to come before the data, however busy the machine is.
const dataGate = vi.hoisted(() => {
  let release!: () => void;
  const open = new Promise<void>((resolve) => { release = resolve; });
  return { open, release };
});
vi.mock('emojibase-data/en/compact.json', async (importOriginal) => {
  await dataGate.open;
  return importOriginal();
});

const RECENT_KEY = 'basa.recentEmoji';
const onPick = vi.fn();
const onClose = vi.fn();

beforeEach(() => {
  localStorage.clear();
  onPick.mockReset();
  onClose.mockReset();
});
afterEach(cleanup);

describe('EmojiPicker before its data is there', () => {
  it('says it is loading until the data is there', async () => {
    const container = await render(createElement('button', { id: 'anchor' }));
    await render(createElement(EmojiPicker, { anchor: container.querySelector('button')!, current: null, onPick, onClose }));
    expect(document.querySelector('.emoji-all')!.textContent).toBe('Loading…');
    dataGate.release();
    await act(async () => { await loadEmoji(); });
    expect(document.querySelector('.emoji-all')!.textContent).not.toBe('Loading…');
  });
});

describe('loadEmoji', () => {
  it('offers 1,914 emoji in the order of the data, one promise for every caller', async () => {
    const all = await loadEmoji();
    expect(all).toHaveLength(1914);
    expect(loadEmoji()).toBe(loadEmoji());
    const sizes: Record<number, number> = {};
    for (const entry of all) sizes[entry.group] = (sizes[entry.group] ?? 0) + 1;
    expect(sizes).toEqual({ 0: 171, 1: 388, 3: 160, 4: 131, 5: 219, 6: 85, 7: 266, 8: 224, 9: 270 });
    expect(all.some((entry) => entry.group === 2)).toBe(false);
    expect(all.map((entry) => entry.order)).toEqual([...all.map((entry) => entry.order)].sort((a, b) => a - b));
    expect(Object.keys(all[0]!)).toEqual(['unicode', 'label', 'group', 'order', 'tags']);
    expect(all.find((entry) => entry.unicode === '🇰🇷')).toBeDefined();
    expect(all.find((entry) => entry.unicode === '👍️')).toBeDefined();
  });
});

describe('recent emoji', () => {
  it('puts the newest first without repeats', () => {
    for (const icon of ['😀', '🎉', '😀']) rememberEmoji(icon);
    expect(readRecent()).toEqual(['😀', '🎉']);
    expect(localStorage.getItem(RECENT_KEY)).toBe('["😀","🎉"]');
  });

  it('keeps the last 24', () => {
    for (let code = 0x1f600; code < 0x1f600 + 41; code++) rememberEmoji(String.fromCodePoint(code));
    const recent = readRecent();
    expect(recent).toHaveLength(24);
    expect(recent[0]).toBe(String.fromCodePoint(0x1f600 + 40));
    expect(recent.at(-1)).toBe(String.fromCodePoint(0x1f600 + 17));
  });

  it.each([
    ['not JSON', '{oops'],
    ['an object', '{"a":1}'],
    ['a number', '5'],
  ])('reads %s as no recent emoji', (_name, stored) => {
    localStorage.setItem(RECENT_KEY, stored);
    expect(readRecent()).toEqual([]);
  });

  it('drops what is not a string, and reads nothing when nothing is stored', () => {
    expect(readRecent()).toEqual([]);
    localStorage.setItem(RECENT_KEY, JSON.stringify(['a', 1, null, 'b']));
    expect(readRecent()).toEqual(['a', 'b']);
  });
});

async function open(current: string | null = null) {
  const container = await render(createElement('button', { id: 'anchor' }, 'anchor'));
  const anchor = container.querySelector<HTMLElement>('#anchor')!;
  await render(createElement(EmojiPicker, { anchor, current, onPick, onClose }));
  // the data loads on its own chunk
  await act(async () => { await loadEmoji(); });
  return document.querySelector<HTMLElement>('.emoji-picker')!;
}
const grid = () => [...document.querySelectorAll('.emoji-all .emoji-choice')];
const search = () => document.querySelector<HTMLInputElement>('.emoji-top input')!;
const type = (value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(search(), value);
    search().dispatchEvent(new Event('input', { bubbles: true }));
  });

describe('EmojiPicker', () => {
  it('shows the search field, the categories and the whole list, with focus in the field', async () => {
    const picker = await open();
    expect(picker.className).toBe('popover panel-popover emoji-picker');
    expect(picker.getAttribute('aria-label')).toBe('Choose icon');
    expect([...picker.children].map((child) => child.className)).toEqual(['emoji-top', 'emoji-groups', 'emoji-all']);
    expect(document.activeElement).toBe(search());
    const tabs = [...picker.querySelectorAll('[role=tab]')];
    expect(tabs.map((tab) => tab.getAttribute('aria-label') ?? tab.textContent)).toEqual([
      'All', 'Smileys', 'People', 'Nature', 'Food', 'Travel', 'Activities', 'Objects', 'Symbols', 'Flags',
    ]);
    expect(tabs.map((tab) => tab.className)).toEqual(['is-active', ...Array(9).fill('')]);
    expect(grid()).toHaveLength(1914);
    expect(picker.querySelector('.emoji-top .button')).toBeNull();
  });

  it('offers the recent emoji above the list on the All tab only', async () => {
    rememberEmoji('🎉');
    rememberEmoji('😀');
    const picker = await open();
    expect(picker.querySelector('.emoji-section')!.textContent).toBe('Recent');
    expect([...picker.querySelectorAll('.emoji-grid:not(.emoji-all) button')].map((button) => button.getAttribute('aria-label'))).toEqual(['😀', '🎉']);
    await click(picker.querySelector<HTMLElement>('[aria-label=Smileys]')!);
    expect(picker.querySelector('.emoji-section')).toBeNull();
    expect(grid()).toHaveLength(171);
    expect(picker.querySelector('[aria-label=Smileys]')!.getAttribute('aria-selected')).toBe('true');
    expect(picker.querySelector('[aria-label=Smileys]')!.className).toBe('is-active');
  });

  it.each([
    ['smile', 26],
    ['grin', 10],
    ['dog', 7],
    ['kr', 3],
    ['flag korea', 2],
    ['face smiling', 22],
    ['1', 38],
    ['a', 1483],
    ['❤', 0],
    [' ', 1914],
    ['FACE  WITH', 44],
  ])('searching for %j finds %i', async (query, count) => {
    await open();
    await type(query);
    expect(grid()).toHaveLength(count);
    expect(document.querySelector('.emoji-groups')).toBeNull();
    expect(document.querySelector('.emoji-section')).toBeNull();
  });

  it('picks what is clicked, remembers it and closes', async () => {
    await open();
    await click(grid()[0] as HTMLElement);
    expect(onPick).toHaveBeenCalledWith('😀');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(readRecent()).toEqual(['😀']);
  });

  it('picks the first match on Enter, and does nothing when there is none', async () => {
    await open();
    await type('dog');
    await act(async () => void search().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })));
    expect(onPick).toHaveBeenCalledWith('🦴');
    onPick.mockReset();
    await type('zzzzqq');
    await act(async () => void search().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })));
    expect(onPick).not.toHaveBeenCalled();
  });

  it('removes the icon the page has, leaving the recent emoji alone', async () => {
    const picker = await open('📘');
    await click(picker.querySelector<HTMLElement>('.emoji-top .button')!);
    expect(onPick).toHaveBeenCalledWith(null);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(readRecent()).toEqual([]);
  });

  it('closes on Escape', async () => {
    await open();
    await act(async () => void document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
