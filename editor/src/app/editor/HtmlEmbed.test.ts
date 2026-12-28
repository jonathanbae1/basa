// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { HtmlEmbed, openHtmlFile, setEmbedTransport } from './HtmlEmbed';
import { notifyFilesChanged } from '../../host/attachments';
import { FileAttachment, Image, mediaKind } from './Media';
import { setHost } from '../../host/EditorHost';
import { DEFAULT_PREFERENCES } from '../../host/preferences';
import type { EditorHost } from '../../host/EditorHost';

let editor: Editor | undefined;
afterEach(() => {
  editor?.destroy();
  editor = undefined;
  Reflect.deleteProperty(window, 'basaResourceBases');
  vi.unstubAllGlobals();
});

const FILES_BASE = 'https://files.test/내 파일 #%/dir/';
const EMBED_BASE = 'https://embed.test/내 파일 #%/frames/';
function injectBases() {
  Object.defineProperty(window, 'basaResourceBases', {
    value: Object.freeze({ files: FILES_BASE, embed: EMBED_BASE }),
    configurable: true,
  });
}
const flushMicrotasks = async () => { for (let i = 0; i < 6; i++) await Promise.resolve(); };

function mount(html = '<script>test()</script>') {
  editor = new Editor({
    element: document.createElement('div'),
    extensions: [StarterKit, HtmlEmbed],
    content: { type: 'doc', content: [{ type: 'htmlEmbed', attrs: { html } }] },
  });
  return editor;
}

