import { getHost } from './EditorHost';

const MAC_SYMBOLS: Readonly<Record<string, string>> = { Mod: '⌘', Ctrl: '⌃', Alt: '⌥', Shift: '⇧', Delete: '⌫' };
const OTHER_NAMES: Readonly<Record<string, string>> = { Mod: 'Ctrl', Delete: 'Del' };

// `Mod+Shift+S` as the platform writes it: symbols run together on a Mac, names joined by `+` elsewhere. A key that
// the platform has no word for stays as written, and a key that two names turn into is shown once.
export function formatShortcut(shortcut: string): string {
  const mac = getHost().isMac;
  const names = mac ? MAC_SYMBOLS : OTHER_NAMES;
  const shown = shortcut.split('+').map((key) => (Object.hasOwn(names, key) ? names[key]! : key));
  return [...new Set(shown)].join(mac ? '' : '+');
}

const KEY_NAMES: Readonly<Record<string, readonly string[]>> = {
  Delete: ['Backspace', 'Delete'], '↑': ['ArrowUp'], '↓': ['ArrowDown'], '←': ['ArrowLeft'], '→': ['ArrowRight'],
};

// Whether a key press is `shortcut`, written as for formatShortcut. A letter or digit is matched by its key position, as
// Option changes the character it types on a Mac.
export function matchesShortcut(shortcut: string, event: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): boolean {
  const parts = shortcut.split('+');
  const key = parts.pop()!;
  const mac = getHost().isMac;
  const wanted = new Set(parts.map((part) => (part === 'Mod' ? (mac ? 'Meta' : 'Ctrl') : part)));
  if (event.metaKey !== wanted.has('Meta') || event.ctrlKey !== wanted.has('Ctrl')
    || event.altKey !== wanted.has('Alt') || event.shiftKey !== wanted.has('Shift')) return false;
  if (/^[a-z0-9]$/i.test(key)) return event.code === (/\d/.test(key) ? `Digit${key}` : `Key${key.toUpperCase()}`);
  return (KEY_NAMES[key] ?? [key]).includes(event.key);
}
