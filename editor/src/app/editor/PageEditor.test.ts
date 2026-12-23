// @vitest-environment happy-dom
import { act, createElement, Fragment } from 'react';
import { AllSelection, NodeSelection, TextSelection } from '@tiptap/pm/state';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Editor } from '@tiptap/core';
import { EditorBridge } from '../../bridge/bridge';
import { setDebugTestMode } from '../../bridge/debug';
import { KeystrokeMeter } from '../../bridge/metrics';
import type { FlushReply } from '../../bridge/protocol';
import type { DocNode } from '../../core/model';
import { getState, run } from '../../host/workspace';
import { PageTitle } from '../components/PageTitle';
import { preloadOverlays } from '../components/lazyOverlay';
import { focusedEditor, ownsUndo } from './commits';
import { PageEditor } from './PageEditor';

const paragraph = (text: string): DocNode => ({ type: 'paragraph', content: [{ type: 'text', text }] });
const loadDoc = (local: string, remote: string): DocNode => ({ type: 'doc', content: [paragraph(local), paragraph(remote)] });
const callbacks: Array<() => void> = [];

beforeEach(() => { Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true }); });
afterEach(() => {
  for (const dispose of callbacks.splice(0)) dispose();
  setDebugTestMode(false);
  vi.useRealTimers();
});

async function mountBody() {
  // the commit timer never fires on its own, so each write comes from an explicit flush
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  const posted: Record<string, unknown>[] = [];
  const bridge = new EditorBridge({
    post: message => posted.push(message),
    request: async message => {
      posted.push(message);
      if (message.type === 'pageHtml') {
        return { html: '<h2>Field notes</h2><p>The specimen is under glass. <a href="#/page/other">Specimen index</a></p>' };
      }
      return message.type === 'toast' ? { action: false } : { ok: true, items: [] };
    },
  }, new KeystrokeMeter(new EventTarget()));
  const shell = document.createElement('div');
  shell.className = 'view';
  shell.innerHTML = '<div class="page-scroll"><article class="page"></article></div>';
  document.body.append(shell);
  const root = createRoot(shell.querySelector('article')!);
  const fills: Editor[] = [];
  const titleInput = { current: null as HTMLTextAreaElement | null };
  callbacks.push(() => { act(() => root.unmount()); shell.remove(); });

  const load = (pageId: string, generation: number, revision: string, doc: DocNode) => {
    bridge.receive({ type: 'loadPage', pageId, generation, revision, doc, readOnly: false });
  };
  const render = async ({ editable = true, find = null, title = false }: { editable?: boolean; find?: string | null; title?: boolean } = {}) => {
    const current = bridge.snapshot()!;
    await act(async () => root.render(createElement(Fragment, null,
      title ? createElement(PageTitle, { page: getState().pages[current.pageId]!, editable, onEnter: () => {}, inputRef: titleInput }) : null,
      createElement(PageEditor, { key: current.pageId, ...current, editable, find, onExitTop: () => {}, onFilled: editor => {
        fills.push(editor);
        bridge.filled(editor);
      } }),
    )));
  };
  const flush = () => bridge.receive({ type: 'flush', pageId: bridge.snapshot()!.pageId }) as FlushReply;
  const ack = (requestId: string | null, outcome: 'applied' | 'merged' | 'rejected', revision?: string) => bridge.receive({
    type: 'ack', requestId, ok: outcome !== 'rejected', outcome,
    ...(revision ? { revision } : { code: 'lock_timeout' }),
  });
  const patch = (fromRevision: string, toRevision: string, text: string) => bridge.receive({
    type: 'patch', pageId: 'p', fromRevision, toRevision, ops: [{ op: 'replace', id: 'b12-1', node: paragraph(text) }],
  });
  bridge.receive({ type: 'debugEnable' });
  bridge.receive({ type: 'mirror', pages: [{ id: 'p', path: 'Shared.md', title: 'Shared', icon: null, parent: null }] });
  load('p', 12, 'r0', loadDoc('alpha beta', 'other block'));
  await render();
  const editor = fills[0]!;
  const dom = editor.view.dom;
  const session = bridge.snapshot()!.session;
  const key = (letter: string) => {
    const mac = /Mac/.test(navigator.platform);
    const event = new KeyboardEvent('keydown', { key: letter, code: `Key${letter.toUpperCase()}`, ctrlKey: !mac, metaKey: mac, bubbles: true, cancelable: true });
    dom.dispatchEvent(event);
    return event.defaultPrevented;
  };
  const typeAt = (position: number, text: string) => act(() => { editor.commands.insertContentAt(position, text); });
  const writes = () => posted.filter(message => message.type === 'write');
  return { bridge, dom, editor, session, shell, posted, fills, key, typeAt, render, load, ack, patch, flush, writes, titleInput };
}