describe('HTML embed', () => {
  it('round trips the schema and never injects source into the main document', () => {
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    const html = '<script>test()</script>';
    const instance = mount(html);
    expect(instance.getJSON().content?.[0]).toEqual({ type: 'htmlEmbed', attrs: { html } });
    expect(instance.view.dom.querySelector('script')).toBeNull();
  });

  it('uses only allow-scripts and loads only after registration succeeds', async () => {
    const promiseConstructor = Promise as unknown as { withResolvers<T>(): { promise: Promise<T>; resolve(value: T): void } };
    const { promise, resolve } = promiseConstructor.withResolvers<unknown>();
    const request = vi.fn((_message: Record<string, unknown>) => promise);
    setEmbedTransport({ request });
    const instance = mount();
    const frame = instance.view.dom.querySelector('iframe')!;
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    expect(frame.hasAttribute('src')).toBe(false);
    const message = request.mock.calls[0]![0] as { embedId: string; html: string; type: string };
    expect(message).toMatchObject({ type: 'embedContent', html: '<script>test()</script>' });
    resolve({ ok: true });
    await Promise.resolve();
    expect(frame.getAttribute('src')).toBe(`basa://embed/${message.embedId}`);
  });

  it('accepts only finite nonnegative height messages from its own iframe and caps them', () => {
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    const frame = mount().view.dom.querySelector('iframe')!;
    const send = (height: unknown, source: Window | null = frame.contentWindow) => window.dispatchEvent(new MessageEvent('message', { source, data: { type: 'embed-height', height } }));
    send(250); expect(frame.style.height).toBe('250px');
    send(Infinity); send(-1); send('500'); send(500, window); expect(frame.style.height).toBe('250px');
    send(20000); expect(frame.style.height).toBe('10000px');
  });

  it('loads embeds under an injected embed base, refusing failures and stale replies', async () => {
    injectBases();
    const request = vi.fn().mockResolvedValue({ ok: true });
    setEmbedTransport({ request });
    const instance = mount();
    const frame = instance.view.dom.querySelector('iframe')!;
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    await flushMicrotasks();
    const message = request.mock.calls[0]![0] as { embedId: string };
    expect(frame.getAttribute('src')).toBe(`${EMBED_BASE}${message.embedId}`);
    request.mockResolvedValueOnce({ ok: false });
    instance.view.dispatch(instance.state.tr.setNodeMarkup(0, undefined, { html: '<p>refused</p>' }));
    await flushMicrotasks();
    expect(frame.hasAttribute('src')).toBe(false);
    const promiseConstructor = Promise as unknown as { withResolvers<T>(): { promise: Promise<T>; resolve(value: T): void } };
    const { promise: stale, resolve: resolveStale } = promiseConstructor.withResolvers<unknown>();
    request.mockReturnValueOnce(stale);
    instance.view.dispatch(instance.state.tr.setNodeMarkup(0, undefined, { html: '<p>first</p>' }));
    instance.view.dispatch(instance.state.tr.setNodeMarkup(0, undefined, { html: '<p>second</p>' }));
    await flushMicrotasks();
    const calls = request.mock.calls.map((call) => call[0] as { embedId: string; html: string });
    const first = calls.find((entry) => entry.html === '<p>first</p>')!;
    const second = calls.find((entry) => entry.html === '<p>second</p>')!;
    expect(frame.getAttribute('src')).toBe(`${EMBED_BASE}${second.embedId}`);
    resolveStale({ ok: true });
    await flushMicrotasks();
    expect(frame.getAttribute('src')).toBe(`${EMBED_BASE}${second.embedId}`);
    expect(frame.getAttribute('src')).not.toBe(`${EMBED_BASE}${first.embedId}`);
  });

  it('edits the source via the host dialog', () => {
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    const openDialog = vi.fn();
    setHost({ openDialog } as unknown as EditorHost);
    const instance = mount('old');
    instance.view.dom.querySelector('button')!.click();
    const dialog = openDialog.mock.calls[0]![0];
    expect(dialog).toMatchObject({ kind: 'source', value: 'old', language: 'markdown' });
    dialog.onSave('new');
    expect(instance.getJSON().content?.[0]?.attrs?.html).toBe('new');
  });

  it('shows the new source after an edit, under the id of the new source', async () => {
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    const instance = mount('<p>one</p>');
    const frame = instance.view.dom.querySelector('iframe')!;
    await Promise.resolve();
    const first = frame.getAttribute('src');
    expect(first).toMatch(/^basa:\/\/embed\/[0-9a-f]{16}$/);
    instance.view.dispatch(instance.state.tr.setNodeMarkup(0, undefined, { html: '<p>two</p>' }));
    await Promise.resolve();
    expect(instance.view.dom.querySelector('iframe')).toBe(frame);
    expect(request.mock.calls[1]![0]).toMatchObject({ type: 'embedContent', html: '<p>two</p>' });
    expect(frame.getAttribute('src')).not.toBe(first);
  });

  it('keeps the source of a block through copy and paste', () => {
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    const html = '<style>p::after { content: "`\'\"" }</style>\n<script>if (a < b && c) test("x")</script>\n\n```fence```\n';
    const instance = mount(html);
    // the paste goes into an empty paragraph after the block, so that it adds a second block
    instance.commands.insertContentAt(instance.state.doc.content.size, { type: 'paragraph' });
    const { dom } = instance.view.serializeForClipboard(instance.state.doc.slice(0, 1));
    instance.commands.setTextSelection(instance.state.doc.content.size - 1);
    instance.view.pasteHTML(dom.innerHTML);
    const blocks = instance.getJSON().content ?? [];
    expect(blocks.filter((block) => block.type === 'htmlEmbed').map((block) => block.attrs?.html)).toEqual([html, html]);
  });

  it('starts at a default height and has a light background so unstyled text stays readable', () => {
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    const frame = mount().view.dom.querySelector('iframe')!;
    expect(frame.style.height).toBe('240px');
    expect(frame.style.background).toBe('#fff');
  });
});

