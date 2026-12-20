// @vitest-environment happy-dom
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { createElement, act, useEffect } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { parse } from 'yaml';
import type { EditorBridge } from '../bridge/bridge';
import type { DatabaseDef } from '../core/model';
import { applyMirror, beginBatch, getMirror, settleBatch } from '../host/mirror';
import { setHost } from '../host/EditorHost';
import type { EditorHost } from '../host/EditorHost';
import { history } from '@tiptap/pm/history';
import { Schema } from '@tiptap/pm/model';
import { EditorState } from '@tiptap/pm/state';
import type { Editor } from '@tiptap/core';
import { setFocusedEditor } from '../app/editor/commits';
import * as workspace from '../host/workspace';
import { App } from './App';

vi.mock('../app/editor/PageEditor', () => ({
  // reports itself filled, as the real editor does once the page is in it, so what the page shows after that renders
  PageEditor: ({ editable, pageId, onFilled }: { editable: boolean; pageId: string; onFilled?: (editor: null) => void }) => {
    useEffect(() => onFilled?.(null), [pageId]);
    return createElement('div', { 'data-editor-editable': String(editable), 'data-editor-page': pageId });
  },
}));
vi.mock('../host/workspace', async (original) => ({ ...(await original<typeof import('../host/workspace')>()), stepProperties: vi.fn(() => true) }));
const preferences = vi.hoisted(() => ({ font: 'sans', width: 'comfortable', readingMode: false, locale: 'en' }));
vi.mock('../host/preferences', () => ({ usePreferences: () => preferences, getPreferences: () => preferences }));

const fixture = path.resolve(import.meta.dirname, '../../../spec/fixtures/vaults/m4-db/input');
// The checked-in fixture has this known frontmatter shape.
function frontmatter<T>(file: string): T {
  return parse(readFileSync(file, 'utf8').split('---')[1]!) as T;
}

let root: Root;
let container: HTMLDivElement;
let pageId: string;
let readOnly: boolean;
let entries: Parameters<typeof applyMirror>[0];
// what the host sends of the page: the `fresh` mark of a page it just made, and the document
let fresh = false;
let doc: object = { type: 'doc' };
const bridge = {
  subscribe: () => () => {},
  snapshot: () => loaded,
  filled: () => {},
  focusStart: vi.fn(),
  host: { ctx: { transport: { request: () => Promise.resolve({ items: [] }) } }, log: () => {} },
} as unknown as EditorBridge;
let loaded: { pageId: string; readOnly: boolean; doc: object; fresh?: boolean; session: null };

function render() {
  loaded = { pageId, readOnly, doc, ...(fresh ? { fresh: true } : {}), session: null };
  act(() => root.render(createElement(App, { bridge })));
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  preferences.readingMode = false;
  readOnly = false;
  fresh = false;
  doc = { type: 'doc' };
  localStorage.clear();
  const db = frontmatter<{ id: string; database: DatabaseDef }>(path.join(fixture, 'Opportunities.md'));
  const files = readdirSync(path.join(fixture, 'Opportunities')).filter((name) => name.endsWith('.md')).sort();
  const rows = files.map((file) => ({ file, data: frontmatter<Record<string, string | number> & { id: string }>(path.join(fixture, 'Opportunities', file)) }));
  const database: DatabaseDef = {
    properties: db.database.properties.map((prop) => ({ ...prop, options: prop.options ?? [] })),
    views: db.database.views.map((view) => ({ ...view, filters: view.filters ?? [], sorts: view.sorts ?? [], hidden: view.hidden ?? [], groupBy: view.groupBy ?? null, dateProp: view.dateProp ?? null })),
  };
  entries = [
    { id: db.id, path: 'Opportunities.md', title: 'Opportunities', icon: null, parent: null, kind: 'database', database },
    ...rows.map(({ file, data }) => {
      const properties = Object.fromEntries(database.properties.map((prop) => {
        const value = data[prop.name];
        return [prop.id, prop.type === 'select' ? prop.options.find((option) => option.name === value)?.id ?? null : value ?? null];
      }));
      return { id: data.id, path: `Opportunities/${file}`, title: file.slice(0, -3), icon: null, parent: db.id, properties };
    }),
  ];
  applyMirror(entries);
  pageId = db.id;
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  container.remove();
});

