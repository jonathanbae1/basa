// The view preferences the shells keep per vault and per device, and the editor's way to read and write them (BRIDGE.md).
import type { ColorName } from '../core/model';
import { getHost } from './EditorHost';
import { useSyncExternalStore } from 'react';

export type PageWidth = 'comfortable' | 'wide' | 'full';
export type ThemePreference = 'system' | 'light' | 'dark';
export type WritingFont = 'serif' | 'sans' | 'mono';

// the accent colours of the interface. Their values are in color.css and in the settings of each shell
export const ACCENTS = ['sage', 'ember', 'ocean', 'aqua', 'violet', 'forest', 'rose', 'amber', 'graphite'] as const;
export type Accent = (typeof ACCENTS)[number];

// a colour theme the shell chose for the whole app (docs/themes.md): the appearance it was made for and the value of
// every variable of tokens.css it sets, named without the leading `--`. The shell sends it with the host status and never
// stores it with a vault's preferences; absent or null is the default look.
export interface ColorTheme {
  id: string;
  name: string;
  appearance: 'light' | 'dark';
  tokens: Record<string, string>;
}

// a notification the shell shows for a date mention: `at` is the instant in milliseconds, `date` the day (YYYY-MM-DD)
export interface Reminder {
  id: string;
  pageId: string;
  date: string;
  at: number;
}

export interface Preferences {
  // Absent on hosts that leave the language to the web view.
  localeSystem?: boolean;
  reduceMotion?: boolean;
  // Desktop text cursor options. Other hosts keep instant movement and a hard blink.
  caretBlink?: boolean;
  caretSmoothBlink?: boolean;
  caretGlideMs?: number;
  locale?: 'en' | 'ko';
  // light or dark, or the operating system's setting
  theme: ThemePreference;
  // the typeface of page text
  font: WritingFont;
  width: PageWidth;
  accent: Accent;
  // colour for tags and options, or all gray
  colorful: boolean;
  // pages open read-only
  readingMode: boolean;
  // the language a new code block starts with; empty for none
  codeLanguage: string;
  spellcheck: boolean;
  // replace arrows, dashes and ellipses as they are typed
  typography: boolean;
  reminders: Reminder[];
  // the shell fills in the next two: whether it may notify, and the id of this device
  notificationsAllowed?: boolean;
  deviceId?: string;
  // the app-wide colour theme, filled in by the shell like the two above
  colorTheme?: ColorTheme | null;
  // the name this vault goes by on this device; what the editor keeps for the vault in its own storage is keyed by it
  vaultKey?: string;
  // Only a host with a tab strip offers this destination.
  canOpenPageInNewTab?: boolean;
  // the colour the text colour menu applies on a click of its button
  lastColor: { kind: 'text' | 'bg'; color: ColorName } | null;
}

export const DEFAULT_PREFERENCES: Preferences = {
  theme: 'system', font: 'sans', width: 'comfortable', accent: 'sage', colorful: true,
  readingMode: false, codeLanguage: '', spellcheck: true, typography: true, reminders: [], lastColor: null,
};

export const getPreferences = (): Preferences => getHost().getPreferences();

export const setPreferences = (patch: Partial<Preferences>): void => getHost().setPreferences(patch);

const subscribe = (listener: () => void): (() => void) => getHost().subscribePreferences(listener);

// the preferences as they are now, and a new render whenever the host announces a change
export function usePreferences(): Preferences {
  return useSyncExternalStore(subscribe, getPreferences);
}

// the theme to draw: `system` follows the operating system's setting where the browser can tell it
export function resolvedTheme(theme: ThemePreference): 'light' | 'dark' {
  if (theme !== 'system') return theme;
  const dark = typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches;
  return dark ? 'dark' : 'light';
}

// the appearance the editor draws in: the one the colour theme was made for, else what the vault's preference resolves to
export function effectiveAppearance(preferences: Pick<Preferences, 'theme' | 'colorTheme'>): 'light' | 'dark' {
  return preferences.colorTheme?.appearance ?? resolvedTheme(preferences.theme);
}
