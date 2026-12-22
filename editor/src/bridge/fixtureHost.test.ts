// @vitest-environment happy-dom
// The Apple fixture host loads a clean page and acknowledges writes with a new revision.
// A loadPage without a generation is rejected.
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Editor } from '@tiptap/core';
import type { DocNode } from '../core/model';
import { EditorBridge } from './bridge';
import { KeystrokeMeter } from './metrics';
import { COMMIT_DELAY_MS } from './pageSession';
import { insideBlock, makeEditor } from './testkit';

const text = (value: string, mark?: string): DocNode => ({ type: 'text', text: value, ...(mark ? { marks: [{ type: mark }] } : {}) });
const paragraph = (value: string): DocNode => ({ type: 'paragraph', content: [text(value)] });
const cells = (type: string, values: string[]): DocNode => ({ type: 'tableRow', content: values.map((v) => ({ type, content: [paragraph(v)] })) });
const fixtureParagraph = () => ({
  type: 'paragraph',
  content: [text('A paragraph with '), text('bold', 'bold'), text(', a '), { type: 'pageLink', attrs: { id: 'page-link', label: 'Link' } }, text(' and some '), text('code', 'code'), text(' in it, long enough to be a real line of text.')],
} satisfies DocNode);

// FixtureDoc.fixtureBlock() of the Swift host: heading, a paragraph with bold, page link and code, a bullet
// list with a nested item, and a three-column table
const fixtureBlock = (): DocNode[] => [
  { type: 'heading', attrs: { level: 2 }, content: [text('Section heading')] },
  fixtureParagraph(),
  { type: 'bulletList', content: [{ type: 'listItem', content: [paragraph('item one')] }, { type: 'listItem', content: [paragraph('item two'), { type: 'bulletList', content: [{ type: 'listItem', content: [paragraph('nested')] }] }] }] },
  { type: 'table', content: [cells('tableHeader', ['a', 'b', 'c']), cells('tableCell', ['1', '2', '3'])] },
];
const fixtureDoc = (): DocNode => ({ type: 'doc', content: [...fixtureBlock(), ...fixtureBlock()] });

// HostMessage.mirror(_:) of the fixture: v1 fields only, icon and parent null when absent
const fixtureMirror = {
  type: 'mirror',
  pages: [
    { id: 'page-1', path: 'Fixture.md', title: 'Fixture', icon: null, parent: null },
    { id: 'page-link', path: 'Link.md', title: 'Link', icon: null, parent: null },
    { id: 'page-ideas', path: 'Notes/Ideas.md', title: 'Ideas', icon: '💡', parent: null },
    { id: 'page-journal', path: 'Notes/Journal.md', title: 'Journal', icon: null, parent: 'page-ideas' },
  ],
};
const REVISION_1 = 'a'.repeat(64);
const REVISION_2 = 'b'.repeat(64);
const fixtureLoad = () => ({ type: 'loadPage', pageId: 'page-1', revision: REVISION_1, doc: fixtureDoc(), readOnly: false, generation: 1 });

let editors: Editor[] = [];
afterEach(() => {
  for (const editor of editors) if (!editor.isDestroyed) editor.destroy();
  editors = [];
  vi.useRealTimers();
});

function host() {
  const posted: Record<string, unknown>[] = [];
  const bridge = new EditorBridge({ post: (message) => posted.push(message), request: () => Promise.reject(new Error('No host')) }, new KeystrokeMeter(new EventTarget()));
  // what PageEditor does once the page is in the window
  const mount = (): Editor => {
    const session = bridge.snapshot()!.session;
    const editor = makeEditor(session);
    editors.push(editor);
    session.attach(editor);
    bridge.filled(editor);
    return editor;
  };
  return { bridge, posted, mount, errors: () => posted.filter((m) => m.type === 'log' && m.level === 'error') };
}

