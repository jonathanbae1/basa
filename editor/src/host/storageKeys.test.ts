// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { LEGACY_STORAGE_PREFIX } from '../core/loader';
import { STORAGE_PREFIX, moveOlderKeys } from './storageKeys';

describe('moveOlderKeys', () => {
  afterEach(() => localStorage.clear());

  it('renames the older keys once and keeps a value already stored under the new name', () => {
    localStorage.setItem(`${LEGACY_STORAGE_PREFIX}recentEmoji`, '["📘"]');
    localStorage.setItem(`${LEGACY_STORAGE_PREFIX}view.db`, 'board');
    localStorage.setItem(`${STORAGE_PREFIX}view.db`, 'list');
    localStorage.setItem('unrelated', 'x');
    moveOlderKeys();
    expect(localStorage.getItem(`${STORAGE_PREFIX}recentEmoji`)).toBe('["📘"]');
    expect(localStorage.getItem(`${STORAGE_PREFIX}view.db`)).toBe('list');
    expect(localStorage.getItem('unrelated')).toBe('x');
    expect(Object.keys(localStorage).filter((key) => key.startsWith(LEGACY_STORAGE_PREFIX))).toEqual([]);
    moveOlderKeys();
    expect(localStorage.length).toBe(3);
  });

  it('is a prefix of its own and not the new one', () => {
    expect(LEGACY_STORAGE_PREFIX).not.toBe('');
    expect(STORAGE_PREFIX.startsWith(LEGACY_STORAGE_PREFIX)).toBe(false);
  });
});