it('positions the caret relative to the mounted editor surface after React moves the view', async () => {
  const { editor, shell, bridge } = await mountBody();
  const surface = shell.querySelector<HTMLElement>('.editor-surface')!;
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.spyOn(editor.view, 'hasFocus').mockReturnValue(true);
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue(new DOMRect(30, 60, 500, 400));
  vi.spyOn(editor.view, 'coordsAtPos').mockReturnValue({ top: 80, bottom: 100, left: 45, right: 45 });
  callbacks.push(() => vi.restoreAllMocks());
  act(() => {
    bridge.receive({ type: 'preferencesChanged', values: { caretBlink: true, caretGlideMs: 80 } });
    editor.commands.setTextSelection(3);
  });
  expect(surface.classList.contains('has-own-caret')).toBe(true);
  expect(surface.querySelector<HTMLElement>('.own-caret')!.style.transform).toBe('translate(15px, 20px)');
});

it('peeks at a page link without navigating or changing the source, and still follows an ordinary click', async () => {
  await preloadOverlays();
  const page = await mountBody();
  page.bridge.receive({ type: 'mirror', pages: [
    { id: 'p', path: 'Shared.md', title: 'Shared', icon: null, parent: null },
    { id: 'source', path: 'Source.md', title: 'Source', icon: null, parent: null },
    { id: 'field', path: 'Field.md', title: 'Field', icon: null, parent: null },
  ] });
  page.load('source', 13, 'r1', {
    type: 'doc',
    content: [
      paragraph('Keep this selection.'),
      { type: 'paragraph', content: [{ type: 'pageLink', attrs: { id: 'field', label: 'Field', anchor: 'Field notes' } }] },
    ],
  });
  await page.render();
  const editor = page.fills.at(-1)!;
  await act(async () => {
    editor.commands.setTextSelection({ from: 1, to: 5 });
    editor.view.focus();
  });
  const link = editor.view.dom.querySelector<HTMLAnchorElement>('a.page-link[data-page-id="field"]')!;
  const before = editor.state.toJSON();
  const sent = page.posted.length;
  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"].page-peek');
  const press = (target: Element, value: string) => target.dispatchEvent(
    new KeyboardEvent('keydown', { key: value, bubbles: true, cancelable: true }),
  );

  await act(async () => {
    link.dispatchEvent(new MouseEvent('click', { altKey: true, bubbles: true, cancelable: true }));
  });
  expect(dialog()?.getAttribute('aria-label')).toBe('Preview: Field');
  expect(dialog()?.querySelector('.page-peek-body h2')?.textContent).toBe('Field notes');
  expect(dialog()?.textContent).toContain('The specimen is under glass.');
  expect(dialog()?.querySelector('.page-peek-body a')?.getAttribute('href')).toBeNull();
  expect(editor.state.toJSON()).toEqual(before);

  await act(async () => { press(dialog()!.querySelector('button')!, 'Escape'); });
  expect(dialog()).toBeNull();
  expect(document.activeElement).toBe(editor.view.dom);

  await act(async () => { link.focus(); press(link, ' '); });
  expect(dialog()?.textContent).toContain('The specimen is under glass.');
  await act(async () => { dialog()!.querySelector<HTMLButtonElement>('button[aria-label="Dismiss"]')!.click(); });
  expect(dialog()).toBeNull();
  expect(document.activeElement).toBe(link);
  expect(editor.state.toJSON()).toEqual(before);
  expect(page.posted.slice(sent).filter(({ type }) => type === 'write' || type === 'execute' || type === 'openPage')).toEqual([]);
  expect(page.posted.slice(sent).filter(({ type }) => type === 'pageHtml')).toEqual([
    { type: 'pageHtml', pageId: 'field', anchor: 'Field notes' },
    { type: 'pageHtml', pageId: 'field', anchor: 'Field notes' },
  ]);

  await act(async () => { link.click(); });
  expect(page.posted.at(-1)).toMatchObject({ type: 'openPage', pageId: 'field', anchor: 'Field notes' });
});