describe('HTML file embed', () => {
  function mountFile(fileId: string, name: string) {
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, FileAttachment],
      content: { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId, name, size: 10 } }] },
    });
    return editor;
  }

  it('is a media kind', () => {
    expect(mediaKind('demo.html')).toBe('html');
    expect(mediaKind('Demo.HTM')).toBe('html');
    expect(mediaKind('notes.txt')).toBeNull();
  });

  it('shows an .html attachment in a sandboxed frame served from the folder of the file', async () => {
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES } as unknown as EditorHost);
    const instance = mountFile('attachments/my demo.html', 'my demo.html');
    await new Promise((resolve) => setTimeout(resolve, 0));
    const frame = instance.view.dom.querySelector('iframe')!;
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    const message = request.mock.calls.map((call) => call[0]).find((m) => m.type === 'embedFolder') as { type: string; embedId: string; folder: string };
    expect(message).toMatchObject({ type: 'embedFolder', folder: 'attachments' });
    expect(frame.getAttribute('src')).toBe(`basa://embed/${message.embedId}/my%20demo.html`);
    const bar = instance.view.dom.querySelector('.file-block')!;
    expect(bar.compareDocumentPosition(frame) & Node.DOCUMENT_POSITION_FOLLOWING, 'the file row is above its frame').toBeTruthy();
  });

  it('serves an .html attachment from an injected embed base with the same sandbox and encoding', async () => {
    injectBases();
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES } as unknown as EditorHost);
    const instance = mountFile('attachments/my #1%한.html', 'my #1%한.html');
    await flushMicrotasks();
    const frame = instance.view.dom.querySelector('iframe')!;
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    const message = request.mock.calls.map((call) => call[0]).find((m) => m.type === 'embedFolder') as { embedId: string; folder: string };
    expect(message.folder).toBe('attachments');
    expect(frame.getAttribute('src')).toBe(`${EMBED_BASE}${message.embedId}/my%20%231%25%ED%95%9C.html`);
  });

  it('leaves the frame empty and marks the block when the host refuses the folder', async () => {
    setEmbedTransport({ request: vi.fn((message: Record<string, unknown>) => Promise.resolve({ ok: message.type === 'fileExists' })) });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES } as unknown as EditorHost);
    const instance = mountFile('demo.html', 'demo.html');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(instance.view.dom.querySelector('iframe')!.hasAttribute('src')).toBe(false);
    expect(instance.view.dom.querySelector('.media-block')!.classList.contains('is-missing')).toBe(true);
  });

  it('registers the vault root as the empty folder', async () => {
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES } as unknown as EditorHost);
    mountFile('demo.html', 'demo.html');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(request.mock.calls.map((call) => call[0]).find((m) => m.type === 'embedFolder')).toMatchObject({ type: 'embedFolder', folder: '' });
  });

  it('has an Open on every frame that asks the host to show the file as a page, and keeps Save a copy', async () => {
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES } as unknown as EditorHost);
    const instance = mountFile('attachments/my demo.html', 'my demo.html');
    await new Promise((resolve) => setTimeout(resolve, 0));
    const buttons = [...instance.view.dom.querySelectorAll<HTMLButtonElement>('.file-block button')];
    expect(buttons.map((button) => button.textContent)).toEqual(['Open', 'Save a copy']);
    buttons[0]!.click();
    expect(request.mock.calls.at(-1)![0]).toEqual({ type: 'openHtmlFile', path: 'attachments/my demo.html' });
  });

  it('has an Open on a file linked like a picture, with the path resolved from the page', async () => {
    const request = vi.fn((_message: Record<string, unknown>) => Promise.resolve({ ok: true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES, currentPageId: () => null } as unknown as EditorHost);
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, Image],
      content: { type: 'doc', content: [{ type: 'image', attrs: { src: './dash.html', alt: '' } }] },
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    const open = editor.view.dom.querySelector<HTMLButtonElement>('.media-html button')!;
    const linkedFrame = editor.view.dom.querySelector('.media-html iframe')!;
    expect(open.compareDocumentPosition(linkedFrame) & Node.DOCUMENT_POSITION_FOLLOWING, 'Open is above the frame').toBeTruthy();
    expect(open.textContent).toBe('Open');
    open.click();
    expect(request.mock.calls.at(-1)![0]).toEqual({ type: 'openHtmlFile', path: 'dash.html' });
  });

  it('measures a file size with HEAD only under the injected files base, never another HTTPS URL', async () => {
    injectBases();
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, headers: { get: (name: string) => name === 'Content-Length' ? '2048' : null } });
    vi.stubGlobal('fetch', fetchMock);
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: true }) });
    setHost({
      getPreferences: () => DEFAULT_PREFERENCES,
      fileUrl: (id: string) => `${FILES_BASE}${id.split('/').map(encodeURIComponent).join('/')}`,
    } as unknown as EditorHost);
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, FileAttachment],
      content: { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId: 'attachments/notes #1%.txt', name: 'notes #1%.txt', size: 0 } }] },
    });
    await flushMicrotasks();
    expect(fetchMock).toHaveBeenCalledWith(`${FILES_BASE}attachments/notes%20%231%25.txt`, { method: 'HEAD' });
    expect(editor.view.dom.querySelector('.file-meta')!.textContent).toBe('2 KB');
    editor.destroy();
    editor = undefined;
    fetchMock.mockClear();
    setHost({ getPreferences: () => DEFAULT_PREFERENCES, fileUrl: () => 'https://example.com/notes.txt' } as unknown as EditorHost);
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, FileAttachment],
      content: { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId: 'attachments/remote.txt', name: 'remote.txt', size: 0 } }] },
    });
    await flushMicrotasks();
    expect(fetchMock).not.toHaveBeenCalled();
    expect(editor.view.dom.querySelector('.file-meta')!.textContent).toBe('');
  });

  it('says so when the host does not open the file', async () => {
    const toast = vi.fn();
    setEmbedTransport({ request: vi.fn().mockResolvedValue({ ok: false }) });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES, toast } as unknown as EditorHost);
    await openHtmlFile('gone.html');
    expect(toast).toHaveBeenCalledWith('This file is missing from your workspace.', { tone: 'error' });
  });
});