describe('page database composition', () => {
  it('keeps touch previews clean and only looks up mentions from the editable page tools', async () => {
    const match = window.matchMedia.bind(window);
    const media = vi.spyOn(window, 'matchMedia').mockImplementation(query => match(query === '(pointer: coarse)' ? 'all' : query));
    const request = vi.spyOn(bridge.host.ctx.transport, 'request');
    const lookup = { type: 'unlinkedMentions', pageId };
    try {
      readOnly = true;
      render();
      expect(container.querySelector('.page-tools-trigger, .unlinked-mentions')).toBeNull();
      readOnly = false;
      render();
      expect(container.querySelector('.unlinked-mentions')).toBeNull();
      await act(async () => container.querySelector<HTMLButtonElement>('.page-tools-trigger')!.click());
      expect(document.querySelector('.page-tools')!.textContent).toContain('Add cover');
      expect(request).not.toHaveBeenCalledWith(lookup);
      await act(async () => document.querySelector<HTMLButtonElement>('.page-tools .unlinked-mentions-toggle')!.click());
      expect(request).toHaveBeenCalledWith(lookup);
      expect(document.querySelector('.page-tools')!.textContent).toContain('No unlinked mentions.');
    } finally {
      request.mockRestore();
      media.mockRestore();
    }
  });

  it('shows fixture rows in the table and switches to the board', () => {
    render();
    expect(container.querySelector('.database')).not.toBeNull();
    expect([...container.querySelectorAll('input')].some((input) => input.value === 'Fictional Company 01')).toBe(true);
    expect(container.querySelector('tr[data-database-row-id="m4-opportunity-01"]')).not.toBeNull();
    const board = [...container.querySelectorAll('[role=tab]')].find((tab) => tab.textContent?.includes('By status'));
    expect(board).toBeDefined();
    act(() => (board as HTMLButtonElement).click());
    expect(board?.getAttribute('aria-selected')).toBe('true');
    expect(container.textContent).toContain('Researching');
    expect(container.textContent).toContain('Fictional Company 01');
    expect(container.querySelector('.db-card[data-database-row-id="m4-opportunity-01"]')).not.toBeNull();
  });

  it('shows the parent database schema and values on a row, but no database view', () => {
    pageId = 'm4-opportunity-01';
    render();
    expect(container.querySelector('.database')).toBeNull();
    expect(container.querySelector('.row-props')?.textContent).toContain('Status');
    expect(container.querySelector('.row-props')?.textContent).toContain('Researching');
    expect(container.querySelector('.row-props')?.textContent).toContain('Company');
  });

  it('shows only the open page title after switching pages', () => {
    render();
    pageId = 'm4-opportunity-01';
    render();
    const titles = [...container.querySelectorAll<HTMLTextAreaElement>('textarea.page-title')].map((input) => input.value);
    expect(titles).toEqual(['Fictional Company 01']);
  });

  it('keeps one editor, the open page\'s, through page after page', () => {
    // the end of a filled page (Linked from) once shared the editor's key, and React then left every page's editor
    // in the article, each new page drawn below the last
    for (const id of ['m4-opportunity-01', 'm4-opportunity-02', 'm4-opportunity-03']) {
      pageId = id;
      render();
    }
    const editors = [...container.querySelectorAll('[data-editor-page]')].map((element) => element.getAttribute('data-editor-page'));
    expect(editors).toEqual(['m4-opportunity-03']);
  });

  it.each(['host', 'reading'] as const)('disables database editing in %s read-only mode', (mode) => {
    readOnly = mode === 'host';
    preferences.readingMode = mode === 'reading';
    render();
    expect(container.querySelector('[data-editor-editable]')?.getAttribute('data-editor-editable')).toBe('false');
    expect(container.querySelector('.database')).not.toBeNull();
    expect(container.querySelector('.db-new-row')).toBeNull();
    expect(container.querySelector('[aria-label="Add a view"]')).toBeNull();
  });

  it('shows the database description directly under the title, and not inside the database view', () => {
    Object.assign(getMirror().pages[pageId]!.database!, { description: 'Where I apply' });
    render();
    const title = container.querySelector('textarea.page-title')!;
    const description = container.querySelector<HTMLTextAreaElement>('textarea.db-description')!;
    expect(description.value).toBe('Where I apply');
    const blocks = [...container.querySelector('article')!.children];
    expect(blocks[blocks.findIndex((block) => block.contains(title)) + 1]).toBe(description);
    expect(container.querySelector('.database')!.contains(description)).toBe(false);
    expect(container.querySelectorAll('textarea.db-description')).toHaveLength(1);
  });

  it('offers an empty description to type in on an editable database, and none when reading', () => {
    render();
    expect(container.querySelector<HTMLTextAreaElement>('textarea.db-description')!.placeholder).toBe('Add a description');
    preferences.readingMode = true;
    render();
    expect(container.querySelector('textarea.db-description')).toBeNull();
  });

  it('shows no description on the page of a row', () => {
    Object.assign(getMirror().pages[pageId]!.database!, { description: 'Where I apply' });
    pageId = 'm4-opportunity-01';
    render();
    expect(container.querySelector('textarea.db-description')).toBeNull();
  });
});

