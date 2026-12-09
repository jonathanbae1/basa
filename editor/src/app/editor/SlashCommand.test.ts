// @vitest-environment happy-dom
import { Editor, Node, type JSONContent } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { act } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { closeHistory } from '@tiptap/pm/history';
import { SlashCommand } from './SlashCommand';
import { imageMenuEntries } from './EditorMenus';
import { Image } from './Media';
import { Column, Columns } from './Structure';
import { openDialog } from '../../host/ui';

vi.mock('../../host/ui', () => ({ openDialog: vi.fn(), toast: vi.fn() }));
const HtmlEmbed = Node.create({ name: 'htmlEmbed', group: 'block', atom: true, addAttributes: () => ({ html: { default: '' } }), renderHTML: () => ['div'] });
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
let editor: Editor;
afterEach(() => { act(() => editor?.destroy()); vi.clearAllMocks(); });
function make(content: object) {
  editor = new Editor({
    element: document.createElement('div'),
    extensions: [StarterKit.configure({ trailingNode: false }), Image, Columns, Column, HtmlEmbed, SlashCommand],
    content,
  });
  return editor;
}
async function run(query: string, title: string) {
  await act(async () => { editor.commands.insertContent(`/${query}`); });
  const option = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]'))
    .find((row) => row.querySelector('.suggestion-title')?.textContent === title);
  expect(option).toBeDefined();
  await act(async () => option!.click());
}
function select(label: string) {
  const entry = imageMenuEntries(editor, 0).find((item) => 'label' in item && item.label === label);
  if (!entry || !('onSelect' in entry)) throw new Error(`Missing menu entry ${label}`);
  entry.onSelect();
}

describe('layout and media menu commands', () => {
  it('inserts an empty HTML embed', async () => {
    make({ type: 'doc', content: [{ type: 'paragraph' }] });
    await run('html', 'HTML embed');
    expect(editor.getJSON().content?.find((node) => node.type === 'htmlEmbed')?.attrs?.html).toBe('');
  });
  it('inserts a YouTube URL as an image and rejects unrelated URLs', async () => {
    make({ type: 'doc', content: [{ type: 'paragraph' }] });
    await run('youtube', 'YouTube video');
    const dialog = vi.mocked(openDialog).mock.calls[0]![0];
    if (dialog.kind !== 'source') throw new Error('Expected source dialog');
    expect(dialog).toMatchObject({ title: 'YouTube URL', language: 'markdown', value: '' });
    dialog.onSave('https://example.com/video');
    expect(editor.getJSON().content?.some((node) => node.type === 'image')).toBe(false);
    dialog.onSave('  https://youtu.be/dQw4w9WgXcQ  ');
    expect(editor.getJSON().content?.find((node) => node.type === 'image')?.attrs?.src).toBe('https://youtu.be/dQw4w9WgXcQ');
  });
  it.each([['2 columns', 2], ['3 columns', 3]] as const)('inserts resizable %s', async (title, count) => {
    make({ type: 'doc', content: [{ type: 'paragraph' }] });
    await run('columns', title);
    const columns = (editor.getJSON() as JSONContent).content?.find((node) => node.type === 'columns');
    expect(columns?.content).toHaveLength(count);
    expect(columns?.content?.every((node) => node.attrs?.width === null)).toBe(true);
  });
  it('aligns an image and edits its caption through block menu entries', () => {
    make({ type: 'doc', content: [{ type: 'image', attrs: { src: 'https://example.com/a.png' } }] });
    for (const align of ['left', 'center', 'right']) {
      select(`Align ${align}`);
      expect(editor.getJSON().content?.[0]?.attrs?.align).toBe(align);
    }
    select('Add caption');
    editor.commands.insertContent('Caption');
    expect((editor.getJSON() as JSONContent).content?.[0]?.content?.[1]?.content?.[0]?.text).toBe('Caption');
  });
});

describe('/database', () => {
  const PageLink = Node.create({
    name: 'pageLink', group: 'inline', inline: true, atom: true,
    addAttributes: () => ({ id: { default: null }, label: { default: '' }, embed: { default: null } }),
    renderHTML: () => ['span'],
  });
  const links = () => {
    const found: string[] = [];
    editor.state.doc.descendants((node) => { if (node.type.name === 'pageLink') found.push(String(node.attrs.id)); });
    return found;
  };
  const children: Array<{ id: string; done: Promise<boolean> }> = [];
  function makeWithLinks() {
    children.length = 0;
    editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit.configure({ trailingNode: false }), PageLink,
        SlashCommand.configure({ createChild: () => children.shift() ?? null })],
      content: { type: 'doc', content: [{ type: 'paragraph' }] },
    });
  }
  // runs /database with a host answer the test settles; resolves once linkChild has reacted to it
  async function slash(id: string) {
    // the editor's TypeScript lib is below ES2024, so no Promise.withResolvers
    let resolve!: (ok: boolean) => void;
    const done = new Promise<boolean>((settle) => { resolve = settle; });
    children.push({ id, done });
    await run('database', 'Database');
    return async (ok: boolean) => { resolve(ok); await done; await Promise.resolve(); };
  }

  it('takes its link out again when the host refuses the new database', async () => {
    makeWithLinks();
    const settle = await slash('db1');
    expect(links()).toEqual(['db1']);
    await settle(false);
    expect(links()).toEqual([]);
    // the space the command typed after the link goes with it: a paragraph of one space does not save (block_sequence)
    expect(editor.state.doc.textContent).toBe('');
  });

  it('keeps its link when the host makes the database, and a refused one leaves the others', async () => {
    makeWithLinks();
    const made = await slash('made');
    const refused = await slash('refused');
    await made(true);
    await refused(false);
    expect(links()).toEqual(['made']);
  });

  it('a refusal that comes after more typing cannot be undone back into the page', async () => {
    makeWithLinks();
    const settle = await slash('late');
    // the person keeps typing in a new history group before the host answers
    editor.view.dispatch(closeHistory(editor.state.tr));
    editor.commands.insertContentAt(editor.state.doc.content.size - 1, 'typed');
    await settle(false);
    expect(links()).toEqual([]);
    expect(editor.state.doc.textContent).toContain('typed');
    editor.commands.undo();
    editor.commands.undo();
    expect(links()).toEqual([]);
    expect(editor.state.doc.textContent).not.toContain('typed');
    editor.commands.redo();
    editor.commands.redo();
    expect(links()).toEqual([]);
    expect(editor.state.doc.textContent).toContain('typed');
  });
});
