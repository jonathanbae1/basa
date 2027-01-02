// @vitest-environment happy-dom
import { Editor, Node, type AnyExtension } from '@tiptap/core';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { Editor as ReactEditor, EditorContent } from '@tiptap/react';
import StarterKit from '@tiptap/starter-kit';
import { setTimeout as nextTurn } from 'node:timers/promises';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi, type Mock } from 'vitest';
import tables from '../../../../spec/cases/inline-tables.json';
import { markdownToDoc, parseRich, type DocNode } from '../../core/loader';
import type { FileMeta } from '../../core/model';
import { docToMarkdown } from '../../core/markdown/serialize';
import { MAX_FILE_BYTES } from '../../host/attachments';
import { getHost, setHost, type Result } from '../../host/EditorHost';
import { applyMirror } from '../../host/mirror';
import { getPreferences } from '../../host/preferences';
import type { Dialog } from '../../host/ui';
import { loadEmoji, readRecent } from '../components/EmojiPicker';
import { BlockSelect, selectBlockRange } from './BlockSelect';
import { loadGrammars } from './codeHighlight';
import { Callout, FindReplace } from './Blocks';
import { EmojiSuggest, matchEmoji } from './EmojiSuggest';
import { audioSource, audioUrl, CodeBlock, editMathNear, Highlight, loadKatex, mathExtensions, MathViewTracker, RawBlock, Tags, TextColor } from './Extras';
import { FindBar } from './FindBar';
import { MarkdownPaste, looksLikeMarkdown } from './MarkdownPaste';
import { FileAttachment, FileDrop, Image, mediaNodes } from './Media';
import { PAGE_DRAG_TYPE, PageLink, viewOfAnchor } from './PageLink';
import { PasteMenu, pastedKind } from './PasteMenu';

// KaTeX selects its standards-mode renderer at import time. Happy DOM leaves
// the compatibility mode undefined without a navigation to the actual shell.
vi.hoisted(() => {
  Object.defineProperty(document, 'compatMode', { configurable: true, value: 'CSS1Compat' });
});

const baseHost = getHost();
const edits: Editor[] = [];
function mount(extensions: AnyExtension[], content?: object | string, code = true) {
  const element = document.createElement('div');
  document.body.append(element);
  const editor = new Editor({ element, content, extensions: [StarterKit.configure({ codeBlock: code ? {} : false, trailingNode: false }), ...extensions] });
  edits.push(editor);
  return editor;
}
function typeText(editor: Editor, input: string) {
  for (const letter of input) {
    const { from, to } = editor.state.selection;
    const view = editor.view;
    if (!view.someProp('handleTextInput', (handler) => handler(view, from, to, letter, () => view.state.tr.insertText(letter, from, to)))) {
      view.dispatch(view.state.tr.insertText(letter, from, to));
    }
  }
}
function paste(editor: Editor, text: string, html = '', files: File[] = []) {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  const payload: Record<string, string> = { 'text/plain': text, 'text/html': html };
  Object.defineProperty(event, 'clipboardData', { value: { getData: (kind: string) => payload[kind] ?? '', files } });
  editor.view.dom.dispatchEvent(event);
  return event;
}
function key(element: Element, key: string, shiftKey = false) {
  element.dispatchEvent(new KeyboardEvent('keydown', { key, shiftKey, bubbles: true, cancelable: true }));
}

