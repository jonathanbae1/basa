import { afterEach, describe, expect, it } from 'vitest';
import { getHost, setHost } from './EditorHost';
import type { EditorHost } from './EditorHost';
import { formatShortcut } from './actions';

const original = getHost();
const onPlatform = (isMac: boolean) => setHost({ isMac } as unknown as EditorHost);

afterEach(() => setHost(original));

// shortcut, as shown on a Mac, as shown elsewhere
const table: Array<[string, string, string]> = [
  ['Mod+B', '⌘B', 'Ctrl+B'],
  ['Mod+Shift+S', '⌘⇧S', 'Ctrl+Shift+S'],
  ['Mod+Ctrl+L', '⌘⌃L', 'Ctrl+L'],
  ['Alt+Shift+↑', '⌥⇧↑', 'Alt+Shift+↑'],
  ['Delete', '⌫', 'Del'],
  ['Enter', 'Enter', 'Enter'],
  ['Shift+Mod+B', '⇧⌘B', 'Shift+Ctrl+B'],
  ['Mod+', '⌘', 'Ctrl+'],
  ['+', '', ''],
  ['', '', ''],
  ['mod+b', 'modb', 'mod+b'],
  ['Mod+Mod+B', '⌘B', 'Ctrl+B'],
];

describe('formatShortcut', () => {
  it.each(table)('writes %s as %s on a Mac', (shortcut, mac) => {
    onPlatform(true);
    expect(formatShortcut(shortcut)).toBe(mac);
  });

  it.each(table)('writes %s as %s elsewhere', (shortcut, _mac, other) => {
    onPlatform(false);
    expect(formatShortcut(shortcut)).toBe(other);
  });

  it('asks the host on every call', () => {
    onPlatform(true);
    expect(formatShortcut('Mod+B')).toBe('⌘B');
    onPlatform(false);
    expect(formatShortcut('Mod+B')).toBe('Ctrl+B');
  });
});