describe('the page of a database template', () => {
  // a template of the database the fixture opens on, under no Templates page the test needs
  function addTemplate(extra: Record<string, unknown>) {
    applyMirror([...entries, { id: 'tpl', path: 'Interview.md', parent: null, icon: null, title: 'Interview', extra }]);
    pageId = 'tpl';
  }

  it('says under the title which database it is a template in, and what that does', () => {
    addTemplate({ templateFor: pageId });
    render();
    const banner = container.querySelector('.template-banner')!;
    expect(banner.textContent).toContain('Template in Opportunities');
    expect(banner.textContent).toContain('New rows made from it get this page’s body and property values.');
    const link = banner.querySelector<HTMLButtonElement>('.link-button')!;
    expect(link.textContent).toBe('Opportunities');
    // the banner is the block after the title, ahead of the properties
    const blocks = [...container.querySelector('article')!.children];
    const at = blocks.findIndex((block) => block.querySelector('textarea.page-title'));
    expect(blocks[at + 1]).toBe(banner);
    expect(blocks[at + 2]?.classList.contains('row-props')).toBe(true);
  });

  it('shows the properties of that database in place of the raw templateFor key', () => {
    addTemplate({ templateFor: pageId, note: 'kept' });
    render();
    const props = container.querySelector('.row-props')!;
    expect(props.textContent).not.toContain('templateFor');
    expect(props.textContent).not.toContain(getMirror().pages['tpl']!.extra['templateFor'] as string);
    for (const name of ['Status', 'Company']) expect(props.textContent).toContain(name);
    // the rest of the frontmatter is still a property
    expect(props.querySelector('.is-extra')?.textContent).toContain('note');
  });

  it('is no banner on a row, a plain page, or a template whose database is gone', () => {
    pageId = 'm4-opportunity-01';
    render();
    expect(container.querySelector('.template-banner')).toBeNull();
    addTemplate({ templateFor: 'gone' });
    render();
    expect(container.querySelector('.template-banner')).toBeNull();
    // with no database to name it, the key is all there is to show
    expect(container.querySelector('.row-props')?.textContent).toContain('templateFor');
  });

  it('has the banner in reading mode too', () => {
    preferences.readingMode = true;
    addTemplate({ templateFor: pageId });
    render();
    expect(container.querySelector('.template-banner')).not.toBeNull();
  });
});

