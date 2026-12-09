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
