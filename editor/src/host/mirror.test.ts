import { afterEach, describe, expect, it } from 'vitest';
import { CoreError } from '../core/loader';
import type { PageMeta, WorkspaceState } from '../core/model';
import type { Command } from './EditorHost';
import { applyMirror, beginBatch, getMirror, revisionOf, setCommandReducer, settleBatch, subscribeMirror, templateForOf } from './mirror';

const entry = { id: 'p', path: 'P.md', title: 'Base', icon: null, parent: null };
const rename = (title: string): Command => ({ type: 'page.rename', id: 'p', title, now: 1 });

function reducer(state: WorkspaceState, commands: readonly unknown[]): Record<string, PageMeta | null> {
  const command = commands[0] as Extract<Command, { type: 'page.rename' }>;
  if (command.title === 'reject') throw new CoreError('refused');
  return { p: { ...state.pages.p!, title: state.pages.p!.title + command.title } };
}

afterEach(() => {
  setCommandReducer(reducer);
  settleBatch('a', false);
  settleBatch('b', false);
  setCommandReducer();
});

describe('templates', () => {
  it('reads the database a template belongs to from the templateFor key', () => {
    applyMirror([
      { ...entry, id: 't', extra: { templateFor: 'db', Status: 'Applied' } },
      { ...entry, id: 'a', extra: { templateFor: 3 } },
      { ...entry, id: 'b', extra: { templateFor: '' } },
      { ...entry, id: 'c' },
    ]);
    const pages = getMirror().pages;
    expect(templateForOf(pages.t!)).toBe('db');
    expect([pages.a!, pages.b!, pages.c!].map(templateForOf)).toEqual([null, null, null]);
  });
});

describe('mirror overlay', () => {
  it('loads v1 defaults and v2 metadata and revisions', () => {
    applyMirror([entry]);
    expect(getMirror().pages.p).toMatchObject({ title: 'Base', tags: [], properties: {}, favorite: false });
    expect(revisionOf('p')).toBeNull();
    applyMirror([{ ...entry, kind: 'database', tags: ['x'], properties: { x: 2 }, extra: { x: true }, database: null,
      cover: 'cover', dailyDate: '2026-01-01', createdAt: 1, updatedAt: 2, trashedAt: 3, archivedAt: 4,
      favorite: true, hideTasks: true, revision: 'r1' }]);
    expect(getMirror().pages.p).toMatchObject({ kind: 'database', tags: ['x'], properties: { x: 2 }, extra: { x: true },
      cover: 'cover', dailyDate: '2026-01-01', createdAt: 1, updatedAt: 2, trashedAt: 3, archivedAt: 4,
      favorite: true, hideTasks: true });
    expect(revisionOf('p')).toBe('r1');
  });

  it('replays in order, drops refusals and notifies listeners', () => {
    setCommandReducer(reducer);
    applyMirror([entry]);
    let notifications = 0;
    const unsubscribe = subscribeMirror(() => { notifications++; });
    expect(beginBatch('a', [rename('A')])).toEqual({ ok: true, value: undefined });
    expect(beginBatch('b', [rename('B')])).toEqual({ ok: true, value: undefined });
    applyMirror([{ ...entry, title: 'New' }]);
    expect(getMirror().pages.p!.title).toBe('NewAB');
    settleBatch('a', false);
    expect(getMirror().pages.p!.title).toBe('NewB');
    expect(beginBatch('c', [rename('reject')])).toEqual({ ok: false, error: 'refused' });
    expect(notifications).toBe(4);
    unsubscribe();
  });

  it('keeps confirmed batches until the next mirror', () => {
    setCommandReducer(reducer);
    applyMirror([entry]);
    beginBatch('a', [rename('A')]);
    beginBatch('b', [rename('B')]);
    settleBatch('a', true);
    expect(getMirror().pages.p!.title).toBe('BaseAB');
    applyMirror([{ ...entry, title: 'SavedA' }]);
    expect(getMirror().pages.p!.title).toBe('SavedAB');
  });
});
