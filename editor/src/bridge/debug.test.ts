// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Editor } from '@tiptap/core';
import type { LoadedPage } from './bridge';
import { Dispatch } from './dispatch';
import { applyMirror, beginBatch, setCommandReducer, settleBatch } from '../host/mirror';
import type { PageMeta, WorkspaceState } from '../core/model';
import { debugState, recordDebugToast, registerDebugHandlers, setDebugTestMode } from './debug';

afterEach(() => {
  setDebugTestMode(false);
  document.body.innerHTML = '';
});

describe('test-only debug controls', () => {
  it('records toasts only in explicit test mode', () => {
    recordDebugToast('hidden');
    expect(debugState(null, null)).not.toHaveProperty('lastToast');
    setDebugTestMode(true);
    recordDebugToast('saved');
    expect(debugState(null, null).lastToast).toBe('saved');
  });

  it('runs only allowed editor commands in test mode and reports failures', () => {
    const insertContent = vi.fn(() => true);
    const toggleBold = vi.fn(() => false);
    const addCaption = vi.fn(() => { throw new Error('bad caption'); });
    const editor = { isDestroyed: false, commands: { insertContent, toggleBold, addCaption } } as unknown as Editor;
    const dispatch = new Dispatch(() => {});
    registerDebugHandlers(dispatch, () => editor);
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'insertContent', args: ['hello'] })).toMatchObject({ ok: false });
    expect(insertContent).not.toHaveBeenCalled();
    setDebugTestMode(true);
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'insertContent', args: ['hello'] })).toEqual({ ok: true });
    expect(insertContent).toHaveBeenCalledWith('hello');
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'toggleBold', args: [] })).toMatchObject({ ok: false });
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'addCaption', args: [] })).toEqual({ ok: false, error: 'bad caption' });
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'setColumnWidths', args: [] })).toMatchObject({ ok: false });
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'deleteSelection', args: [] })).toMatchObject({ ok: false });
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'insertContent', args: null })).toMatchObject({ ok: false });
  });

  it('reports rendered row values from the overlay and restores them after refusal', () => {
    applyMirror([{ id: 'visible', path: 'v.md', title: 'Visible', icon: null, parent: null, properties: { status: 'old' } },
      { id: 'hidden', path: 'h.md', title: 'Hidden', icon: null, parent: null, properties: { status: 'secret' } }]);
    setCommandReducer((state: WorkspaceState): Record<string, PageMeta | null> => ({
      visible: { ...state.pages.visible!, properties: { status: 'new' } },
    }));
    document.body.innerHTML = '<section class="database"><div data-database-row-id="visible"></div></section>';
    setDebugTestMode(true);
    expect(beginBatch('cells', [{ type: 'page.setProperties', id: 'visible', values: { status: 'new' }, now: 1 }]).ok).toBe(true);
    expect(debugState(null, null).databaseCells).toEqual({ visible: { status: 'new' } });
    settleBatch('cells', false);
    expect(debugState(null, null).databaseCells).toEqual({ visible: { status: 'old' } });
    setCommandReducer();
  });

  it('reads rendered database rows and limits messages from frames', () => {
    setDebugTestMode(true);
    document.body.innerHTML = '<section data-database-view="board"><span data-database-row-title>First</span><span data-database-row-title>Second</span></section>';
    const iframe = document.createElement('iframe');
    // happy-dom 21 loads iframe pages only on request, but always gives a srcdoc frame its own window.
    iframe.srcdoc = '';
    document.body.append(iframe);
    window.dispatchEvent(new MessageEvent('message', { source: window, origin: 'self', data: 'ignored' }));
    for (let i = 0; i < 52; i++) window.dispatchEvent(new MessageEvent('message', { source: iframe.contentWindow, origin: 'null', data: i }));
    const state = debugState(null, null);
    expect(state.databases).toEqual({ board: ['First', 'Second'] });
    expect(state.embedMessages).toHaveLength(50);
    expect((state.embedMessages as unknown[])[0]).toEqual({ origin: 'null', data: 2 });
  });

  it('reads existing database view DOM without instrumentation hooks', () => {
    setDebugTestMode(true);
    document.body.innerHTML = '<section class="database"><button role="tab" aria-selected="true">Table</button><input class="db-title-input" value="One"><span class="db-card-title">Two</span><button class="db-event">Three</button><ul class="db-list"><li class="link-row-title">Four</li></ul></section>';
    expect(debugState(null, null).databases).toEqual({ Table: ['One', 'Two', 'Three', 'Four'] });
  });

  it('uses optional session getters and reports the actual editor state', () => {
    setDebugTestMode(true);
    const doc = { content: { size: 0 }, textBetween: () => '', childCount: 0 };
    const position = { depth: 0, node: () => ({ type: { name: 'doc' } }), parent: { type: { name: 'paragraph' }, content: { size: 0 } }, start: () => 0, end: () => 0, parentOffset: 0 };
    const editor = { isDestroyed: false, isEditable: true, getJSON: () => ({ type: 'doc', content: [] }), state: { doc, selection: { from: 0, to: 0, $from: position } } } as unknown as Editor;
    const session = { baseRevision: 'rev', conflicted: true, generation: 3, blockIds: () => ['b3-0'], isDirty: () => false, pendingWrites: 0, lastError: null };
    const page = { pageId: 'p', session } as unknown as LoadedPage;
    expect(debugState(editor, page)).toMatchObject({ doc: { type: 'doc', content: [] }, editable: true, conflicted: true, baseRevision: 'rev', generation: 3, blockIds: ['b3-0'] });
  });
});
