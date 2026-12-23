// @vitest-environment happy-dom
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { applyColorTheme } from './colorTheme';
import { effectiveAppearance } from './preferences';
import type { ColorTheme } from './preferences';

const themesDirectory = path.join(import.meta.dirname, '../../../resources/Themes');
const bundled = readdirSync(themesDirectory).filter((name) => name.endsWith('.json')).sort();
const load = (name: string) => JSON.parse(readFileSync(path.join(themesDirectory, name), 'utf8')) as ColorTheme & { tokens: Record<string, string> };

const dark: ColorTheme = { id: 'night', name: 'Night', appearance: 'dark', tokens: { 'surface-page': '#101010', text: '#eeeeee', accent: '#aa77ff' } };
const light: ColorTheme = { id: 'day', name: 'Day', appearance: 'light', tokens: { 'surface-page': '#fafafa', text: '#111111' } };

afterEach(() => {
  document.documentElement.removeAttribute('style');
  document.documentElement.removeAttribute('data-color-theme');
});

describe('applyColorTheme', () => {
  it('sets every token of the theme on the root and names the theme', () => {
    const root = document.documentElement;
    applyColorTheme(root, dark);
    expect(root.style.getPropertyValue('--surface-page')).toBe('#101010');
    expect(root.style.getPropertyValue('--text')).toBe('#eeeeee');
    expect(root.style.getPropertyValue('--accent')).toBe('#aa77ff');
    expect(root.dataset.colorTheme).toBe('night');
  });

  it('takes the properties of the old theme away when another one replaces it', () => {
    const root = document.documentElement;
    applyColorTheme(root, dark);
    applyColorTheme(root, light);
    expect(root.style.getPropertyValue('--surface-page')).toBe('#fafafa');
    expect(root.style.getPropertyValue('--accent')).toBe('');
    expect(root.dataset.colorTheme).toBe('day');
  });

  it('removes the theme and keeps the styles it did not set', () => {
    const root = document.documentElement;
    root.style.setProperty('--vault-note', 'kept');
    applyColorTheme(root, dark);
    applyColorTheme(root, null);
    expect(root.style.getPropertyValue('--text')).toBe('');
    expect(root.style.getPropertyValue('--vault-note')).toBe('kept');
    expect(root.dataset.colorTheme).toBeUndefined();
  });
});

describe('effectiveAppearance', () => {
  it('follows the theme a colour theme was made for, whatever the vault says', () => {
    expect(effectiveAppearance({ theme: 'light', colorTheme: dark })).toBe('dark');
    expect(effectiveAppearance({ theme: 'dark', colorTheme: light })).toBe('light');
  });

  it('follows the preference when no colour theme is set', () => {
    expect(effectiveAppearance({ theme: 'dark' })).toBe('dark');
    expect(effectiveAppearance({ theme: 'light', colorTheme: null })).toBe('light');
  });
});

describe('the bundled themes and tokens.css', () => {
  const css = readFileSync(path.join(import.meta.dirname, '../app/styles/tokens.css'), 'utf8');
  const declared = (source: string) => new Set([...source.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1]!));
  // the variables the dark theme replaces; the accent mixes follow --accent and the segment and thumb shadows are the same in both
  const mixes = new Set(['--accent-soft', '--accent-select', '--accent-line', '--focus-ring', '--shadow-segment', '--shadow-thumb']);
  const darkBlocks = [...css.matchAll(/:root\[data-theme="dark"\]\s*\{([^}]*)\}/g)].map((match) => match[1]!).join('\n');
  const replaced = [...declared(darkBlocks)].filter((name) => !mixes.has(name));

  it('ships at least the four Catppuccin flavours', () => {
    expect(bundled).toEqual(expect.arrayContaining(['catppuccin-latte.json', 'catppuccin-frappe.json', 'catppuccin-macchiato.json', 'catppuccin-mocha.json']));
  });

  it.each(bundled)('%s sets only variables tokens.css declares, and every variable the dark theme replaces', (name) => {
    const tokens = Object.keys(load(name).tokens).map((token) => `--${token}`);
    const all = declared(css);
    expect(tokens.filter((token) => !all.has(token))).toEqual([]);
    expect(replaced.filter((property) => !tokens.includes(property))).toEqual([]);
  });
});

describe('the bundled themes and NOTICE', () => {
  const notice = readFileSync(path.join(import.meta.dirname, '../../../NOTICE'), 'utf8');

  it.each(bundled)('%s names its project, licence and copyright line, and NOTICE keeps them', (name) => {
    const { origin } = load(name) as unknown as { origin?: { name: string; url: string; license: string; copyright: string } };
    expect(origin, 'a theme that ships names where its palette comes from').toBeDefined();
    expect(origin!.license).toBe(origin!.url === 'https://github.com/jonathanbae1/basa' ? 'Apache-2.0' : 'MIT');
    expect(notice).toContain(origin!.copyright);
    expect(notice).toContain(origin!.url);
  });
});