it('offers only usable page actions on a chip, including in reading mode', async () => {
  await preloadOverlays();
  const page = await mountBody();
  page.bridge.receive({ type: 'mirror', pages: [
    { id: 'p', path: 'Shared.md', title: 'Shared', icon: null, parent: null },
    { id: 'field', path: 'Work/Field.md', title: 'Field', icon: null, parent: null },
  ] });
  page.load('p', 13, 'r1', { type: 'doc', content: [
    { type: 'paragraph', content: [{ type: 'pageLink', attrs: { id: 'field', alias: 'Notes', anchor: 'Beds' } }] },
  ] });
  await page.render({ editable: false });
  const chip = page.shell.querySelector<HTMLAnchorElement>('a.page-link')!;
  const menu = async (tabs = false) => {
    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 });
    await act(async () => { chip.querySelector('.page-link-icon')!.dispatchEvent(event); });
    expect(event.defaultPrevented).toBe(true);
    const items = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
    expect(items.map(item => item.textContent)).toEqual([
      'Open link', ...(tabs ? ['Open in New Tab'] : []), 'Preview page', 'Copy link',
    ]);
    return items;
  };
  const choose = async (index: number) => {
    const items = await menu();
    await act(async () => { items[index]!.click(); });
  };
  await choose(2);
  expect(await navigator.clipboard.readText()).toBe('basa://page/field#Beds');
  await choose(1);
  expect(document.querySelector('.page-peek-body')?.textContent).toContain('The specimen is under glass.');
  expect(page.posted.some(msg => msg.type === 'openPage')).toBe(false);
  await act(async () => { document.querySelector<HTMLButtonElement>('.page-peek-head .button')!.click(); });
  await choose(0);
  expect(page.posted.filter(msg => msg.type === 'openPage')).toEqual(
    Array(2).fill({ type: 'openPage', pageId: 'field', anchor: 'Beds', find: null }),
  );
  await act(async () => {
    page.bridge.receive({ type: 'preferencesChanged', values: { canOpenPageInNewTab: true } });
  });
  const items = await menu(true);
  const start = page.posted.length;
  await act(async () => { items[1]!.click(); });
  expect(document.querySelector('[role="menu"]')).toBeNull();
  expect(page.posted.slice(start).filter(msg => msg.type === 'openPage')).toEqual([
    { type: 'openPage', pageId: 'field', anchor: 'Beds', find: null, newTab: true },
  ]);
  expect(page.writes()).toEqual([]);
});

it.each(['patch-first', 'write-first'] as const)('keeps both sides of an agent merge (%s) without filling again', async order => {
  const page = await mountBody();
  page.typeAt(2, ' local');
  const caret = page.editor.state.selection.from;
  if (order === 'patch-first') {
    expect(page.patch('r0', 'agent', 'agent text')).toEqual({ applied: true });
    const { requestId } = page.flush();
    expect(page.writes()).toEqual([expect.objectContaining({ requestId, baseRevision: 'agent' })]);
    page.ack(requestId, 'applied', 'merged');
  } else {
    const { requestId } = page.flush();
    expect(page.patch('r0', 'agent', 'agent text')).toEqual({ applied: false, reason: 'inflight' });
    page.ack(requestId, 'merged', 'agent');
    expect(page.patch('agent', 'merged', 'agent text')).toEqual({ applied: true });
  }
  expect(page.dom.textContent).toBe('a locallpha betaagent text');
  expect(page.editor.state.selection.from).toBe(caret);
  expect(page.session.generation).toBe(12);
  expect(page.fills).toEqual([page.editor]);
  expect(page.flush()).toMatchObject({ requestId: null, dirty: false });
});