describe('the fixture host', () => {
  it('mirror then loadPage with a generation reaches ready on a clean page', async () => {
    const { bridge, posted, mount, errors } = host();
    bridge.receive(fixtureMirror);
    bridge.receive(fixtureLoad());
    expect(errors()).toEqual([]);
    expect(bridge.snapshot()).toMatchObject({ pageId: 'page-1', readOnly: false });
    const session = bridge.snapshot()!.session;
    expect(session.generation).toBe(1);
    mount();
    await vi.waitFor(() => expect(posted.some((m) => m.type === 'ready')).toBe(true));
    expect(session.phase).toBe('clean');
    expect(session.blockIds().slice(0, 2)).toEqual(['b1-0', 'b1-1']);
    expect(errors()).toEqual([]);
  });

  it('writes only the selected word as bold, preserves the range, and settles on the fixture ack', () => {
    vi.useFakeTimers();
    const { bridge, posted, mount, errors } = host();
    bridge.receive(fixtureMirror);
    bridge.receive(fixtureLoad());
    const editor = mount();
    const session = bridge.snapshot()!.session;
    bridge.receive({ type: 'formatBar', enabled: true });
    const from = insideBlock(editor, 5, 2);
    const to = from + 'paragraph'.length;
    editor.commands.setTextSelection({ from, to });
    const formatted = bridge.receive({ type: 'format', action: 'bold' });
    bridge.receive({ type: 'formatBar', enabled: false });
    expect(formatted).toEqual({ ok: true });
    expect(editor.state.selection).toMatchObject({ from, to });
    expect(session.phase).toBe('dirty');
    vi.advanceTimersByTime(COMMIT_DELAY_MS + 1);
    const write = posted.find((m) => m.type === 'write');
    const original = fixtureParagraph();
    expect(write).toMatchObject({
      baseRevision: REVISION_1,
      blocks: [{
        id: 'b1-5',
        node: {
          ...original,
          content: [text('A '), text('paragraph', 'bold'), text(' with '), ...original.content.slice(1)],
        },
      }],
    });
    expect(write?.order).toBeUndefined();
    expect(session.phase).toBe('in-flight');
    // HostMessage.ack(requestId:ok:revision:error:outcome:) of the fixture host
    bridge.receive({ type: 'ack', requestId: write!.requestId, ok: true, revision: REVISION_2, outcome: 'applied' });
    expect(session.phase).toBe('clean');
    expect(session.baseRevision).toBe(REVISION_2);
    expect(errors()).toEqual([]);
  });

  it('asks the agent about the picked words when the bar asks, and about nothing when none are picked', () => {
    const { bridge, posted, mount } = host();
    bridge.receive(fixtureMirror);
    bridge.receive(fixtureLoad());
    const editor = mount();
    bridge.receive({ type: 'formatBar', enabled: true });
    const from = insideBlock(editor, 5, 2);
    editor.commands.setTextSelection(from);
    expect(bridge.receive({ type: 'format', action: 'askAgent' })).toEqual({ ok: false });
    editor.commands.setTextSelection({ from, to: from + 'paragraph'.length });
    const doc = editor.getJSON();
    expect(bridge.receive({ type: 'format', action: 'askAgent' })).toEqual({ ok: true });
    bridge.receive({ type: 'formatBar', enabled: false });
    expect(posted.filter((m) => m.type === 'askAgent')).toEqual([
      { type: 'askAgent', pageId: bridge.snapshot()!.pageId, prompt: '', context: { selection: 'paragraph' } },
    ]);
    expect(editor.getJSON()).toEqual(doc);
  });

  it('a loadPage without the host generation is rejected and the page never loads', () => {
    const { bridge, posted } = host();
    const { generation: _generation, ...withoutGeneration } = fixtureLoad();
    bridge.receive(withoutGeneration);
    expect(bridge.snapshot()).toBeNull();
    expect(posted.at(-1)).toMatchObject({ type: 'log', level: 'error', text: expect.stringContaining('generation') });
  });
});