describe('PDF attachment under injected bases', () => {
  it('offers Open instead of an iframe, gates it while unsynced, and keeps the row and Save a copy', async () => {
    injectBases();
    const path = 'attachments/my #1%한.pdf';
    const there = new Set<string>();
    const request = vi.fn((message: Record<string, unknown>) =>
      Promise.resolve({ ok: message.type === 'fileExists' ? there.has(String(message.path)) : true }));
    const openVaultLink = vi.fn().mockResolvedValue(true);
    setEmbedTransport({ request });
    setHost({
      getPreferences: () => DEFAULT_PREFERENCES,
      fileUrl: (id: string) => `${FILES_BASE}${id.split('/').map(encodeURIComponent).join('/')}`,
      openVaultLink,
      toast: vi.fn(),
    } as unknown as EditorHost);
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, FileAttachment],
      content: { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId: path, name: 'my #1%한.pdf', size: 10 } }] },
    });
    await flushMicrotasks();
    const row = editor.view.dom.querySelector('.file-block')!;
    expect([...row.querySelectorAll<HTMLButtonElement>('button')].map((button) => button.textContent)).toEqual(['Open', 'Save a copy']);
    const open = row.querySelector<HTMLButtonElement>('.file-open')!;
    expect(open.disabled).toBe(true);
    expect(editor.view.dom.querySelector('iframe')).toBeNull();
    expect(editor.view.dom.querySelector('.file-unsynced')!.textContent).toBe('Not synced yet');
    open.click();
    await flushMicrotasks();
    expect(openVaultLink).not.toHaveBeenCalled();
    there.add(path);
    notifyFilesChanged([path]);
    await flushMicrotasks();
    expect(editor.view.dom.querySelector('.file-unsynced')).toBeNull();
    expect(open.disabled).toBe(false);
    open.click();
    expect(openVaultLink).toHaveBeenCalledWith('/attachments/my%20%231%25%ED%95%9C.pdf', null);
  });
});