it('commits through Mod-S with the timer held, then settles a late ack without losing the tail', async () => {
  const page = await mountBody();
  page.typeAt(1, 'alpha: ');
  expect(page.key('s')).toBe(true);
  page.typeAt(1, 'bravo: ');
  expect(page.key('s')).toBe(true);
  expect(page.flush()).toMatchObject({ requestId: 'w1', dirty: true });
  expect(page.writes()).toHaveLength(1);
  page.ack('w1', 'applied', 'r1');
  expect(page.flush()).toMatchObject({ requestId: 'w2', dirty: true });
  expect(page.writes()[1]).toMatchObject({ baseRevision: 'r1', blocks: [{ node: paragraph('bravo: alpha: alpha beta') }] });
  page.ack('w2', 'applied', 'r2');
  const visible = page.dom.textContent;
  const ids = page.session.blockIds();
  page.ack('w1', 'applied', 'r1');
  expect(page.session.baseRevision).toBe('r2');
  expect(page.session.generation).toBe(12);
  expect(page.session.blockIds()).toEqual(ids);
  expect(page.dom.textContent).toBe(visible);
  expect(page.flush()).toMatchObject({ requestId: null, dirty: false });
});

it('flushes edits made before reading mode and preserves the body until a refused leave save is retried', async () => {
  const page = await mountBody();
  page.typeAt(1, 'leaving: ');
  await page.render({ editable: false });
  expect(page.dom.getAttribute('contenteditable')).toBe('false');
  expect(page.fills).toEqual([page.editor]);
  const first = page.flush();
  expect(first).toMatchObject({ requestId: 'w1', dirty: true, view: { selection: expect.any(Object) } });
  page.ack(first.requestId, 'rejected');
  expect(page.dom.textContent).toContain('leaving: alpha beta');
  const retry = page.flush();
  expect(retry).toMatchObject({ requestId: 'w2', dirty: true });
  expect(page.writes().map(message => message.baseRevision)).toEqual(['r0', 'r0']);
  page.ack(retry.requestId, 'applied', 'r1');
  expect(page.flush()).toMatchObject({ requestId: null, dirty: false });
  page.load('next', 30, 'other', loadDoc('new page', 'clean'));
  await page.render();
  expect(page.editor.isDestroyed).toBe(true);
  expect(page.shell.querySelectorAll('.editor-host .tiptap')).toHaveLength(1);
  expect(page.fills[1]?.state.doc.textContent).toBe('new pageclean');
  expect(page.fills[1]?.commands.undo()).toBe(false);
});

it('posts title and property commands separately from the clean body flush', async () => {
  const page = await mountBody();
  await page.render({ title: true });
  const title = page.titleInput.current!;
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(title, 'New shared title');
    title.dispatchEvent(new Event('input', { bubbles: true }));
  });
  let flushed: FlushReply | undefined;
  act(() => { flushed = page.flush(); });
  expect(flushed).toMatchObject({ requestId: null, dirty: false });
  const rename = page.posted.find(message => message.type === 'execute');
  expect(rename).toMatchObject({ commands: [{ type: 'page.rename', id: 'p', title: 'New shared title' }] });
  act(() => { page.bridge.receive({ type: 'commandResult', commandId: rename!.commandId, ok: true }); });
  act(() => { expect(run({ type: 'page.setProperties', id: 'p', values: { Notes: 'settled by host' }, now: 0 }).ok).toBe(true); });
  const property = page.posted.filter(message => message.type === 'execute').at(-1)!;
  expect(property.commands).toMatchObject([{ type: 'page.setProperties', id: 'p' }]);
  expect(page.flush()).toMatchObject({ requestId: null, dirty: false });
  act(() => { page.bridge.receive({ type: 'commandResult', commandId: property.commandId, ok: false, error: 'lock_timeout' }); });
  expect(getState().pages['p']?.properties.Notes).toBeUndefined();
  expect(page.posted).toContainEqual(expect.objectContaining({ type: 'toast', message: 'lock_timeout' }));
  expect(page.writes()).toEqual([]);
});

