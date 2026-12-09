import { describe, expect, it } from 'vitest';
import { setMirror } from './loader';
import { COLORS, PROP_TYPES } from './model';
import { dateKey } from './daily';
import { markdownToDoc } from './markdown/parse';
import { findPagesByTitle } from './search';

// the facade answers from the WebAssembly module that test-setup.ts loaded
describe('core facade', () => {
  it('fills the constants through the re-exports', () => {
    expect(COLORS).toContain('blue');
    expect(PROP_TYPES).not.toContain('formula');
  });

  it('calls the module', () => {
    expect(dateKey(new Date(2026, 10, 12))).toBe('2026-11-12');
    expect(markdownToDoc('# Title').content?.[0]?.type).toBe('heading');
  });

  it('reads the registered mirror and a state it was not given', () => {
    const page = {
      id: 'p1', path: 'Alpha.md', title: 'Alpha', icon: null, parent: null,
      kind: 'page' as const, tags: [], properties: {}, extra: {}, database: null,
      cover: null, dailyDate: null, createdAt: 0, updatedAt: 0, trashedAt: null,
      archivedAt: null, favorite: false, hideTasks: false, revision: null,
    };
    const state = { pages: { p1: { id: 'p1', title: 'Alpha' } }, docs: {} } as never;
    setMirror([page], state);
    expect(findPagesByTitle(state, 'alp').map((found) => found.id)).toEqual(['p1']);
  });
});
