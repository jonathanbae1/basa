// How one view looks on this machine: the board's column width, card size, property names on cards, empty groups and
// collapsed columns. spec/FORMAT.md has no key for any of them, so they are never written to the page; they
// live in the web view's localStorage, as the chosen view of a database does (DatabaseView.tsx, `basa.view.<dbId>`).
// The web view's storage is one origin for every vault, so the key names the vault too: `vaultKey`, which the shell sends
// with the preferences (BRIDGE.md). Until it has arrived, or where there is no shell, nothing is read from or written to
// storage: the choices live in memory and the defaults apply once the key is known.
import { useCallback, useSyncExternalStore } from 'react';
import { getHost } from '../../../host/EditorHost';
import { getPreferences } from '../../../host/preferences';

export const CARD_SIZES = ['small', 'medium', 'large'] as const;
export type CardSize = (typeof CARD_SIZES)[number];

export const DEFAULT_COLUMN_WIDTH = 270;
export const MIN_COLUMN_WIDTH = 180;
export const MAX_COLUMN_WIDTH = 520;

export interface ViewPrefs {
  // the width of every column of the board
  columnWidth: number;
  cardSize: CardSize;
  // show a property's name before its value on a card
  propertyNames: boolean;
  // leave out the columns that hold no cards
  hideEmptyGroups: boolean;
  // group keys (an option id, `true`/`false`, or `""` for no value) shown as a narrow strip
  collapsed: string[];
}

export const DEFAULT_PREFS: Readonly<ViewPrefs> = {
  columnWidth: DEFAULT_COLUMN_WIDTH,
  cardSize: 'medium',
  propertyNames: false,
  hideEmptyGroups: false,
  collapsed: [],
};

export const prefsKey = (vaultKey: string, dbId: string, viewId: string) => `basa.viewPrefs.${vaultKey}.${dbId}.${viewId}`;

export const clampColumnWidth = (width: number) => Math.round(Math.min(MAX_COLUMN_WIDTH, Math.max(MIN_COLUMN_WIDTH, width)));

// what a stored text holds; anything that is not a valid choice reads as its default
function parse(raw: string | null): ViewPrefs {
  if (raw === null) return DEFAULT_PREFS;
  let stored: unknown;
  try {
    stored = JSON.parse(raw);
  } catch {
    return DEFAULT_PREFS;
  }
  if (typeof stored !== 'object' || stored === null) return DEFAULT_PREFS;
  const { columnWidth, cardSize, propertyNames, hideEmptyGroups, collapsed } = stored as Record<string, unknown>;
  return {
    columnWidth: typeof columnWidth === 'number' && Number.isFinite(columnWidth) ? clampColumnWidth(columnWidth) : DEFAULT_COLUMN_WIDTH,
    cardSize: CARD_SIZES.find((size) => size === cardSize) ?? DEFAULT_PREFS.cardSize,
    propertyNames: propertyNames === true,
    hideEmptyGroups: hideEmptyGroups === true,
    collapsed: Array.isArray(collapsed) ? collapsed.filter((key): key is string => typeof key === 'string') : [],
  };
}

// only the choices that differ from the default are stored, so a view nobody changed leaves no key behind
function serialize(prefs: ViewPrefs): string | null {
  const stored: Partial<ViewPrefs> = {};
  if (prefs.columnWidth !== DEFAULT_PREFS.columnWidth) stored.columnWidth = prefs.columnWidth;
  if (prefs.cardSize !== DEFAULT_PREFS.cardSize) stored.cardSize = prefs.cardSize;
  if (prefs.propertyNames) stored.propertyNames = true;
  if (prefs.hideEmptyGroups) stored.hideEmptyGroups = true;
  if (prefs.collapsed.length) stored.collapsed = prefs.collapsed;
  return Object.keys(stored).length ? JSON.stringify(stored) : null;
}

// the parsed object is reused while the stored text is the same, so React sees a stable snapshot
const parsed = new Map<string, { raw: string | null; prefs: ViewPrefs }>();
// the choices made before the vault key was known; they are not stored and no vault is given them later
const unsaved = new Map<string, ViewPrefs>();

export function readViewPrefs(dbId: string, viewId: string): ViewPrefs {
  const { vaultKey } = getPreferences();
  if (!vaultKey) return unsaved.get(`${dbId}.${viewId}`) ?? DEFAULT_PREFS;
  const key = prefsKey(vaultKey, dbId, viewId);
  const raw = localStorage.getItem(key);
  const known = parsed.get(key);
  if (known && known.raw === raw) return known.prefs;
  const prefs = parse(raw);
  parsed.set(key, { raw, prefs });
  return prefs;
}

const listeners = new Set<() => void>();

export function writeViewPrefs(dbId: string, viewId: string, patch: Partial<ViewPrefs>): ViewPrefs {
  const { vaultKey } = getPreferences();
  const next = parse(JSON.stringify({ ...readViewPrefs(dbId, viewId), ...patch }));
  if (!vaultKey) {
    unsaved.set(`${dbId}.${viewId}`, next);
  } else {
    const key = prefsKey(vaultKey, dbId, viewId);
    const raw = serialize(next);
    if (raw === null) localStorage.removeItem(key);
    else localStorage.setItem(key, raw);
  }
  listeners.forEach((listener) => listener());
  return readViewPrefs(dbId, viewId);
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  // the vault key arrives with the preferences; another window of the same web view store
  const unsubscribe = getHost().subscribePreferences(listener);
  window.addEventListener('storage', listener);
  return () => {
    listeners.delete(listener);
    unsubscribe();
    window.removeEventListener('storage', listener);
  };
}

// the choices of one view and a function that changes some of them; every component that reads the same view follows
export function useViewPrefs(dbId: string, viewId: string): [ViewPrefs, (patch: Partial<ViewPrefs>) => void] {
  const prefs = useSyncExternalStore(subscribe, () => readViewPrefs(dbId, viewId));
  const patch = useCallback((change: Partial<ViewPrefs>) => { writeViewPrefs(dbId, viewId, change); }, [dbId, viewId]);
  return [prefs, patch];
}

export const toggleCollapsed = (collapsed: readonly string[], key: string): string[] =>
  collapsed.includes(key) ? collapsed.filter((item) => item !== key) : [...collapsed, key];

// the columns a board shows under these choices: with `hideEmptyGroups` those without a card are left out
export const visibleColumns = <T extends { rows: readonly unknown[] }>(columns: readonly T[], prefs: ViewPrefs): T[] =>
  prefs.hideEmptyGroups ? columns.filter((column) => column.rows.length > 0) : [...columns];
