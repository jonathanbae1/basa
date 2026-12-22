// @vitest-environment happy-dom
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EditorBridge } from '../../bridge/bridge';
import type { DatabaseDef } from '../../core/model';
import { getMirror } from '../../host/mirror';
import { STRIP_STARTERS, TemplateStrip, isEmptyDoc, vaultPageTemplates } from './TemplateStrip';
import { act, byText, cleanup, click, createElement, mountDatabase, render } from './database/testkit';

const database: DatabaseDef = { properties: [], views: [] };
const post = vi.fn();
const request = vi.fn();
const bridge = { host: { ctx: { transport: { post, request } } } } as unknown as EditorBridge;
let editor: Editor | null = null;

afterEach(() => {
  cleanup();
  editor?.destroy();
  editor = null;
  vi.clearAllMocks();
});

// the vault: a Templates page with two page templates (one with an icon) and a template of the database `db`, the
// database, and the empty page `draft`
function vault() {
  const extra = [
    { id: 'tpls', path: 'Templates.md', title: 'Templates', icon: null, parent: null, kind: 'templates' },
    { id: 'meeting', path: 'Templates/Meeting.md', title: 'Meeting', icon: '📝', parent: 'tpls' },
    { id: 'rowt', path: 'Templates/Application.md', title: 'Application', icon: null, parent: 'tpls', extra: { templateFor: 'db' } },
    { id: 'plain', path: 'Templates/Plain.md', title: 'Plain', icon: null, parent: 'tpls' },
    { id: 'draft', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null },
  ] as unknown as Parameters<typeof mountDatabase>[2];
  return mountDatabase(database, [], extra);
}

async function mount(onDismiss = vi.fn()) {
  editor = new Editor({ element: document.createElement('div'), extensions: [StarterKit], content: '<p></p>' });
  const page = getMirror().pages['draft']!;
  const container = await render(createElement(TemplateStrip, { page, editor, bridge, onDismiss }));
  return { container, onDismiss };
}

describe('the template strip', () => {
  it('lists the vault’s page templates, then the page starters, then browse', async () => {
    vault();
    const { container } = await mount();
    expect(container.querySelector('.template-strip-label')?.textContent).toBe('Start with a template');
    const names = [...container.querySelectorAll('.template-strip-choice')].map((choice) => choice.querySelector('span:last-child')?.textContent);
    // the template of the database makes a row and is not offered to a page
    expect(names).toEqual(['Meeting', 'Plain', ...STRIP_STARTERS, 'Browse templates…']);
    const bundled = readdirSync(path.join(import.meta.dirname, '../../../../resources/Starters'), { withFileTypes: true })
      .filter((entry) => entry.isDirectory()).map((entry) => entry.name);
    expect(bundled).toEqual(expect.arrayContaining([...STRIP_STARTERS]));
    expect(vaultPageTemplates(getMirror().pages).map((page) => page.id)).toEqual(['meeting', 'plain']);
  });

  it('offers no vault template when the vault has no Templates page', async () => {
    mountDatabase(database, [], [{ id: 'draft', path: 'Untitled.md', title: 'Untitled', icon: null, parent: null }] as never);
    const { container } = await mount();
    const names = [...container.querySelectorAll('.template-strip-choice')].map((choice) => choice.querySelector('span:last-child')?.textContent);
    expect(names).toEqual([...STRIP_STARTERS, 'Browse templates…']);
  });

  it('sends page.applyTemplate for this page when a template of the vault is chosen, and hides itself', async () => {
    const { execute } = vault();
    const { container, onDismiss } = await mount();
    await click(container.querySelector<HTMLButtonElement>('[data-template-id="meeting"]')!);
    expect(execute).toHaveBeenCalledTimes(1);
    expect(execute.mock.calls[0]![0]).toEqual([
      { type: 'page.applyTemplate', id: 'draft', templateId: 'meeting', now: expect.any(Number), tzOffsetMinutes: -new Date().getTimezoneOffset() },
    ]);
    expect(onDismiss).toHaveBeenCalledWith('draft');
    // the overlay shows the template's title on the page at once
    expect(getMirror().pages['draft']!.title).toBe('Meeting');
    expect(getMirror().pages['draft']!.icon).toBe('📝');
  });

  it.each(STRIP_STARTERS)('asks the host to fill this page with %s', async (starter) => {
    const { execute } = vault();
    const { container, onDismiss } = await mount();
    request.mockResolvedValueOnce({ ok: true });
    await click(byText('button', starter, container));
    expect(request).toHaveBeenCalledWith({ type: 'applyStarter', pageId: 'draft', starter });
    expect(execute).not.toHaveBeenCalled();
    expect(onDismiss).toHaveBeenCalledWith('draft');
  });

  it('opens the template picker for this page and stays, so closing the picker leaves the strip', async () => {
    vault();
    const { container, onDismiss } = await mount();
    await click(byText('button', 'Browse templates…', container));
    expect(post).toHaveBeenCalledWith({ type: 'browseTemplates', pageId: 'draft' });
    expect(onDismiss).not.toHaveBeenCalled();
  });

  it('hides when the page is typed in, and not for a change that leaves it empty', async () => {
    vault();
    const { onDismiss } = await mount();
    await act(async () => { editor!.commands.insertContentAt(editor!.state.doc.content.size, { type: 'paragraph' }); });
    expect(editor!.isEmpty).toBe(true);
    expect(onDismiss).not.toHaveBeenCalled();
    await act(async () => { editor!.commands.insertContent('a'); });
    expect(onDismiss).toHaveBeenCalledWith('draft');
  });

  it('stops listening to a page it was unmounted from', async () => {
    vault();
    const { onDismiss } = await mount();
    cleanup();
    await act(async () => { editor!.commands.insertContent('a'); });
    expect(onDismiss).not.toHaveBeenCalled();
  });
});

describe('an empty document', () => {
  it('has no block, or blocks with no content', () => {
    expect(isEmptyDoc({ type: 'doc' })).toBe(true);
    expect(isEmptyDoc({ type: 'doc', content: [] })).toBe(true);
    expect(isEmptyDoc({ type: 'doc', content: [{ type: 'paragraph' }, { type: 'paragraph' }] })).toBe(true);
    expect(isEmptyDoc({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'a' }] }] })).toBe(false);
    expect(isEmptyDoc({ type: 'doc', content: [{ type: 'horizontalRule' }] })).toBe(false);
  });
});
