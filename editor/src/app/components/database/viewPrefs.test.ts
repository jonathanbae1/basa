// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setHost } from '../../../host/EditorHost';
import type { EditorHost } from '../../../host/EditorHost';
import { clampColumnWidth, DEFAULT_COLUMN_WIDTH, MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, prefsKey as viewPrefsKey, readViewPrefs, toggleCollapsed, visibleColumns, writeViewPrefs } from './viewPrefs';

// the vault key the host's preferences carry; none until the host status has arrived
let vault: string | undefined;
const prefsKey = (db: string, view: string) => viewPrefsKey(vault!, db, view);

beforeEach(() => {
  localStorage.clear();
  vault = 'vault-a';
  setHost({ getPreferences: () => ({ locale: 'en', vaultKey: vault }), subscribePreferences: () => () => {}, toast: vi.fn() } as unknown as EditorHost);
});

describe('the choices of a view, kept in this web view', () => {
  it('are the defaults until something is chosen, and leave nothing stored', () => {
    expect(readViewPrefs('db', 'b')).toEqual({ columnWidth: DEFAULT_COLUMN_WIDTH, cardSize: 'medium', propertyNames: false, hideEmptyGroups: false, collapsed: [] });
    expect(localStorage.length).toBe(0);
  });

  it('come back as they were written, and a later change keeps the earlier ones', () => {
    writeViewPrefs('db', 'b', { columnWidth: 320, cardSize: 'large' });
    writeViewPrefs('db', 'b', { propertyNames: true, collapsed: ['o2', ''] });
    expect(readViewPrefs('db', 'b')).toEqual({ columnWidth: 320, cardSize: 'large', propertyNames: true, hideEmptyGroups: false, collapsed: ['o2', ''] });
    // a fresh read of the stored text, not a cached object
    expect(JSON.parse(localStorage.getItem(prefsKey('db', 'b'))!)).toEqual({ columnWidth: 320, cardSize: 'large', propertyNames: true, collapsed: ['o2', ''] });
  });

  it('are kept per database and per view', () => {
    writeViewPrefs('db', 'b', { cardSize: 'small' });
    expect(readViewPrefs('db', 'other').cardSize).toBe('medium');
    expect(readViewPrefs('db2', 'b').cardSize).toBe('medium');
  });

  it('remove the key when every choice is back at its default', () => {
    writeViewPrefs('db', 'b', { columnWidth: 300, hideEmptyGroups: true });
    writeViewPrefs('db', 'b', { columnWidth: DEFAULT_COLUMN_WIDTH, hideEmptyGroups: false });
    expect(localStorage.getItem(prefsKey('db', 'b'))).toBeNull();
  });

  it('read a stored text that is not valid as the defaults, and an unusable width as a width in range', () => {
    localStorage.setItem(prefsKey('db', 'a'), '{not json');
    localStorage.setItem(prefsKey('db', 'b'), JSON.stringify({ columnWidth: 'wide', cardSize: 'huge', propertyNames: 'yes', collapsed: 'o1' }));
    localStorage.setItem(prefsKey('db', 'c'), JSON.stringify({ columnWidth: 5000, collapsed: ['o1', 7, null] }));
    expect(readViewPrefs('db', 'a')).toEqual(readViewPrefs('db', 'none'));
    expect(readViewPrefs('db', 'b')).toEqual(readViewPrefs('db', 'none'));
    expect(readViewPrefs('db', 'c').columnWidth).toBe(MAX_COLUMN_WIDTH);
    expect(readViewPrefs('db', 'c').collapsed).toEqual(['o1']);
  });

  it('are kept per vault: the same database and view ids in two vaults do not share them', () => {
    writeViewPrefs('db', 'b', { columnWidth: 400, collapsed: ['o1'] });
    vault = 'vault-b';
    expect(readViewPrefs('db', 'b').columnWidth).toBe(DEFAULT_COLUMN_WIDTH);
    writeViewPrefs('db', 'b', { cardSize: 'small' });
    vault = 'vault-a';
    expect(readViewPrefs('db', 'b')).toMatchObject({ columnWidth: 400, cardSize: 'medium', collapsed: ['o1'] });
    vault = 'vault-b';
    expect(readViewPrefs('db', 'b')).toMatchObject({ columnWidth: DEFAULT_COLUMN_WIDTH, cardSize: 'small', collapsed: [] });
    expect(Object.keys(localStorage).sort()).toEqual(['basa.viewPrefs.vault-a.db.b', 'basa.viewPrefs.vault-b.db.b']);
  });

  it('stay in memory until the vault key is known, and are then the defaults of that vault, never stored under another', () => {
    vault = undefined;
    expect(readViewPrefs('db', 'b').columnWidth).toBe(DEFAULT_COLUMN_WIDTH);
    writeViewPrefs('db', 'b', { columnWidth: 400 });
    expect(readViewPrefs('db', 'b').columnWidth).toBe(400);
    expect(localStorage.length).toBe(0);
    vault = 'vault-a';
    expect(readViewPrefs('db', 'b').columnWidth).toBe(DEFAULT_COLUMN_WIDTH);
    expect(localStorage.length).toBe(0);
  });

  it('load what a vault stored once its key is known', () => {
    localStorage.setItem(prefsKey('db', 'b'), JSON.stringify({ cardSize: 'large' }));
    vault = undefined;
    expect(readViewPrefs('db', 'b').cardSize).toBe('medium');
    vault = 'vault-a';
    expect(readViewPrefs('db', 'b').cardSize).toBe('large');
  });

  it('clamp a dragged width to what a column can be', () => {
    expect(clampColumnWidth(10)).toBe(MIN_COLUMN_WIDTH);
    expect(clampColumnWidth(400.4)).toBe(400);
    expect(clampColumnWidth(9999)).toBe(MAX_COLUMN_WIDTH);
  });
});

describe('collapsed columns and empty groups', () => {
  it('toggle a group key in and out of the collapsed list, the group without a value as the empty string', () => {
    expect(toggleCollapsed([], '')).toEqual(['']);
    expect(toggleCollapsed(['', 'o1'], 'o1')).toEqual(['']);
  });

  it('leave out the columns without a card only when asked to', () => {
    const columns = [{ key: 'a', rows: [1] }, { key: 'b', rows: [] }, { key: 'c', rows: [1, 2] }];
    const prefs = readViewPrefs('db', 'b');
    expect(visibleColumns(columns, prefs).map((c) => c.key)).toEqual(['a', 'b', 'c']);
    expect(visibleColumns(columns, { ...prefs, hideEmptyGroups: true }).map((c) => c.key)).toEqual(['a', 'c']);
  });
});