afterEach(() => {
  for (const editor of edits.splice(0)) if (!editor.isDestroyed) editor.destroy();
  document.body.replaceChildren();
  localStorage.clear();
  applyMirror([]);
  setHost(baseHost);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('editor interactions', () => {
  it('classifies every recorded Markdown hint and pasted address', () => {
    for (const [text, accepted] of tables.markdownHints) expect(looksLikeMarkdown(String(text)), String(text)).toBe(accepted);
    for (const [text, kind] of tables.pastedAddresses) expect(pastedKind(String(text)), String(text)).toBe(kind);
  });

  it('round-trips opaque views and types the sampled wiki targets', () => {
    for (const [anchor, value] of tables.viewAnchors) expect(viewOfAnchor(anchor ?? null), String(anchor)).toBe(value);
    const dateMention = Node.create({ name: 'dateMention', group: 'inline', inline: true, atom: true,
      addAttributes: () => ({ date: { default: null } }), renderHTML: () => ['span'] });
    for (const row of tables.wikiTyping) {
      const editor = mount([PageLink.configure({ resolveTarget: (s) => s === 'Garden' ? 'garden' : null, getTitle: () => 'Garden today' }), dateMention]);
      typeText(editor, row.text);
      const contents = editor.getJSON().content?.[0]?.content;
      expect(contents ?? [], row.text).toEqual(row.doc[0]?.content ?? []);
      if (contents?.some(({ type }) => type === 'pageLink')) {
        const html = editor.getHTML();
        expect(html).toContain('class="page-link"');
        editor.commands.setContent(html);
        expect(editor.getJSON().content?.[0]?.content, row.text).toEqual(contents);
      }
    }
  });

  it('re-resolves a live unresolved wiki link without rewriting the atom', () => {
    let found = false;
    let title = 'Garden';
    let refresh = () => {};
    const open = vi.fn();
    const cleanup = vi.fn();
    const editor = mount([PageLink.configure({
      getTitle: () => title, resolveTarget: () => found ? 'garden' : null, open,
      subscribe: (listener) => { refresh = listener; return cleanup; },
    })], { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'pageLink', attrs: { label: 'Stored', target: 'Garden', anchor: 'view=Board' } }] }] });
    const before = editor.getJSON();
    const link = editor.view.dom.querySelector<HTMLAnchorElement>('a.page-link')!;
    expect(link.classList.contains('is-unresolved')).toBe(true);
    found = true;
    title = 'Renamed';
    refresh();
    expect(link.textContent).toContain('Renamed › Board');
    link.click();
    expect(open).toHaveBeenCalledWith('garden', null);
    expect(editor.getJSON()).toEqual(before);
    editor.destroy();
    expect(cleanup).toHaveBeenCalledOnce();
  });

  it('accepts a wiki suffix through the shared popup, using the title-only query', async () => {
    vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
    const findPages = vi.fn(() => [{ id: 'garden', title: 'Garden', path: 'A/Garden.md' }]);
    const editor = new ReactEditor({ extensions: [StarterKit, PageLink.configure({ findPages, getTitle: () => 'Garden' })] });
    edits.push(editor);
    const root = createRoot(document.body.appendChild(document.createElement('div')));
    try {
      await act(async () => root.render(<EditorContent editor={editor} />));
      await act(async () => { editor.view.focus(); typeText(editor, 'x![[Gar#Beds|Alias'); });
      await vi.waitFor(() => expect(document.querySelector('.suggestion-item')?.textContent).toContain('Garden › Beds'));
      expect(findPages).toHaveBeenLastCalledWith('Gar');
      await act(async () => key(editor.view.dom, 'Enter'));
      expect(editor.state.doc.firstChild?.toJSON().content).toMatchObject([
        { type: 'text', text: 'x' },
        { type: 'pageLink', attrs: { id: 'garden', anchor: 'Beds', label: 'Alias', alias: 'Alias', embed: true } },
        { type: 'text', text: ' ' },
      ]);
    } finally { await act(async () => root.unmount()); }
  });

  it('accepts a bare sidebar page id at the drop coordinates, not its plain-text title', () => {
    const editor = mount([PageLink.configure({ getTitle: (id) => id === 'garden' ? 'Mirror Garden' : null })], '<p>before</p>');
    vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: 4, inside: 0 });
    const data = new DataTransfer();
    data.setData(PAGE_DRAG_TYPE, 'garden');
    data.setData('text/plain', 'Garden');
    const event = new Event('drop', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'dataTransfer', { value: data });
    editor.view.dom.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(editor.state.doc.firstChild?.toJSON().content).toMatchObject([
      { type: 'text', text: 'bef ' }, { type: 'pageLink', attrs: { id: 'garden', label: 'Mirror Garden' } },
      { type: 'text', text: ' ore' },
    ]);
  });

  it('ranks emoji by text, then recency, and does not truncate the helper', () => {
    const rows = [
      { unicode: '😀', label: 'grinning face', tags: ['smile'] },
      { unicode: '😄', label: 'smiling face with open mouth', tags: [] },
      { unicode: '😬', label: 'grimacing face', tags: [] },
      { unicode: '🌻', label: 'sunflower', tags: ['happy garden'] },
      { unicode: '🪴', label: 'potted plant', tags: ['garden'] },
    ].map((row, order) => ({ ...row, order, group: 0 }));
    for (const { q, normal, recent } of tables.emojiQueries) {
      expect(matchEmoji(rows, q).map(({ unicode }) => unicode), q).toEqual(normal);
      expect(matchEmoji(rows, q, ['😄']).map(({ unicode }) => unicode), q).toEqual(recent);
    }
    const peers = Array.from({ length: tables.emojiMatcherEqualRankCount }, (_, index) => ({ ...rows[0]!, unicode: `${index}` }));
    expect(matchEmoji(peers, 'grin')).toEqual(peers);
  });

  it('accepts a Unicode emoji from the shared keyed popup without adding a space', async () => {
    vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
    const editor = new ReactEditor({ extensions: [StarterKit.configure({ trailingNode: false }), EmojiSuggest] });
    edits.push(editor);
    const root = createRoot(document.body.appendChild(document.createElement('div')));
    await loadEmoji();
    try {
      await act(async () => root.render(<EditorContent editor={editor} />));
      await act(async () => { editor.view.focus(); typeText(editor, 'hello :smi'); });
      await vi.waitFor(() => expect(document.querySelectorAll('.suggestion-item')).toHaveLength(8));
      await act(async () => key(editor.view.dom, 'Enter'));
      expect(editor.getText()).toBe('hello 😊');
      expect(readRecent()[0]).toBe('😊');
    } finally { await act(async () => root.unmount()); }
  });

  it('types default highlight, removes explicit colors, and retains adjacent strong marks', () => {
    for (const row of tables.highlights.filter(({ text }) => !text.startsWith('`'))) {
      const editor = mount([Highlight, TextColor]);
      typeText(editor, row.text);
      expect(editor.getHTML(), row.text).toBe(row.html);
    }
    const selected = mount([Highlight, TextColor], '<p><strong>rich</strong> text</p>');
    selected.commands.setTextSelection({ from: 1, to: 5 });
    selected.chain().setTextColor('red').setHighlightColor('blue').run();
    expect(selected.getHTML()).toContain('text-red');
    expect(selected.getHTML()).toContain('bg-blue');
    selected.chain().setTextColor(null).setHighlightColor(null).run();
    expect(selected.getHTML()).toBe('<p><strong>rich</strong> text</p>');
  });

  it('edits raw Markdown literally, and parses only isolated raw audio', () => {
    let dialog: Dialog | undefined;
    setHost(Object.assign(Object.create(baseHost), { currentPageId: () => null, openDialog: (request: Dialog) => { dialog = request; } }));
    expect(audioSource('<AUDIO src="a&amp;b.m4a">')).toBe('a&b.m4a');
    expect(audioSource('<audio src="">')).toBe('');
    expect(audioSource('<audio src=a.m4a></audio>outside')).toBeNull();
    expect(audioUrl('a&b.m4a')).toBe('basa://files/a%26b.m4a');
    const editor = mount([RawBlock], { type: 'doc', content: [{ type: 'rawBlock', attrs: { text: '<div>raw</div>' } }] });
    const block = editor.view.dom.querySelector('.raw-block')!;
    expect(block.querySelector('pre')?.textContent).toBe('<div>raw</div>');
    block.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    expect(dialog).toMatchObject({ kind: 'source', language: 'markdown', value: '<div>raw</div>' });
    if (dialog?.kind === 'source') dialog.onSave('<video src="clip.mp4"></video>');
    expect(editor.getJSON().content?.[0]?.attrs?.text).toBe('<video src="clip.mp4"></video>');
    expect(editor.view.dom.querySelector('video')).toBeNull();
  });

  it('cancels an empty display math dialog and preserves exact source for an existing atom', async () => {
    await loadKatex();
    let dialog: Dialog | undefined;
    setHost(Object.assign(Object.create(baseHost), { openDialog: (request: Dialog) => { dialog = request; } }));
    const editor = mount([...mathExtensions(), MathViewTracker]);
    typeText(editor, '$$');
    expect(dialog).toMatchObject({ kind: 'math', block: true, value: '' });
    if (dialog?.kind === 'math') dialog.onCancel?.();
    expect(editor.getHTML()).toBe('<p></p>');
    typeText(editor, '$x$');
    const math = editor.view.dom.querySelector('[data-type="inline-math"]')!;
    expect(math.querySelector('.katex')).not.toBeNull();
    math.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    expect(dialog).toMatchObject({ kind: 'math', block: false, value: 'x' });
    editMathNear(editor, 1);
    expect(dialog).toMatchObject({ kind: 'math', block: false, value: 'x' });
    if (dialog?.kind === 'math') dialog.onSave('  z  ');
    expect(editor.getJSON().content?.[0]?.content?.[0]).toMatchObject({ type: 'inlineMath', attrs: { latex: '  z  ' } });
  });

  it('updates syntax for an edit outside the selection and keeps the next block highlighted', async () => {
    const editor = mount([CodeBlock], '<p>Notes</p><pre><code class="language-javascript">const a = 1</code></pre><pre><code class="language-javascript">let b = 2</code></pre>', false);
    await loadGrammars();
    const keywords = () => [...editor.view.dom.querySelectorAll('.hljs-keyword')].map(span => span.textContent);
    expect(keywords()).toEqual(['const', 'let']);
    editor.commands.setTextSelection(2);
    editor.commands.insertContent('ew');
    const start = editor.state.doc.firstChild!.nodeSize + 1;
    editor.view.dispatch(editor.state.tr.insertText('return', start, start + 5));
    expect(keywords()).toEqual(['return', 'let']);
    editor.view.dispatch(editor.state.tr.delete(start, start + 6));
    expect(keywords()).toEqual(['let']);
    editor.commands.splitBlock();
    expect(keywords()).toEqual(['let']);
    const code = editor.state.doc.child(0).nodeSize + editor.state.doc.child(1).nodeSize;
    editor.view.dispatch(editor.state.tr.delete(code + 1, code + editor.state.doc.child(2).nodeSize + 5));
    expect(keywords()).toEqual([]);
  });

  it('uses the observed code-language options and keeps unknown languages', () => {
    const editor = mount([CodeBlock], undefined, false);
    typeText(editor, '```fake ');
    const select = editor.view.dom.querySelector<HTMLSelectElement>('.code-language')!;
    const values = Array.from(select.options, ({ value }) => value);
    expect(values).toEqual([...tables.codeLanguages, 'fake']);
    expect(select.value).toBe('fake');
    expect(editor.getHTML()).toBe('<pre spellcheck="false"><code class="language-fake"></code></pre>');
    const set = vi.fn();
    const preferences = getPreferences();
    setHost(Object.assign(Object.create(baseHost), { getPreferences: () => preferences, setPreferences: set }));
    select.value = 'javascript';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    expect(set).toHaveBeenCalledWith({ codeLanguage: 'javascript' });
    expect(editor.getJSON().content?.[0]?.attrs?.language).toBe('javascript');
  });

  it('keeps tags out of code, links and numeric tokens and retains the original case', () => {
    const editor = mount([Tags(() => {})], '<p>#a #Alpha/한글 #a_b-c #x.y (#near) #a/ #a//b #é <b>#bold</b> a#no #42 ##two <code>#code</code> <a href="https://example.test">#link</a></p>');
    const chips = [...editor.view.dom.querySelectorAll<HTMLElement>('.tag-chip')];
    expect(chips.map((chip) => [chip.textContent, chip.dataset.tag])).toEqual(tables.tagChips.map(([text, , tag]) => [text, tag]));
  });

  it('pastes a copied page as an inline link without changing unrelated content', () => {
    const resolvePage = (title: string) => title === 'Garden' ? 'garden' : null;
    const editor = mount([PageLink.configure({ getTitle: () => 'Garden' }), MarkdownPaste.configure({ resolvePage })], '<p>before after</p>');
    editor.commands.setTextSelection(8);
    paste(editor, '[[Garden]]');
    expect(editor.view.dom.querySelector('a.page-link')?.textContent).toContain('Garden');
    expect(editor.getJSON().content?.[0]?.content).toMatchObject([
      { type: 'text', text: 'before ' },
      { type: 'pageLink', attrs: { id: 'garden', label: 'Garden' } },
      { type: 'text', text: 'after' },
    ]);
    editor.commands.clearContent();
    paste(editor, '[[Garden#Beds|Flowers]]');
    expect(editor.getJSON().content?.[0]?.content).toMatchObject([
      { type: 'pageLink', attrs: { id: 'garden', anchor: 'Beds', alias: 'Flowers', label: 'Flowers' } },
    ]);
    for (const text of ['[[Missing]]', '[[Missing#Beds|**Flowers**]]', 'ordinary text', 'https://example.test']) {
      editor.commands.clearContent();
      paste(editor, text);
      expect(editor.getText()).toBe(text);
      expect(editor.view.dom.querySelector('a.page-link')).toBeNull();
    }
    editor.commands.clearContent();
    paste(editor, '**bold**');
    expect(editor.getHTML()).toBe('<p><strong>bold</strong></p>');
    editor.commands.setContent('<pre><code></code></pre>');
    editor.commands.setTextSelection(1);
    paste(editor, '[[Garden]]');
    expect(editor.getText()).toBe('[[Garden]]');
    expect(editor.view.dom.querySelector('a.page-link')).toBeNull();
  });

  it('reads inserted Markdown as Markdown while a paste of the same sentence stays text', () => {
    const resolvePage = (title: string) => title === 'Garden' ? 'garden' : null;
    const editor = mount([PageLink.configure({ getTitle: () => 'Garden' }), MarkdownPaste.configure({ resolvePage })], '<p>keep this</p>');
    const before = editor.getJSON();
    editor.commands.setTextSelection({ from: 1, to: 10 });
    expect(editor.commands.insertMarkdown('Water it, see [[Garden]].')).toBe(true);
    expect(editor.getText()).toContain('keep this');
    expect(editor.view.dom.querySelector('a.page-link')?.textContent).toContain('Garden');
    editor.commands.undo();
    expect(editor.getJSON()).toEqual(before);
    editor.commands.clearContent();
    paste(editor, 'Water it, see [[Garden]].');
    expect(editor.getText()).toBe('Water it, see [[Garden]].');
    expect(editor.view.dom.querySelector('a.page-link')).toBeNull();
    editor.commands.setContent('<pre><code></code></pre>');
    editor.commands.setTextSelection(1);
    editor.commands.insertMarkdown('if [[ -f a ]]');
    expect(editor.getText()).toBe('if [[ -f a ]]');
  });

  it('prefers rich HTML and converts only all-checkbox HTML bullet lists', () => {
    const editor = mount([TaskList, TaskItem, MarkdownPaste]);
    paste(editor, '# Heading', '<p><em>HTML</em></p>');
    expect(editor.getHTML()).toBe('<p><em>HTML</em></p>');
    editor.commands.clearContent();
    paste(editor, '', '<ul><li>[ ] A</li><li>[x] <b>B</b></li></ul>');
    const list = editor.getJSON().content?.[0];
    expect(list?.type).toBe('taskList');
    expect(list?.content?.map((item) => 'attrs' in item ? item.attrs?.checked : null)).toEqual([false, true]);
    expect(editor.getHTML()).toContain('<strong>B</strong>');
    editor.commands.clearContent();
    paste(editor, '', '<ul><li>[x] A</li><li>B</li></ul>');
    expect(editor.getJSON().content?.[0]?.type).toBe('bulletList');
    expect(editor.getText()).toContain('[x] A');
  });

  it('converts only the pasted local span; Escape leaves the pasted address intact', () => {
    const editor = mount([Image, PasteMenu], '<p>seed end</p>');
    editor.commands.setTextSelection(5);
    paste(editor, '/a.mp4');
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Play it here');
    key(editor.view.dom, 'Enter');
    expect(editor.getJSON().content?.map((node) => node.type)).toEqual(['paragraph', 'image', 'paragraph']);
    expect(editor.state.doc.firstChild?.textContent).toBe('seed');
    expect(editor.state.doc.lastChild?.textContent).toBe(' end');
    editor.commands.setTextSelection(2);
    paste(editor, '/a.png');
    key(editor.view.dom, 'Escape');
    expect(document.querySelector('.paste-menu')).toBeNull();
    expect(editor.state.doc.firstChild?.textContent).toBe('s/a.pngeed');
  });

  describe('a pasted web address', () => {
    const url = 'https://example.org/post';
    function offer(preview: Mock, text = url, content = '<p>seed</p>') {
      setHost(Object.assign(Object.create(baseHost), { fetchLinkPreview: preview }));
      const editor = mount([Image, Callout, PasteMenu], content);
      editor.commands.setTextSelection(editor.state.doc.firstChild!.content.size + 1);
      paste(editor, text);
      return editor;
    }
    const saved = (editor: Editor) => docToMarkdown(editor.getJSON() as DocNode, { titleOf: () => null });
    const choose = async (editor: Editor, label: string) => {
      [...document.querySelectorAll<HTMLElement>('.paste-menu button')].find((button) => button.textContent === label)!.click();
      await nextTurn(0);
      return editor;
    };

    it('offers Link first and Bookmark, and fetches nothing until Bookmark is chosen', async () => {
      const preview = vi.fn().mockResolvedValue({ title: 'T', description: null });
      const editor = offer(preview);
      expect([...document.querySelectorAll('.paste-menu button')].map((button) => button.textContent))
        .toEqual(['Keep it as a link', 'Make a bookmark']);
      expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Keep it as a link');
      key(editor.view.dom, 'Enter');
      await nextTurn(0);
      expect(preview).not.toHaveBeenCalled();
      expect(editor.getJSON().content?.map((node) => node.type)).toEqual(['paragraph']);
      expect(editor.state.doc.firstChild?.textContent).toBe(`seed${url}`);
      expect(editor.state.doc.firstChild?.lastChild?.marks.map((mark) => mark.attrs.href)).toEqual([url]);
    });

    it('keeps the link on Escape without asking the host', async () => {
      const preview = vi.fn();
      const editor = offer(preview);
      key(editor.view.dom, 'Escape');
      await nextTurn(0);
      expect(document.querySelector('.paste-menu')).toBeNull();
      expect(preview).not.toHaveBeenCalled();
      expect(editor.state.doc.firstChild?.textContent).toBe(`seed${url}`);
    });

    it('replaces the link with a source callout that the core reads back as a valid source', async () => {
      const preview = vi.fn().mockResolvedValue({ title: ' How we cut\n the app ', description: 'Notes on\n removing the shell.' });
      const editor = offer(preview, url, '<p></p>');
      await choose(editor, 'Make a bookmark');
      expect(preview).toHaveBeenCalledExactlyOnceWith(url);
      expect(editor.getJSON().content?.map((node) => node.type)).toEqual(['callout']);
      const markdown = saved(editor);
      expect(markdown).toBe(`> [!source|url:${url}|kind:link] How we cut the app\n> Notes on removing the shell.\n`);
      const callout = markdownToDoc(markdown).content![0]!;
      const attrs = callout.attrs as { kind: string; meta: string; title: string };
      expect(attrs).toMatchObject({ kind: 'source', meta: `url:${url}|kind:link`, title: 'How we cut the app' });
      expect(parseRich('source', 'Notes on removing the shell.', attrs.meta, attrs.title)).toEqual({
        block: expect.objectContaining({ kind: 'source', url, sourceKind: 'link', title: 'How we cut the app', quote: 'Notes on removing the shell.' }),
      });
    });

    it('writes no quote line when the page has no description', async () => {
      const editor = offer(vi.fn().mockResolvedValue({ title: 'Only a title', description: null }), url, '<p></p>');
      await choose(editor, 'Make a bookmark');
      const markdown = saved(editor);
      // the core writes the empty body of any callout as a bare quote marker
      expect(markdown).toBe(`> [!source|url:${url}|kind:link] Only a title\n>\n`);
      const attrs = markdownToDoc(markdown).content![0]!.attrs as { meta: string; title: string };
      const result = parseRich('source', '', attrs.meta, attrs.title);
      expect(result).toHaveProperty('block.kind', 'source');
      expect(result).not.toHaveProperty('block.quote');
    });

    it.each([
      ['an unreachable page', () => Promise.resolve(null)],
      ['a failed request', () => Promise.reject(new Error('offline'))],
      ['a page without a title', () => Promise.resolve({ title: null, description: null })],
    ])('titles the bookmark with the host name for %s', async (_name, reply) => {
      const editor = offer(vi.fn(reply), url, '<p></p>');
      await choose(editor, 'Make a bookmark');
      expect(saved(editor)).toBe(`> [!source|url:${url}|kind:link] example.org\n>\n`);
    });

    it('keeps the link when it was edited while the page was being read', async () => {
      let resolve: (reply: { title: string; description: null }) => void = () => {};
      const editor = offer(vi.fn(() => new Promise((done) => { resolve = done; })));
      await choose(editor, 'Make a bookmark');
      editor.commands.insertContentAt(editor.state.doc.firstChild!.content.size - 2, 'x');
      resolve({ title: 'Late', description: null });
      await nextTurn(0);
      expect(editor.getJSON().content?.map((node) => node.type)).toEqual(['paragraph']);
      expect(editor.state.doc.firstChild?.textContent).toBe(`seed${url.slice(0, -3)}x${url.slice(-3)}`);
    });

    it.each([
      ['an address with a bar', 'https://example.org/a|b', '<p>seed</p>'],
      ['an address with a bracket', 'https://example.org/a]b', '<p>seed</p>'],
      ['a list item', url, '<ul><li><p></p></li></ul>'],
    ])('offers no bookmark for %s', (_name, text, content) => {
      const preview = vi.fn();
      offer(preview, text, content);
      expect(document.querySelector('.paste-menu')).toBeNull();
      expect(preview).not.toHaveBeenCalled();
    });
  });

  it('uses dot paths and keeps stored image identity above an ordinary source', () => {
    applyMirror([{ id: 'plan', path: 'Work/Notes/Plan.md', title: 'Plan', icon: null, parent: null }]);
    setHost(Object.assign(Object.create(baseHost), { currentPageId: () => 'plan', fileUrl: (id: string) => `basa://files/${encodeURI(id)}` }));
    const editor = mount([Image], { type: 'doc', content: [
      { type: 'image', attrs: { src: 'a.png' } },
      { type: 'image', attrs: { src: './a.png', width: 180 } },
      { type: 'image', attrs: { src: '../a.MP4' } },
      { type: 'image', attrs: { src: './a.mp3' } },
      { type: 'image', attrs: { src: './a.pdf' } },
      { type: 'image', attrs: { src: '', fileId: 'attachments/a b.png' } },
    ] });
    const dom = editor.view.dom;
    expect([...dom.querySelectorAll('img')].map((img) => img.getAttribute('src'))).toEqual([
      null, 'basa://files/Work/Notes/a.png', 'basa://files/Work/Notes/a.pdf', 'basa://files/attachments/a%20b.png',
    ]);
    expect(dom.querySelector('video')?.getAttribute('src')).toBe('basa://files/Work/a.MP4');
    expect(dom.querySelector('audio')?.getAttribute('preload')).toBe('metadata');
    expect(editor.getHTML()).toContain('width="180"');
  });

  it('replays left/right image resize, clamp, and cancellation without reading an image file', () => {
    for (const row of tables.imageResize) {
      const editor = mount([Image], { type: 'doc', content: [{ type: 'image', attrs: { src: './isolated.png', width: 180 } }] });
      Object.defineProperty(editor.view.dom, 'clientWidth', { value: 400 });
      const frame = editor.view.dom.querySelector<HTMLElement>('.image-frame')!;
      const handle = editor.view.dom.querySelector(`.image-resize.is-${row.side}`)!;
      handle.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: 100 }));
      window.dispatchEvent(new PointerEvent('pointermove', { pointerId: 2, clientX: 350 }));
      window.dispatchEvent(new PointerEvent('pointerup', { pointerId: 2, clientX: 350 }));
      expect(frame.style.width).toBe('180px');
      window.dispatchEvent(new PointerEvent('pointermove', { pointerId: 1, clientX: 100 + row.dx }));
      expect(frame.style.width, JSON.stringify(row)).toBe(row.transient);
      window.dispatchEvent(new PointerEvent(row.finish, { pointerId: 1, clientX: 100 + row.dx }));
      expect(editor.getJSON().content?.[0]?.attrs?.width, JSON.stringify(row)).toBe(row.stored);
    }
  });

  it('keeps the callout body while committing title, icon, and read-only fold changes', () => {
    let dialog: Dialog | undefined;
    setHost(Object.assign(Object.create(baseHost), { openDialog: (request: Dialog) => { dialog = request; } }));
    const editor = mount([Callout], { type: 'doc', content: [{
      type: 'callout', attrs: { tone: 'danger', kind: 'bug', title: 'Old', fold: '-' }, content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'Body' }] },
      ],
    }] });
    const dom = editor.view.dom;
    const title = dom.querySelector<HTMLInputElement>('.callout-title')!;
    title.value = '  New title  ';
    title.dispatchEvent(new Event('change', { bubbles: true }));
    dom.querySelector<HTMLButtonElement>('.callout-icon')!.click();
    expect(dialog).toMatchObject({ kind: 'emoji', title: 'Callout icon', current: '🐞' });
    if (dialog?.kind === 'emoji') dialog.onPick('🌱');
    editor.setEditable(false);
    dom.querySelector<HTMLButtonElement>('.callout-fold')!.click();
    expect(editor.getJSON().content?.[0]?.attrs).toMatchObject({ tone: 'danger', kind: 'bug', title: 'New title', icon: '🌱', fold: '+' });
    expect(dom.querySelector('.callout-body')?.textContent).toBe('Body');
  });

  it('deduplicates media paste imports and never turns clipboard data into an external load', async () => {
    const store = vi.fn(async (files: File[]) => ({ ok: true as const, value: files.map((file) => ({
      id: `attachments/${file.name}`, name: file.name, type: file.type, size: file.size, createdAt: 0,
    })) }));
    setHost(Object.assign(Object.create(baseHost), { storeFiles: store, currentPageId: () => null, fileUrl: () => null }));
    const editor = mount([Image, FileAttachment, FileDrop], '<p>before</p>');
    editor.commands.setTextSelection(7);
    const src = 'data:image/png;base64,QUJD';
    expect(paste(editor, '', `<p>Text<img src="${src}" alt="First"></p><p><img src="${src}" alt="Second"></p>`, [new File(['ignored'], 'native.png', { type: 'image/png' })]).defaultPrevented).toBe(true);
    expect(editor.getJSON().content?.filter((node) => node.type === 'image').map((node) => [node.attrs?.alt, node.attrs?.src]))
      .toEqual([['First', src], ['Second', src]]);
    await vi.waitFor(() => expect(store).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(editor.getJSON().content?.filter((node) => node.type === 'image').map((node) => node.attrs?.fileId))
      .toEqual(['attachments/image.png', 'attachments/image.png']));
    expect(store.mock.calls[0]?.[0][0]).toMatchObject({ name: 'image.png', type: 'image/png', size: 3 });
    expect(editor.getText()).toContain('Text');
    expect(editor.getJSON().content?.filter((node) => node.type === 'image').map((node) => [node.attrs?.src, node.attrs?.alt]))
      .toEqual([[null, 'First'], [null, 'Second']]);
    expect(mediaNodes([{ id: 'x', type: 'image/foo', size: 3, name: 'bird.one.png', createdAt: 0 }])[0]?.attrs?.alt).toBe('bird.one');
  });

  describe('files pasted or dropped on the page', () => {
    const stored = (file: File): FileMeta => ({ id: `attachments/${file.name}`, name: file.name, type: file.type, size: file.size, createdAt: 0 });
    type Store = (files: File[]) => Promise<Result<FileMeta[]>>;
    const hostStoring = (store = vi.fn<Store>(async (files) => ({ ok: true, value: files.map(stored) }))) => {
      setHost(Object.assign(Object.create(baseHost), { storeFiles: store, currentPageId: () => null, fileUrl: () => null }));
      return store;
    };
    const dropOn = (target: Element, files: File[], type = 'dragover') => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'dataTransfer', { value: { types: files.length ? ['Files'] : ['text/plain'], files, getData: () => '' } });
      target.dispatchEvent(event);
      return event;
    };
    const kinds = (editor: Editor) => editor.getJSON().content?.map((node) => node.type);
    const pdf = new File(['%PDF'], 'report.pdf', { type: 'application/pdf' });
    const zip = new File(['PK'], 'archive.zip', { type: 'application/zip' });

    it('stores a clipboard screenshot once when only the items list exposes it', async () => {
      const store = hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p></p>');
      const file = new File(['pixels'], 'Screenshot.png', { type: 'image/png' });
      const items = [{ kind: 'file', type: file.type, getAsFile: () => file }];
      const event = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'clipboardData', { value: { files: [], items, getData: () => '' } });
      editor.view.dom.dispatchEvent(event);
      await vi.waitFor(() => expect(editor.getJSON().content?.find(node => node.type === 'image')?.attrs?.fileId)
        .toBe('attachments/Screenshot.png'));
      expect(store).toHaveBeenCalledOnce();
      expect(store).toHaveBeenCalledWith([file]);
    });

    it('attaches every dropped file, whatever its type, where the text was dropped on', async () => {
      const store = hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>before</p><p>after</p>');
      vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: 8, inside: 0 });
      expect(dropOn(editor.view.dom, [pdf, zip], 'drop').defaultPrevented).toBe(true);
      await vi.waitFor(() => expect(kinds(editor)).toEqual(['paragraph', 'fileAttachment', 'fileAttachment', 'paragraph']));
      expect(store).toHaveBeenCalledOnce();
      expect(store.mock.calls[0]?.[0].map((file) => file.name)).toEqual(['report.pdf', 'archive.zip']);
      expect(editor.getJSON().content?.filter((node) => node.type === 'fileAttachment').map((node) => node.attrs))
        .toMatchObject([{ fileId: 'attachments/report.pdf', name: 'report.pdf' }, { fileId: 'attachments/archive.zip', name: 'archive.zip' }]);
    });

    it('puts an image in an image block and a file that is not one in an attachment block', async () => {
      hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>text</p>');
      vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: 1, inside: 0 });
      dropOn(editor.view.dom, [new File(['x'], 'photo.png', { type: 'image/png' }), pdf], 'drop');
      await vi.waitFor(() => expect(kinds(editor)).toContain('fileAttachment'));
      expect(kinds(editor)).toEqual(['image', 'fileAttachment', 'paragraph']);
    });

    it('attaches at the end of the page when the drop point is not in the text', async () => {
      hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>one</p><p>two</p>');
      vi.spyOn(editor.view, 'posAtCoords').mockReturnValue(null);
      expect(dropOn(editor.view.dom, [pdf], 'drop').defaultPrevented).toBe(true);
      await vi.waitFor(() => expect(kinds(editor)).toEqual(['paragraph', 'paragraph', 'fileAttachment']));
    });

    it('attaches a file dropped beside the editor, on the page around it, after the last block', async () => {
      hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>one</p>');
      const margin = document.createElement('div');
      document.body.append(margin);
      expect(dropOn(margin, [zip], 'dragover').defaultPrevented).toBe(true);
      expect(dropOn(margin, [zip], 'drop').defaultPrevented).toBe(true);
      await vi.waitFor(() => expect(kinds(editor)).toEqual(['paragraph', 'fileAttachment']));
      expect(dropOn(margin, [], 'drop').defaultPrevented).toBe(false);
      expect(dropOn(margin, [], 'dragover').defaultPrevented).toBe(false);
    });

    it('attaches a file dropped on a control inside a block, which the text does not take, where it fell', async () => {
      hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], { type: 'doc', content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'one' }] },
        { type: 'fileAttachment', attrs: { fileId: null, name: 'old.txt', size: 3 } },
      ] });
      const control = editor.view.dom.querySelector('.file-save')!;
      vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: 5, inside: 0 });
      expect(dropOn(control, [pdf], 'drop').defaultPrevented).toBe(true);
      await vi.waitFor(() => expect(kinds(editor)).toEqual(['paragraph', 'fileAttachment', 'fileAttachment']));
    });

    it('leaves a drop on another editable text to that text', async () => {
      const store = hostStoring();
      mount([Image, FileAttachment, FileDrop], '<p>one</p>');
      const field = document.createElement('div');
      field.setAttribute('contenteditable', 'true');
      document.body.append(field);
      expect(dropOn(field, [pdf], 'drop').defaultPrevented).toBe(false);
      await nextTurn(0);
      expect(store).not.toHaveBeenCalled();
    });

    it('leaves a drop on the page alone while the page cannot be edited', async () => {
      const store = hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>one</p>');
      editor.setEditable(false);
      const margin = document.createElement('div');
      document.body.append(margin);
      expect(dropOn(margin, [pdf], 'drop').defaultPrevented).toBe(false);
      expect(dropOn(editor.view.dom, [pdf], 'drop').defaultPrevented).toBe(false);
      await nextTurn(0);
      expect(store).not.toHaveBeenCalled();
    });

    it('stops listening to the page when the editor is destroyed', async () => {
      const store = hostStoring();
      const editor = mount([Image, FileAttachment, FileDrop], '<p>one</p>');
      editor.destroy();
      expect(dropOn(document.body, [pdf], 'drop').defaultPrevented).toBe(false);
      await nextTurn(0);
      expect(store).not.toHaveBeenCalled();
    });

    it('keeps the place of the drop while the files are stored and the text changes before it', async () => {
      let finish!: (result: Result<FileMeta[]>) => void;
      const store = vi.fn<Store>(() => new Promise((resolve) => { finish = resolve; }));
      hostStoring(store);
      const editor = mount([Image, FileAttachment, FileDrop], '<p>abc</p>');
      vi.spyOn(editor.view, 'posAtCoords').mockReturnValue({ pos: 4, inside: 0 });
      dropOn(editor.view.dom, [pdf], 'drop');
      editor.commands.insertContentAt(1, 'zz');
      finish({ ok: true, value: [stored(pdf)] });
      await vi.waitFor(() => expect(kinds(editor)).toContain('fileAttachment'));
      expect(editor.getJSON().content).toMatchObject([
        { type: 'paragraph', content: [{ text: 'zzabc' }] }, { type: 'fileAttachment' },
      ]);
    });

    it('tells the person about a file over the size limit and attaches the others', async () => {
      const toast = vi.fn();
      const store = hostStoring();
      setHost(Object.assign(Object.create(getHost()), { toast }));
      const editor = mount([Image, FileAttachment, FileDrop], '<p>one</p>');
      const huge = new File(['x'], 'movie.mov', { type: 'video/quicktime' });
      Object.defineProperty(huge, 'size', { value: MAX_FILE_BYTES + 1 });
      dropOn(editor.view.dom, [huge, pdf], 'drop');
      await vi.waitFor(() => expect(kinds(editor)).toContain('fileAttachment'));
      expect(toast).toHaveBeenCalledWith('Files larger than 100 MB were not added.', { tone: 'error' });
      expect(store.mock.calls[0]?.[0].map((file) => file.name)).toEqual(['report.pdf']);
      expect(editor.getJSON().content?.filter((node) => node.type === 'fileAttachment')).toHaveLength(1);
    });
  });

  it('does not adopt a past upload into a replacement document with the same source', async () => {
    let complete!: (result: Result<FileMeta[]>) => void;
    const reply = new Promise<Result<FileMeta[]>>((resolve) => { complete = resolve; });
    const store = vi.fn(() => reply);
    setHost(Object.assign(Object.create(baseHost), { storeFiles: store, currentPageId: () => null }));
    const editor = mount([Image, FileAttachment, FileDrop]);
    const src = 'data:image/png;base64,QUJD';
    paste(editor, '', `<img src="${src}" alt="Old">`);
    await vi.waitFor(() => expect(store).toHaveBeenCalledOnce());
    editor.commands.setContent({ type: 'doc', content: [{ type: 'image', attrs: { src, alt: 'Replacement' } }] });
    complete({ ok: true, value: [{ id: 'attachments/image.png', type: 'image/png', name: 'image.png', size: 3, createdAt: 0 }] });
    await reply;
    await nextTurn(0);
    expect(editor.getJSON().content?.[0]?.attrs).toMatchObject({ src, alt: 'Replacement', fileId: null });
  });

  it('copies and cuts selected blocks with managed image bytes in the rich flavor', async () => {
    const copyRich = vi.fn(async () => true);
    const getFile = vi.fn(async () => ({
      data: new Uint8Array([65, 66, 67]).buffer,
      meta: { id: 'attachments/a.png', name: 'a.png', type: 'image/png', size: 3, createdAt: 0 },
    }));
    setHost(Object.assign(Object.create(baseHost), { copyRich, getFile, currentPageId: () => null, fileUrl: () => null }));
    const editor = mount([Image, FileDrop, BlockSelect], { type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'text', text: 'Before' }] },
      { type: 'image', attrs: { fileId: 'attachments/a.png', alt: 'A' } },
    ] });
    selectBlockRange(editor.view, { from: 0, to: editor.state.doc.content.size });
    const clipboard = new DataTransfer();
    editor.view.dom.dispatchEvent(new ClipboardEvent('cut', { clipboardData: clipboard, bubbles: true, cancelable: true }));
    expect(clipboard.getData('text/plain')).toBe('Before');
    expect(clipboard.getData('text/html')).toContain('data-file-id="attachments/a.png"');
    expect(editor.getHTML()).toBe('<p></p>');
    await vi.waitFor(() => expect(copyRich).toHaveBeenCalledWith('Before', expect.stringContaining('src="data:image/png;base64,QUJD"')));
    expect(getFile).toHaveBeenCalledExactlyOnceWith('attachments/a.png');
  });

  it('copies selected blocks with managed image bytes in the rich flavor without changing the page', async () => {
    const copyRich = vi.fn(async () => true);
    const getFile = vi.fn(async () => ({
      data: new Uint8Array([65, 66, 67]).buffer,
      meta: { id: 'attachments/a.png', name: 'a.png', type: 'image/png', size: 3, createdAt: 0 },
    }));
    setHost(Object.assign(Object.create(baseHost), { copyRich, getFile, currentPageId: () => null, fileUrl: () => null }));
    const editor = mount([Image, FileDrop, BlockSelect], { type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'text', text: 'Before' }] },
      { type: 'image', attrs: { fileId: 'attachments/a.png', alt: 'A' } },
    ] });
    selectBlockRange(editor.view, { from: 0, to: editor.state.doc.content.size });
    const clipboard = new DataTransfer();
    editor.view.dom.dispatchEvent(new ClipboardEvent('copy', { clipboardData: clipboard, bubbles: true, cancelable: true }));
    expect(clipboard.getData('text/plain')).toBe('Before');
    expect(clipboard.getData('text/html')).toContain('data-file-id="attachments/a.png"');
    expect(editor.getHTML()).toContain('data-file-id="attachments/a.png"');
    await vi.waitFor(() => expect(copyRich).toHaveBeenCalledWith('Before', expect.stringContaining('src="data:image/png;base64,QUJD"')));
    expect(getFile).toHaveBeenCalledExactlyOnceWith('attachments/a.png');
  });
});