describe('Start with a template on a new page', () => {
  const strip = () => container.querySelector('.template-strip');
  beforeEach(() => {
    applyMirror([
      { id: 'new', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null },
      { id: 'old', path: 'Old.md', title: 'Old', icon: null, parent: null },
    ]);
    pageId = 'new';
  });
  const returnInTitle = () => act(() => {
    container.querySelector('.page-title')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  });

  it('is under the title of a page the host just made while its body is empty', () => {
    fresh = true;
    render();
    const heading = container.querySelector('.page-title-heading')!;
    expect(strip()).not.toBeNull();
    expect(heading.nextElementSibling).toBe(strip());
    expect(strip()?.textContent).toContain('Start with a template');
  });

  it('is not on a page the host did not just make, even when it is empty', () => {
    pageId = 'old';
    render();
    expect(strip()).toBeNull();
  });

  it('is not on a fresh page that already has a body, or one that cannot be edited', () => {
    fresh = true;
    doc = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'typed' }] }] };
    render();
    expect(strip()).toBeNull();
    doc = { type: 'doc' };
    readOnly = true;
    render();
    expect(strip()).toBeNull();
    readOnly = false;
    preferences.readingMode = true;
    render();
    expect(strip()).toBeNull();
    // control: the same page, editable and empty, has it
    preferences.readingMode = false;
    render();
    expect(strip()).not.toBeNull();
  });

  it('goes as soon as the page has an icon, a cover, tags, properties or another key, since the core would refuse a template', () => {
    fresh = true;
    const withFields = (fields: Record<string, unknown>) => {
      applyMirror([{ id: 'new', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null }]);
      Object.assign(getMirror().pages['new']!, fields);
      render();
    };
    // control: the page as it is made has the strip
    withFields({});
    expect(strip()).not.toBeNull();
    for (const fields of [
      { icon: '📝' }, { cover: '#112233' }, { tags: ['weekly'] }, { properties: { p: 'x' } }, { extra: { note: 'kept' } },
    ]) {
      withFields(fields);
      expect(strip(), JSON.stringify(fields)).toBeNull();
    }
  });

  it('sends no applyTemplate for a page that gained an icon: the strip is not there to click', () => {
    fresh = true;
    applyMirror([
      { id: 'tpls', path: 'Templates.md', title: 'Templates', icon: null, parent: null, kind: 'templates' },
      { id: 'meeting', path: 'Templates/Meeting.md', title: 'Meeting', icon: null, parent: 'tpls' },
      { id: 'new', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null },
    ] as Parameters<typeof applyMirror>[0]);
    const execute = vi.fn((commands: Parameters<EditorHost['execute']>[0]) => {
      const id = `t-${execute.mock.calls.length}`;
      const result = beginBatch(id, commands);
      settleBatch(id, result.ok);
      return result;
    });
    setHost({ execute, getPreferences: () => ({ locale: 'en' }), toast: vi.fn(), titleDraft: vi.fn() } as unknown as EditorHost);
    render();
    expect(container.querySelector('[data-template-id="meeting"]')).not.toBeNull();
    // the user adds an icon (a `page.setIcon` the overlay shows at once)
    act(() => { workspace.run({ type: 'page.setIcon', id: 'new', icon: '📝', now: 1 }); });
    render();
    expect(strip()).toBeNull();
    expect(container.querySelector('[data-template-id="meeting"]')).toBeNull();
    expect(execute.mock.calls.flat(2).filter((command) => (command as { type: string }).type === 'page.applyTemplate')).toEqual([]);
  });

  it('is not on a row of a database or on a template of one', () => {
    fresh = true;
    const database = {
      properties: [{ id: 't', name: 'Topic', type: 'text', options: [] }],
      views: [{ id: 'v', name: 'Table', type: 'table', filters: [], sorts: [], hidden: [], groupBy: null, dateProp: null }],
    };
    applyMirror([
      { id: 'new', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null },
      { id: 'db', path: 'Jobs.md', title: 'Jobs', icon: null, parent: null, kind: 'database', database },
      { id: 'row', path: 'Jobs/Row.md', title: 'Row', icon: null, parent: 'db' },
      { id: 'tpl', path: 'Templates/Row template.md', title: 'Row template', icon: null, parent: null, extra: { templateFor: 'db' } },
    ] as Parameters<typeof applyMirror>[0]);
    // control: a plain page with the same mark has the strip
    render();
    expect(strip()).not.toBeNull();
    for (const id of ['row', 'tpl']) {
      pageId = id;
      render();
      expect(strip(), id).toBeNull();
    }
  });

  it('goes when Return is pressed in the title, and stays gone', () => {
    fresh = true;
    render();
    expect(strip()).not.toBeNull();
    returnInTitle();
    expect(bridge.focusStart).toHaveBeenCalled();
    expect(strip()).toBeNull();
    // the host sends the page again (a reload); it was dismissed
    render();
    expect(strip()).toBeNull();
  });

  it('stays when the title is typed in without Return', () => {
    fresh = true;
    render();
    const title = container.querySelector<HTMLTextAreaElement>('.page-title')!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(title, 'Weekly sync');
      title.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(strip()).not.toBeNull();
    // put the title back, so unmounting the page renames nothing
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(title, 'Untitled');
      title.dispatchEvent(new Event('input', { bubbles: true }));
    });
  });

  it('is shown again for another new page after one was dismissed', () => {
    fresh = true;
    render();
    returnInTitle();
    applyMirror([
      { id: 'new', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null },
      { id: 'next', path: 'Untitled 2.md', title: 'Untitled 2', icon: null, parent: null },
    ]);
    pageId = 'next';
    render();
    expect(strip()).not.toBeNull();
  });
});

