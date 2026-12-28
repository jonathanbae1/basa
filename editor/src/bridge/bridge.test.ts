// @vitest-environment happy-dom
// Bridge v1 message and read-only session coverage.
import { describe, expect, it } from 'vitest';
import { onFilesChanged } from '../host/attachments';
import { EditorBridge } from './bridge';
import { KeystrokeMeter } from './metrics';
import { makeKit } from './testkit';

describe('bridge v1', () => {
  it('delivers icon picker requests only for the loaded editable page', () => {
    const bridge = new EditorBridge({ post: () => {}, request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const received: string[] = [];
    const listener = (event: Event) => received.push((event as CustomEvent<string>).detail);
    window.addEventListener('basa:openIconPicker', listener);
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'rev', doc: { type: 'doc', content: [] }, readOnly: false, generation: 1 });
    bridge.receive({ type: 'openIconPicker', pageId: 'other' });
    bridge.receive({ type: 'openIconPicker', pageId: 'p' });
    expect(received).toEqual(['p']);
    window.removeEventListener('basa:openIconPicker', listener);
  });

  it('tells the blocks that name a file which files other than pages arrived, and ignores a malformed list', () => {
    const bridge = new EditorBridge({ post: () => {}, request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const named: string[][] = [];
    const off = onFilesChanged((paths) => named.push([...paths]));
    bridge.receive({ type: 'filesChanged', paths: ['attachments/d.html', 7, 'a.png'] });
    bridge.receive({ type: 'filesChanged', paths: 'attachments/d.html' });
    bridge.receive({ type: 'filesChanged' });
    off();
    bridge.receive({ type: 'filesChanged', paths: ['x'] });
    expect(named).toEqual([['attachments/d.html', 'a.png']]);
  });

  it('loads decoded documents and rejects the old Markdown and numeric revision shapes', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const doc = { type: 'doc', content: [{ type: 'paragraph' }] };
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'abc', doc, readOnly: true, readOnlyReason: 'restricted', generation: 1 });
    expect(bridge.snapshot()).toMatchObject({ pageId: 'p', revision: 'abc', doc, readOnly: true, readOnlyReason: 'restricted' });
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 1, markdown: 'old' });
    expect(bridge.snapshot()?.revision).toBe('abc');
    expect(messages.at(-1)).toMatchObject({ type: 'log', level: 'error' });
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'def', doc, readOnly: false, generation: 2 });
    expect(bridge.snapshot()).toMatchObject({ revision: 'def', readOnly: false, readOnlyReason: undefined });
  });

  it('carries the host’s mark of a page it just made, and decides it again for every other page', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const doc = { type: 'doc', content: [{ type: 'paragraph' }] };
    const load = (pageId: string, extra: Record<string, unknown> = {}) =>
      bridge.receive({ type: 'loadPage', pageId, revision: 'rev', doc, readOnly: false, generation: 1, ...extra });
    load('new', { fresh: true });
    expect(bridge.snapshot()?.fresh).toBe(true);
    // a reload of the open page (the host's, after a template filled it) is no longer the page it just made
    load('new');
    expect(bridge.snapshot()?.fresh).toBeUndefined();
    // control: the host that says so again has the mark back
    load('new', { fresh: true });
    expect(bridge.snapshot()?.fresh).toBe(true);
    // another page has the mark of its own: none, until the host says so
    load('old');
    expect(bridge.snapshot()?.fresh).toBeUndefined();
    load('new', { fresh: false });
    expect(bridge.snapshot()?.fresh).toBeUndefined();
    // the mark is a boolean
    load('other', { fresh: 'yes' });
    expect(bridge.snapshot()?.pageId).toBe('new');
    expect(messages.at(-1)).toMatchObject({ type: 'log', level: 'error' });
  });

  it('carries a first-load locator only on arrival, not on reloads or history restores', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const doc = { type: 'doc', content: [{ type: 'paragraph' }] };
    const load = (pageId: string, generation: number, extra: Record<string, unknown> = {}) =>
      bridge.receive({ type: 'loadPage', pageId, revision: 'rev', doc, readOnly: false, generation, ...extra });
    load('p', 1, { find: 'word', anchor: '^block' });
    expect(bridge.snapshot()).toMatchObject({ pageId: 'p', find: 'word', anchor: '^block' });
    load('p', 2, { find: 'again', anchor: '^other' });
    expect(bridge.snapshot()?.find).toBeUndefined();
    expect(bridge.snapshot()?.anchor).toBeUndefined();
    load('q', 3, { find: 'word', anchor: '^block', restore: { scrollTop: 10, selection: null } });
    expect(bridge.snapshot()).toMatchObject({ pageId: 'q' });
    expect(bridge.snapshot()?.find).toBeUndefined();
    expect(bridge.snapshot()?.anchor).toBeUndefined();
    bridge.receive({ type: 'unloadPage', pageId: 'q' });
    load('q', 4, { find: 'word', anchor: '^block' });
    expect(bridge.snapshot()).toMatchObject({ find: 'word', anchor: '^block' });
    load('r', 5, { find: 7 });
    expect(bridge.snapshot()?.pageId).toBe('q');
    expect(messages.at(-1)).toMatchObject({ type: 'log', level: 'error' });
    load('r', 6, { anchor: ['bad'] });
    expect(bridge.snapshot()?.pageId).toBe('q');
    expect(messages.at(-1)).toMatchObject({ type: 'log', level: 'error' });
  });

  it('opens run diffs only on request from a loaded page, preserving millisecond boundaries', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'rev', doc: { type: 'doc', content: [] }, readOnly: true, generation: 1 });
    expect(messages.some(message => message.type === 'openRunDiffs')).toBe(false);
    bridge.host.openRunDiffs('Writer-1', 1700000000001, 1700000000002);
    bridge.receive({ type: 'unloadPage', pageId: 'p' });
    bridge.host.openRunDiffs('Writer-1', 1700000000001, 1700000000002);
    expect(messages.filter(message => message.type === 'openRunDiffs')).toEqual([
      { type: 'openRunDiffs', pageId: 'p', agent: 'Writer-1', start: 1700000000001, finish: 1700000000002 },
    ]);
  });

  it('asks the agent about the page shown only, with the question and the values that go with it', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    bridge.host.askAgent('Before any page', {});
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'rev', doc: { type: 'doc', content: [] }, readOnly: true, generation: 1 });
    bridge.host.askAgent('Plan a menu', { budget: 500, diet: ['vegan'], note: null });
    bridge.receive({ type: 'unloadPage', pageId: 'p' });
    bridge.host.askAgent('After it', {});
    expect(messages.filter(message => message.type === 'askAgent')).toEqual([
      { type: 'askAgent', pageId: 'p', prompt: 'Plan a menu', context: { budget: 500, diet: ['vegan'], note: null } },
    ]);
  });

  it('forwards navigation including local calendar dates', () => {
    const messages: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (message) => messages.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    bridge.host.openPage('p', 'word', '^anchor');
    bridge.host.openTag('notes');
    bridge.host.openToday(new Date(2024, 0, 2, 23, 30));
    expect(messages).toEqual([
      { type: 'openPage', pageId: 'p', find: 'word', anchor: '^anchor' },
      { type: 'openTag', tag: 'notes' },
      { type: 'openToday', date: '2024-01-02' },
    ]);
  });

  it('holds navigation while Korean marked text is still owned by the input method', () => {
    const bridge = new EditorBridge({ post: () => {}, request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
    const kit = makeKit('한국어');
    bridge.receive({ type: 'formatBar', enabled: true });
    bridge.receive({ type: 'loadPage', pageId: 'p', revision: 'r1', doc: kit.editor.getJSON(), readOnly: false, generation: 1 });
    const session = bridge.snapshot()!.session;
    session.attach(kit.editor);
    const flush = () => bridge.receive({ type: 'flush', pageId: 'p' });
    try {
      expect(flush()).toMatchObject({ dirty: false });
      kit.composition('start');
      expect(flush()).toMatchObject({ dirty: true, requestId: null });
      kit.composition('end');
      expect(flush()).toMatchObject({ dirty: false });
      kit.composition('start');
      kit.type(0, 0, '새 ');
      const write = flush();
      expect(write).toMatchObject({ dirty: true, requestId: expect.any(String) });
      expect(flush()).toEqual(write);
      kit.composition('end');
    } finally {
      bridge.receive({ type: 'formatBar', enabled: false });
      session.discard();
      kit.destroy();
    }
  });

  it('blocks read-only writes and does not acknowledge success without a revision', () => {
    const kit = makeKit('Hello');
    kit.editor.commands.insertContent('!');
    const id = kit.session.commit()!;
    kit.session.ack({ type: 'ack', requestId: id, ok: true });
    expect(kit.session.isDirty(kit.editor.state)).toBe(true);
    expect(kit.session.baseRevision).toBe('r1');
    expect(kit.session.lastError).toBe('bad_ack: successful ack missing string revision');
    kit.reload('Hello!', 'r2', 2, { readOnly: true });
    expect(kit.session.commit()).toBeNull();
    expect(kit.writes).toHaveLength(1);
    kit.editor.destroy();
  });
});