it('protects Korean text through synthetic composition, resync and a newest-only parked load', async () => {
  const page = await mountBody();
  const event = (kind: string) => act(() => page.dom.dispatchEvent(new Event(kind, { bubbles: true })));
  event('compositionstart');
  page.typeAt(1, '한국어 입력을 시험합니다 ');
  expect(page.patch('r0', 'old-patch', 'ignored')).toEqual({ applied: false, reason: 'composing' });
  const sending = page.flush();
  expect(sending).toMatchObject({ requestId: 'w1', dirty: true });
  expect(page.patch('r0', 'old-patch', 'ignored')).toEqual({ applied: false, reason: 'inflight' });
  page.ack(sending.requestId, 'applied', 'r1');
  event('compositionend');
  expect(page.posted.filter(message => message.type === 'resync')).toEqual([{ type: 'resync', pageId: 'p' }]);
  expect(page.patch('r1', 'r2', 'agent fifth-block update')).toEqual({ applied: true });
  expect(page.dom.textContent).toBe('한국어 입력을 시험합니다 alpha betaagent fifth-block update');
  event('compositionstart');
  page.load('p', 13, 'old-load', loadDoc('old', 'ignored'));
  page.load('p', 14, 'new-load', loadDoc('new', 'loaded'));
  expect(page.session.baseRevision).toBe('r2');
  event('compositionend');
  expect(page.session.blockIds()).toEqual(['b14-0', 'b14-1']);
  expect(page.dom.textContent).toBe('newloaded');
  expect(page.fills).toEqual([page.editor]);
  expect(page.editor.commands.undo()).toBe(false);
});

it('routes find, link editing, block select-all and direction-specific undo to the real body', async () => {
  const page = await mountBody();
  expect(page.dom.closest('.editor-host > .editor-surface > .tiptap.ProseMirror.prose[role="textbox"]')).toBe(page.dom);
  expect(page.dom.getAttribute('aria-label')).toBe('Page content');
  expect(focusedEditor()).toBe(page.editor);
  expect(ownsUndo(page.dom)).toBe(false);
  page.typeAt(1, 'X');
  expect(ownsUndo(page.dom)).toBe(true);
  expect(ownsUndo(page.dom, 'redo')).toBe(false);
  expect(page.editor.commands.undo()).toBe(true);
  expect(ownsUndo(page.dom, 'redo')).toBe(true);
  await page.render({ find: 'OTHER' });
  const selected = () => page.editor.state.doc.textBetween(page.editor.state.selection.from, page.editor.state.selection.to);
  expect(selected()).toBe('other');
  act(() => { expect(page.key('f')).toBe(true); });
  const find = () => page.shell.querySelector<HTMLInputElement>('.find-bar input');
  expect(find()?.value).toBe('other');
  // The sibling bar queues a scroll on open. Let that frame run before closing it.
  await act(async () => { await new Promise<number>(resolve => requestAnimationFrame(resolve)); });
  act(() => page.shell.querySelector<HTMLButtonElement>('.find-bar button[aria-label*="Close"]')!.click());
  expect(find()).toBeNull();
  act(() => document.dispatchEvent(new CustomEvent('basa:find', { detail: 'not an editor seed' })));
  expect(find()).toBeNull();
  let link: Event | undefined;
  page.dom.addEventListener('basa:edit-link', event => { link = event; });
  page.editor.commands.setTextSelection({ from: 13, to: 18 });
  act(() => { expect(page.key('k')).toBe(true); });
  expect(link?.target).toBe(page.dom);
  expect(page.key('a')).toBe(true);
  expect(selected()).toBe('other block');
  expect(page.key('a')).toBe(true);
  expect(selected()).toBe('alpha betaother block');
});