describe('FindBar', () => {
  it('find_bar_cancels_pending_scroll_on_unmount', async () => {
    vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
    const editor = mount([FindReplace], '<p>Apple pear apple</p><p>apple</p>');
    await vi.waitFor(() => expect(editor.isInitialized).toBe(true));
    const pending = new Map<number, FrameRequestCallback>();
    let id = 0;
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => { pending.set(++id, callback); return id; });
    vi.stubGlobal('cancelAnimationFrame', (handle: number) => { pending.delete(handle); });
    const root = createRoot(document.body.appendChild(document.createElement('div')));
    await act(async () => root.render(<FindBar editor={editor} seed={{ text: 'apple', n: 1 }} onClose={() => {}} />));
    expect(document.querySelector('.find-count')?.textContent).toBe('1 of 3');
    expect(pending.size).toBe(1);
    await act(async () => root.unmount());
    expect(editor.view.dom.querySelector('.find-match')).toBeNull();
    editor.destroy();
    const delayedViewReads = vi.spyOn(editor, 'view', 'get');
    for (const callback of pending.values()) callback(0);
    expect(delayedViewReads).not.toHaveBeenCalled();
    expect(pending.size).toBe(0);
  });

  it('navigates without losing focus and replaces with empty text with native Undo', async () => {
    vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
    const editor = mount([FindReplace], '<p>Apple pear apple</p><p>apple</p>');
    const toast = vi.fn();
    setHost(Object.assign(Object.create(baseHost), { toast }));
    const root = createRoot(document.body.appendChild(document.createElement('div')));
    const close = vi.fn();
    await act(async () => root.render(<FindBar editor={editor} seed={{ text: 'apple', n: 1 }} onClose={close} />));
    const input = document.querySelector<HTMLInputElement>('[aria-label="Find in page"]')!;
    expect(document.activeElement).toBe(input);
    await act(async () => key(input, 'Enter'));
    expect(document.querySelector('.find-count')?.textContent).toBe('2 of 3');
    await act(async () => key(input, 'Enter', true));
    expect(document.querySelector('.find-count')?.textContent).toBe('1 of 3');
    await act(async () => document.querySelector<HTMLButtonElement>('button[aria-label="Replace"]')!.click());
    await act(async () => [...document.querySelectorAll('button')].find((control) => control.textContent === 'Replace all')!.click());
    expect(editor.getHTML()).toBe('<p> pear </p><p></p>');
    expect(document.querySelector('.find-count')?.textContent).toBe('No results');
    expect(toast).toHaveBeenCalledWith('Replaced 3 matches.', { action: expect.objectContaining({ label: 'Undo' }) });
    await act(async () => toast.mock.calls[0]?.[1].action.run());
    expect(editor.getText()).toBe('Apple pear apple\n\napple');
    await act(async () => root.render(<FindBar editor={editor} seed={{ text: '[', n: 2 }} onClose={close} />));
    expect(input.value).toBe('[');
    const regex = document.querySelector<HTMLButtonElement>('button[aria-label="Regular expression"]')!;
    await act(async () => regex.click());
    expect(regex.getAttribute('aria-pressed')).toBe('true');
    expect(document.querySelector('.find-count')?.textContent).toBe('No results');
    await act(async () => key(input, 'Escape'));
    expect(close).toHaveBeenCalledOnce();
    await act(async () => root.unmount());
  });
});