describe('undo and redo keys', () => {
  const press = (target: Element, init: KeyboardEventInit) => {
    const event = new KeyboardEvent('keydown', { key: 'z', bubbles: true, cancelable: true, ...init });
    target.dispatchEvent(event);
    return event;
  };
  beforeEach(() => {
    vi.mocked(workspace.stepProperties).mockClear();
    render();
  });

  it('steps through property changes when nothing that owns undo has focus', () => {
    expect(press(document.body, { metaKey: true }).defaultPrevented).toBe(true);
    expect(workspace.stepProperties).toHaveBeenLastCalledWith('undo');
    press(document.body, { metaKey: true, shiftKey: true });
    expect(workspace.stepProperties).toHaveBeenLastCalledWith('redo');
  });

  it('leaves undo to a text field and to the page editor', () => {
    const input = document.createElement('input');
    input.type = 'text';
    const editor = document.createElement('div');
    editor.contentEditable = 'true';
    container.append(input, editor);
    press(input, { metaKey: true });
    press(editor, { metaKey: true });
    press(document.body, { key: 'x', metaKey: true });
    press(document.body, {});
    expect(workspace.stepProperties).not.toHaveBeenCalled();
  });

  // The page editor takes focus on every load, so a property change is undone with the caret in it.
  describe('with the page editor focused', () => {
    const schema = new Schema({ nodes: { doc: { content: 'text*' }, text: {} } });
    let dom: HTMLElement;
    let state: EditorState;
    beforeEach(() => {
      dom = document.createElement('div');
      dom.contentEditable = 'true';
      container.append(dom);
      state = EditorState.create({ schema, plugins: [history()] });
      setFocusedEditor({ isDestroyed: false, view: { dom }, get state() { return state; } } as unknown as Editor);
    });
    afterEach(() => setFocusedEditor(null));

    it('steps through property changes while the editor has no text history', () => {
      expect(press(dom, { metaKey: true }).defaultPrevented).toBe(true);
      expect(workspace.stepProperties).toHaveBeenCalledWith('undo');
    });

    it('leaves undo to the editor once it has text history', () => {
      state = state.apply(state.tr.insertText('typed'));
      press(dom, { metaKey: true });
      expect(workspace.stepProperties).not.toHaveBeenCalled();
      // and redo is free for properties until the editor has undone something
      press(dom, { metaKey: true, shiftKey: true });
      expect(workspace.stepProperties).toHaveBeenCalledWith('redo');
    });
  });
});