it('prefers copied filenames to duplicate titles and leaves a missing qualified path literal', async () => {
  const page = await mountBody();
  page.bridge.receive({ type: 'mirror', pages: [
    { id: 'p', path: 'Shared.md', title: 'Shared', icon: null, parent: null },
    { id: 'other', path: 'Other/Field.md', title: 'Field', icon: null, parent: null },
    { id: 'field', path: 'Work/Field.md', title: 'Field', icon: null, parent: null },
    { id: 'first', path: 'Field.md', title: 'Field', icon: null, parent: null },
    { id: 'second', path: 'Field 2.md', title: 'Field', icon: null, parent: null },
    { id: 'named', path: 'Work/Notes.md', title: 'Notes', icon: null, parent: null },
  ] });
  const paste = (text: string) => act(() => {
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/plain', text);
    page.dom.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
  });
  paste('[[Work/Field#Beds]]');
  paste('[[Field 2]]');
  paste('[[Field]]');
  paste('[[Notes]]');
  paste('[[Missing/Field]]');
  expect(page.dom.textContent).toContain('[[Missing/Field]]');
  expect(Array.from(page.dom.querySelectorAll('a.page-link'), chip => chip.getAttribute('data-page-id')))
    .toEqual(['field', 'second', 'first', 'named']);
});

describe('inserting an answer', () => {
  const image = { type: 'image', attrs: { src: 'https://example.org/cat.png', alt: 'Cat' } };
  const attachment = { type: 'fileAttachment', attrs: { fileId: 'plan.pdf', name: 'plan.pdf', size: 9 } };
  const item = (text: string) => ({ type: 'listItem', content: [paragraph(text)] });
  const cell = (text: string) => ({ type: 'tableCell', content: [paragraph(text)] });
  const row = (...texts: string[]) => ({ type: 'tableRow', content: texts.map(cell) });
  const node = (type: string) => (editor: Editor) => {
    let at = -1;
    editor.state.doc.descendants((child, pos) => { if (child.type.name === type) at = pos; });
    return NodeSelection.create(editor.state.doc, at);
  };
  const caret = (text: string, offset: number) => (editor: Editor) => {
    let at = -1;
    editor.state.doc.descendants((child, pos) => { if (child.text === text) at = pos + offset; });
    return TextSelection.create(editor.state.doc, at);
  };
  const cases: Array<[string, DocNode[], (editor: Editor) => NodeSelection | TextSelection | AllSelection, string[]]> = [
    ['an image is selected', [paragraph('above'), image, paragraph('below')], node('image'), ['image']],
    ['the selected image ends the page', [paragraph('above'), image], node('image'), ['image']],
    ['two images stand together', [image, image], node('image'), ['image', 'image']],
    ['an attachment is selected', [paragraph('above'), attachment, paragraph('below')], node('fileAttachment'), ['fileAttachment']],
    ['the selected attachment is the whole page', [attachment], node('fileAttachment'), ['fileAttachment']],
    ['the caret ends the page', [paragraph('above'), paragraph('below')], caret('below', 5), []],
    ['everything is selected', [paragraph('above'), image], editor => new AllSelection(editor.state.doc), ['image']],
    ['the caret is in a table cell', [{ type: 'table', content: [row('one', 'two'), row('three', 'four')] }, paragraph('below')], caret('three', 5), ['table', 'tableRow', 'tableRow']],
    ['the caret is inside a list item', [{ type: 'bulletList', content: [item('first'), item('second')] }], caret('first', 5), ['listItem', 'listItem']],
  ];
  it.each(cases)('keeps the page whole and undoes in one step when %s', async (_name, content, select, kept) => {
    const page = await mountBody();
    page.bridge.receive({ type: 'mirror', pages: [
      { id: 'q', path: 'Q.md', title: 'Q', icon: null, parent: null },
      { id: 'garden', path: 'Garden.md', title: 'Garden', icon: null, parent: null },
    ] });
    page.load('q', 13, 'r1', { type: 'doc', content });
    await page.render();
    const editor = page.fills.at(-1)!;
    const tally = () => {
      const texts: string[] = [];
      const types: string[] = [];
      editor.state.doc.descendants(child => { if (child.isText) texts.push(child.text!); else types.push(child.type.name); });
      return { texts, types };
    };
    act(() => editor.view.dispatch(editor.state.tr.setSelection(select(editor))));
    const before = editor.getJSON();
    const { texts } = tally();
    let inserted: unknown;
    act(() => { inserted = page.bridge.receive({ type: 'insertMarkdown', pageId: 'q', markdown: 'Water it, see [[Garden]].\n\n- twice' }); });
    expect(inserted).toBe(true);
    const after = tally();
    expect(after.texts).toEqual(expect.arrayContaining([...texts, 'Water it, see ', 'twice']));
    for (const type of new Set(kept)) {
      expect(after.types.filter(name => name === type).length, type).toBeGreaterThanOrEqual(kept.filter(name => name === type).length);
    }
    expect(editor.view.dom.querySelector('a.page-link')?.getAttribute('data-page-id')).toBe('garden');
    act(() => { editor.commands.undo(); });
    expect(editor.getJSON()).toEqual(before);
  });
});

