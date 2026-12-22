// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getHost, setHost } from './EditorHost';
import type { EditorHost } from './EditorHost';
import { ACCENTS, DEFAULT_PREFERENCES, getPreferences, resolvedTheme, setPreferences, usePreferences } from './preferences';
import type { Preferences } from './preferences';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const original = getHost();

afterEach(() => {
  setHost(original);
  vi.unstubAllGlobals();
});

describe('DEFAULT_PREFERENCES', () => {
  it('is the object the shells repeat, with its keys in order and nothing frozen', () => {
    expect(DEFAULT_PREFERENCES).toEqual({
      theme: 'system', font: 'sans', width: 'comfortable', accent: 'sage', colorful: true,
      readingMode: false, codeLanguage: '', spellcheck: true, typography: true, reminders: [], lastColor: null,
    });
    expect(Object.keys(DEFAULT_PREFERENCES)).toEqual([
      'theme', 'font', 'width', 'accent', 'colorful', 'readingMode', 'codeLanguage', 'spellcheck', 'typography', 'reminders', 'lastColor',
    ]);
    expect(Object.isFrozen(DEFAULT_PREFERENCES)).toBe(false);
  });

  it('offers the accents in order, each as a quoted name in the source the Linux shell reads', () => {
    expect(ACCENTS).toEqual(['sage', 'ember', 'ocean', 'aqua', 'violet', 'forest', 'rose', 'amber', 'graphite']);
    const source = readFileSync(path.join(import.meta.dirname, 'preferences.ts'), 'utf8');
    for (const name of ACCENTS) expect(source).toMatch(new RegExp(`['"]${name}['"]`));
  });
});

// a host that keeps its preferences and says so to whoever subscribed
function preferenceHost(start: Preferences) {
  let current = start;
  const listeners = new Set<() => void>();
  const host = {
    getPreferences: () => current,
    setPreferences: vi.fn((patch: Partial<Preferences>) => {
      current = { ...current, ...patch };
      for (const listener of listeners) listener();
    }),
    subscribePreferences: vi.fn((listener: () => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    }),
  };
  setHost(host as unknown as EditorHost);
  return { host, listeners };
}

describe('getPreferences, setPreferences and usePreferences', () => {
  it('pass through to the host without copying', () => {
    const { host } = preferenceHost({ ...DEFAULT_PREFERENCES, theme: 'dark' });
    const patch = { font: 'mono' as const };
    setPreferences(patch);
    expect(host.setPreferences.mock.calls[0]![0]).toBe(patch);
    expect(getPreferences()).toBe(getHost().getPreferences());
  });

  it('follow the host while a component is mounted and let go when it is not', () => {
    const { listeners } = preferenceHost({ ...DEFAULT_PREFERENCES, theme: 'dark' });
    const seen: Preferences[] = [];
    function Reader() {
      seen.push(usePreferences());
      return null;
    }
    const container = document.createElement('div');
    const root = createRoot(container);
    act(() => root.render(createElement(Reader)));
    expect(seen.at(-1)!.theme).toBe('dark');
    expect(seen.at(-1)).toBe(getPreferences());
    expect(listeners.size).toBe(1);
    act(() => setPreferences({ theme: 'light' }));
    expect(seen.at(-1)!.theme).toBe('light');
    act(() => root.unmount());
    expect(listeners.size).toBe(0);
  });
});

describe('resolvedTheme', () => {
  it('answers a chosen theme without asking the browser', () => {
    const matchMedia = vi.fn();
    vi.stubGlobal('matchMedia', matchMedia);
    expect(resolvedTheme('light')).toBe('light');
    expect(resolvedTheme('dark')).toBe('dark');
    expect(matchMedia).not.toHaveBeenCalled();
  });

  it('follows the system setting, and is light where the browser cannot tell', () => {
    const ask = (dark: boolean) => vi.fn((query: string) => ({ matches: dark && query === '(prefers-color-scheme: dark)' }));
    vi.stubGlobal('matchMedia', ask(true));
    expect(resolvedTheme('system')).toBe('dark');
    vi.stubGlobal('matchMedia', ask(false));
    expect(resolvedTheme('system')).toBe('light');
    vi.stubGlobal('matchMedia', undefined);
    expect(resolvedTheme('system')).toBe('light');
  });
});