// A page can be adopted by sync before a file it links. The core then loads the link as the attachment it will be, with the
// file's vault path as its id (`crates/ffi` `hub_sync` test: the `loadPage` doc of `[d](../attachments/d.html)` with no file).
describe('an attachment whose file sync has not brought yet', () => {
  const PATH = 'attachments/d.html';
  const loaded = { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId: PATH, name: 'd.html' } }] };
  const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0)); };

  function mountLoaded(doc: unknown = loaded, present: string[] = []) {
    const there = new Set<string>(present);
    const request = vi.fn((message: Record<string, unknown>) =>
      Promise.resolve({ ok: message.type === 'fileExists' ? there.has(String(message.path)) : true }));
    setEmbedTransport({ request });
    setHost({ getPreferences: () => DEFAULT_PREFERENCES, fileUrl: (id: string) => `basa://files/${id}` } as unknown as EditorHost);
    editor = new Editor({ element: document.createElement('div'), extensions: [StarterKit, FileAttachment], content: doc as never });
    const asked = () => request.mock.calls.filter(([message]) => message.type === 'fileExists').length;
    return { request, there, asked, dom: editor.view.dom };
  }

  it('says Not synced yet in place of the frame, and its Open opens nothing', async () => {
    const { request, dom } = mountLoaded();
    await settle();
    expect(dom.querySelector('.file-unsynced')!.textContent).toBe('Not synced yet');
    expect(dom.querySelector('.media-block')!.classList.contains('is-missing')).toBe(true);
    expect(dom.querySelector('iframe')!.hasAttribute('src')).toBe(false);
    const open = dom.querySelector<HTMLButtonElement>('.file-open')!;
    expect(open.disabled).toBe(true);
    open.click();
    await settle();
    expect(request.mock.calls.some(([message]) => message.type === 'openHtmlFile')).toBe(false);
  });

  it('fills in when filesChanged names its path, and then Open works; another path changes nothing', async () => {
    const { request, there, asked, dom } = mountLoaded();
    await settle();
    const before = asked();

    notifyFilesChanged(['attachments/other.html', 'Work/d.html']);
    await settle();
    expect(asked(), 'a path that is not its own is not looked up').toBe(before);
    expect(dom.querySelector('.file-unsynced')).not.toBeNull();
    expect(dom.querySelector('iframe')!.hasAttribute('src')).toBe(false);

    // named, but the file is still not there: nothing shown
    notifyFilesChanged([PATH]);
    await settle();
    expect(asked()).toBe(before + 1);
    expect(dom.querySelector('.file-unsynced')).not.toBeNull();

    there.add(PATH);
    notifyFilesChanged([PATH]);
    await settle();
    expect(dom.querySelector('.file-unsynced')).toBeNull();
    expect(dom.querySelector('.media-block')!.classList.contains('is-missing')).toBe(false);
    const embed = request.mock.calls.map(([message]) => message).find((m) => m.type === 'embedFolder') as { embedId: string; folder: string };
    expect(embed.folder).toBe('attachments');
    expect(dom.querySelector('iframe')!.getAttribute('src')).toBe(`basa://embed/${embed.embedId}/d.html`);
    const open = dom.querySelector<HTMLButtonElement>('.file-open')!;
    expect(open.disabled).toBe(false);
    open.click();
    expect(request.mock.calls.at(-1)![0]).toEqual({ type: 'openHtmlFile', path: PATH });
  });

  it('keeps one block per path: a second block of another file is not filled in by the first one\'s file', async () => {
    const two = { type: 'doc', content: [loaded.content[0], { type: 'fileAttachment', attrs: { fileId: 'attachments/e.html', name: 'e.html' } }] };
    const { there, dom } = mountLoaded(two);
    await settle();
    there.add(PATH);
    notifyFilesChanged([PATH]);
    await settle();
    const blocks = [...dom.querySelectorAll('.media-block')];
    expect(blocks.map((block) => block.querySelector('.file-unsynced') !== null)).toEqual([false, true]);
  });

  it('shows a missing player the same way and sets its source when the file arrives', async () => {
    const pdf = { type: 'doc', content: [{ type: 'fileAttachment', attrs: { fileId: 'attachments/p.pdf', name: 'p.pdf' } }] };
    const { there, dom } = mountLoaded(pdf);
    await settle();
    expect(dom.querySelector('.file-unsynced')!.textContent).toBe('Not synced yet');
    expect(dom.querySelector('iframe')!.hasAttribute('src')).toBe(false);
    there.add('attachments/p.pdf');
    notifyFilesChanged(['attachments/p.pdf']);
    await settle();
    expect(dom.querySelector('.file-unsynced')).toBeNull();
    expect(dom.querySelector('iframe')!.getAttribute('src')).toBe('basa://files/attachments/p.pdf');
  });

  it('shows a file that is there at once, without a notice', async () => {
    const { asked, dom } = mountLoaded(loaded, [PATH]);
    await settle();
    expect(dom.querySelector('.file-unsynced')).toBeNull();
    expect(dom.querySelector('iframe')!.hasAttribute('src')).toBe(true);
    expect(dom.querySelector<HTMLButtonElement>('.file-open')!.disabled).toBe(false);
    expect(asked()).toBe(1);
  });

  it('stops listening when the block goes', async () => {
    const { asked } = mountLoaded();
    await settle();
    editor!.destroy();
    editor = undefined;
    const before = asked();
    notifyFilesChanged([PATH]);
    await settle();
    expect(asked()).toBe(before);
  });
});