it('copies an image reference alongside the selected body text as Markdown', async () => {
  const page = await mountBody();
  page.editor.commands.insertContentAt(page.editor.state.doc.content.size, {
    type: 'image', attrs: { src: 'https://example.org/cat.png', alt: 'Cat' },
  });
  page.editor.view.dispatch(page.editor.state.tr.setSelection(new AllSelection(page.editor.state.doc)));
  const data = new DataTransfer();
  page.dom.dispatchEvent(new ClipboardEvent('copy', { clipboardData: data, bubbles: true, cancelable: true }));
  expect(data.getData('text/plain')).toContain('alpha beta\n\nother block\n\n![Cat](https://example.org/cat.png)');
});

it('renders slash suggestions from the body’s mounted extension', async () => {
  const page = await mountBody();
  await act(async () => { page.editor.commands.insertContentAt(1, '/'); });
  const menu = document.querySelector('.suggestion-menu[role="listbox"]');
  expect(menu?.textContent).toContain('Heading 1');
  await act(async () => {
    page.dom.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  });
  expect(document.querySelector('.suggestion-menu[role="listbox"]')).toBeNull();
});

// A click on a date mention leaves it selected as a node, and its menu opens. However the menu closes, the next character
// typed has to land after the mention instead of replacing it (the real click and the real typing are checked in WebKit).
describe('closing the menu of a date mention', () => {
  const DAY = '2099-01-05';
  const mention = { type: 'dateMention', attrs: { date: DAY } };
  const paragraphs = (editor: Editor) => (editor.getJSON() as DocNode).content!;

  // the page's text before the mention is "alpha beta"; the mention goes at the end of it, or in the middle
  async function clickMention(where: 'end' | 'middle') {
    const page = await mountBody();
    const at = where === 'end' ? 11 : 7;
    act(() => { page.editor.commands.insertContentAt(at, mention); });
    // the focus the browser gives a clicked contenteditable that has a tab index; the mousedown selects the node
    page.dom.tabIndex = 0;
    page.dom.focus();
    act(() => { page.editor.view.dispatch(page.editor.state.tr.setSelection(NodeSelection.create(page.editor.state.doc, at))); });
    const button = page.dom.querySelector<HTMLButtonElement>('button.date-mention')!;
    await act(async () => { button.click(); });
    await act(async () => {});
    expect(document.querySelector('[role="menu"][aria-label="Date"]')).not.toBeNull();
    return { ...page, at, button };
  }

  // the character typed through ProseMirror's own text input handling, as the browser's typing reaches it
  const type = (editor: Editor, text: string) => {
    const { from, to } = editor.state.selection;
    const handled = editor.view.someProp('handleTextInput', handler => handler(editor.view, from, to, text, () => editor.state.tr.insertText(text, from, to)));
    if (!handled) editor.view.dispatch(editor.state.tr.insertText(text, from, to));
  };
  const escape = () => act(async () => {
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  });
  const pressOutside = () => act(async () => void document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse', button: 0 })));
  const menuItem = (label: RegExp) => [...document.querySelectorAll<HTMLButtonElement>('[role="menu"] .menu-item')]
    .find(item => label.test(item.querySelector('.menu-label')?.textContent ?? ''))!;

  const expectCaretAfter = (page: Awaited<ReturnType<typeof clickMention>>) => {
    expect(page.editor.state.selection).toBeInstanceOf(TextSelection);
    expect(page.editor.state.selection.empty).toBe(true);
    expect(page.editor.state.selection.from).toBe(page.at + 1);
    expect(document.activeElement).toBe(page.dom);
    expect(document.querySelector('[role="menu"]')).toBeNull();
  };

  const mentionAt = (where: 'end' | 'middle') => where === 'end'
    ? [{ type: 'text', text: 'alpha beta' }, mention]
    : [{ type: 'text', text: 'alpha ' }, mention, { type: 'text', text: 'beta' }];
  // the first paragraph once Z has been typed after the mention
  const typedAfter = (where: 'end' | 'middle') => where === 'end'
    ? [...mentionAt('end'), { type: 'text', text: 'Z' }]
    : [{ type: 'text', text: 'alpha ' }, mention, { type: 'text', text: 'Zbeta' }];

  describe.each([['end'], ['middle']] as const)('with the mention at the %s of the text', where => {
    it.each([['Escape', escape], ['a press outside', pressOutside]] as const)('puts the caret after the mention on %s, and typing follows it', async (_name, close) => {
      const page = await clickMention(where);
      await close();
      expectCaretAfter(page);
      expect(paragraphs(page.editor)[0]!.content).toEqual(mentionAt(where));
      type(page.editor, 'Z');
      expect(paragraphs(page.editor)[0]!.content).toEqual(typedAfter(where));
      expect(paragraphs(page.editor)[1]!.content).toEqual(paragraph('other block').content);
    });

    it('does the same after a reminder is chosen from the menu', async () => {
      const page = await clickMention(where);
      await act(async () => { menuItem(/9:00/).click(); });
      await act(async () => {});
      expectCaretAfter(page);
      type(page.editor, 'Z');
      expect(paragraphs(page.editor)[0]!.content).toEqual(typedAfter(where));
    });
  });

  it('does the same when the menu hands over to the time picker and that is dismissed', async () => {
    const page = await clickMention('end');
    await act(async () => { menuItem(/another time/).click(); });
    await act(async () => {});
    expect(document.querySelector('.reminder-time')).not.toBeNull();
    expect(page.editor.state.selection).toBeInstanceOf(TextSelection);
    expect(page.editor.state.selection.from).toBe(page.at + 1);
    await act(async () => { [...document.querySelectorAll<HTMLButtonElement>('.reminder-time button')].find(b => b.textContent === 'Dismiss')!.click(); });
    await act(async () => {});
    expect(document.querySelector('.reminder-time')).toBeNull();
    expect(page.editor.state.selection).toBeInstanceOf(TextSelection);
    type(page.editor, 'Z');
    expect(paragraphs(page.editor)[0]!.content).toEqual(typedAfter('end'));
  });

  it('leaves a caret that is not on the mention where it is', async () => {
    const page = await clickMention('end');
    page.editor.view.dispatch(page.editor.state.tr.setSelection(TextSelection.create(page.editor.state.doc, 3)));
    await escape();
    expect(page.editor.state.selection.from).toBe(3);
    type(page.editor, 'Z');
    expect(paragraphs(page.editor)[0]!.content![0]).toEqual({ type: 'text', text: 'alZpha beta' });
    expect(paragraphs(page.editor)[0]!.content).toContainEqual(mention);
  });
});

it('opens a basa://page link in reading mode as a page of its own', async () => {
  const page = await mountBody();
  page.bridge.receive({ type: 'mirror', pages: [
    { id: 'p', path: 'Shared.md', title: 'Shared', icon: null, parent: null },
    { id: 'field', path: 'Work/Field.md', title: 'Field', icon: null, parent: null },
  ] });
  page.load('p', 14, 'r1', { type: 'doc', content: [
    { type: 'paragraph', content: [{ type: 'text', text: 'go', marks: [{ type: 'link', attrs: { href: 'basa://page/field#%5Eblk' } }] }] },
  ] });
  await page.render({ editable: false });
  const link = page.shell.querySelector<HTMLAnchorElement>('.tiptap a')!;
  expect(link.getAttribute('href')).toBe('basa://page/field#%5Eblk');
  await act(async () => {
    for (const type of ['mousedown', 'mouseup', 'click']) link.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0 }));
  });
  expect(page.posted.at(-1)).toMatchObject({ type: 'openPage', pageId: 'field', anchor: '^blk' });
});
