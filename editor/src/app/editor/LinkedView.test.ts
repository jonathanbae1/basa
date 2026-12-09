// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { docToMarkdown } from '../../core/markdown/serialize';
import type { DatabaseDef, DocNode, ViewDef } from '../../core/model';
import { act, byText, cleanup, click, mountDatabase } from '../components/database/testkit';
import { PageLink, viewAnchor, viewOfAnchor } from './PageLink';
import { SlashCommand } from './SlashCommand';

const view = (id: string, name: string): ViewDef =>
  ({ id, type: 'table', name, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }) as ViewDef;
const jobs: DatabaseDef = { properties: [], views: [view('v1', 'Table'), view('v2', 'Board')] };

let editor: Editor | null = null;
afterEach(() => {
  editor?.destroy();
  editor = null;
  cleanup();
});

function make(content: DocNode, options: Partial<Parameters<typeof PageLink.configure>[0]> = {}, editable = true) {
  const mountEmbed = vi.fn(() => () => {});
  const renderEmbed = vi.fn(() => '<p>part</p>');
  const open = vi.fn();
  editor = new Editor({
    element: document.createElement('div'),
    editable,
    extensions: [
      StarterKit.configure({ trailingNode: false }),
      SlashCommand,
      PageLink.configure({
        getTitle: (id) => (id === 'db' ? 'Jobs' : null),
        subscribe: () => () => {},
        open,
        renderEmbed,
        mountEmbed,
        ...options,
      }),
    ],
    content,
  });
  return { mountEmbed, renderEmbed, open };
}
const embed = (anchor?: string): DocNode => ({
  type: 'doc',
  content: [{ type: 'paragraph', content: [{ type: 'pageLink', attrs: { id: 'db', label: 'Jobs', embed: true, ...(anchor ? { anchor } : {}) } }] }],
});

describe('a view named in the anchor of an embed', () => {
  it('is written view=Name and read back', () => {
    expect(viewAnchor('Board')).toBe('view=Board');
    expect(viewOfAnchor('view=Board')).toBe('Board');
    expect(viewOfAnchor('Board')).toBeNull();
    expect(viewOfAnchor('^block')).toBeNull();
    expect(viewOfAnchor(null)).toBeNull();
  });

  it('stays in the markdown of the page as the embed syntax with an anchor', () => {
    const doc = markdownToDoc('![[Jobs#view=Board]]', { resolvePage: (target) => (target === 'Jobs' ? 'db' : null) });
    const link = doc.content![0]!.content![0]!;
    expect(link.attrs).toMatchObject({ id: 'db', embed: true, anchor: 'view=Board' });
    expect(docToMarkdown(doc, { titleOf: () => 'Jobs' }).trim()).toBe('![[Jobs#view=Board]]');
  });

  it('is handed to the live embed, which shows that view', () => {
    const { mountEmbed, renderEmbed } = make(embed('view=Board'));
    expect(mountEmbed).toHaveBeenCalledWith('db', expect.any(HTMLElement), true, 'Board');
    expect(renderEmbed).not.toHaveBeenCalled();
    expect(editor!.view.dom.textContent).toContain('Jobs › Board');
  });

  it('is null for an embed without an anchor, which shows the database with its tabs', () => {
    const { mountEmbed } = make(embed());
    expect(mountEmbed).toHaveBeenCalledWith('db', expect.any(HTMLElement), true, null);
  });

  it('leaves a heading anchor alone: that part of the page is embedded as html, not live', () => {
    const { mountEmbed, renderEmbed } = make(embed('Plans'));
    expect(mountEmbed).not.toHaveBeenCalled();
    expect(renderEmbed).toHaveBeenCalledWith('db', 'Plans');
  });

  it('is not a place to scroll to when the link is followed', () => {
    const view_ = make(embed('view=Board'));
    editor!.view.dom.querySelector<HTMLElement>('a.page-link')!.click();
    expect(view_.open).toHaveBeenCalledWith('db', null);
    editor!.destroy();
    const heading = make(embed('Plans'));
    editor!.view.dom.querySelector<HTMLElement>('a.page-link')!.click();
    expect(heading.open).toHaveBeenCalledWith('db', 'Plans');
  });
});

describe('the /linked view entry', () => {
  const run = async () => {
    mountDatabase(jobs, [], [{ id: 'books', path: 'books.md', title: 'Books', icon: null, parent: null, database: { properties: [], views: [view('b1', 'Table')] } }]);
    make({ type: 'doc', content: [{ type: 'paragraph' }] });
    await act(async () => { editor!.commands.insertContent('/linked'); });
    const row = byText('.suggestion-title', 'Linked view of a database');
    await click(row.closest('button')!);
  };
  const links = () => editor!.getJSON().content![0]!.content!.filter((node) => node.type === 'pageLink');


  it('opens a search over databases and removes the typed text', async () => {
    await run();
    expect(document.querySelector('input[aria-label="Search databases"]')).not.toBeNull();
    expect(editor!.getText()).toBe('');
  });

  it('inserts a live embed of the database chosen, with no view for a database with one view', async () => {
    await run();
    await click(byText('.relation-option', 'Books'));
    expect(links()).toEqual([{ type: 'pageLink', attrs: expect.objectContaining({ id: 'books', label: 'Books', embed: true, anchor: null }) }]);
  });

  it('inserts the embed with the view chosen named in its anchor', async () => {
    await run();
    await click(byText('.relation-option', 'Jobs'));
    await click(byText('.relation-option', 'Board'));
    expect(links()).toEqual([{ type: 'pageLink', attrs: expect.objectContaining({ id: 'db', label: 'Jobs', embed: true, anchor: 'view=Board' }) }]);
    expect(docToMarkdown(editor!.getJSON() as DocNode, { titleOf: () => 'Jobs' }).trim()).toBe('![[Jobs#view=Board]]');
  });

  it('inserts the whole database for All views', async () => {
    await run();
    await click(byText('.relation-option', 'Jobs'));
    await click(byText('.relation-option', 'All views'));
    expect(links()).toEqual([{ type: 'pageLink', attrs: expect.objectContaining({ id: 'db', embed: true, anchor: null }) }]);
  });
});
