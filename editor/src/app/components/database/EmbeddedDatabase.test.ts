// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, ViewDef } from '../../../core/model';
import { EmbeddedDatabase } from './EmbeddedDatabase';
import { act, byLabel, byText, cleanup, click, createElement, mountDatabase, render } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const view = (id: string, name: string, extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id, type: 'table', name, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const database: DatabaseDef = {
  description: 'Where I apply',
  properties: [
    { id: 'role', name: 'Role', type: 'text', options: [] },
    { id: 'n', name: 'Count', type: 'number', options: [] },
  ],
  views: [view('v1', 'All'), view('v2', 'Counts', { properties: ['n'] })],
};
const rows = [{ id: 'r1', title: 'One', properties: { role: 'Engineer', n: 2 } }];

async function open(linked: string | null) {
  mountDatabase(database, rows);
  return render(createElement(EmbeddedDatabase, { pageId: 'db', editable: true, view: linked }));
}
const columns = (root: HTMLElement) => [...root.querySelectorAll('thead th')].map((th) => th.textContent).filter(Boolean);

describe('an embedded database', () => {
  it('keeps a second press on Options from reopening the menu or returning to the document caret', async () => {
    const root = await open(null);
    const editor = document.createElement('div');
    editor.setAttribute('contenteditable', 'true');
    editor.tabIndex = 0;
    document.body.append(editor);
    root.setAttribute('contenteditable', 'false');
    editor.append(root);
    const options = byLabel<HTMLButtonElement>('Database options', root);
    editor.focus();
    await click(options);
    expect(document.querySelector('[role="menu"]')).not.toBeNull();
    // Safari leaves focus on the editor for a button press. An uncancelled
    // mousedown blurs the open menu before the click reaches the trigger.
    await act(async () => {
      if (options.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }))) {
        (document.activeElement as HTMLElement).blur();
      }
    });
    await click(options);
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(document.activeElement).toBe(options);
    await click(byText('[role="tab"]', 'Counts'));
    expect(columns(root)).toEqual(['Name', 'Count']);
  });

  it('shows every view as tabs, and the description at its top', async () => {
    const root = await open(null);
    expect([...root.querySelectorAll('[role="tab"]')].map((tab) => tab.textContent?.trim())).toEqual(['All', 'Counts']);
    expect(byLabel<HTMLTextAreaElement>('Description').value).toBe('Where I apply');
    expect(root.querySelector('.inline-database-title')!.textContent).toBe('Jobs');
    await click(byText('[role="tab"]', 'Counts'));
    expect(columns(root)).toEqual(['Name', 'Count']);
  });
});

describe('a linked view', () => {
  it('shows only the view it names, found by name, with no tabs to leave it', async () => {
    const root = await open('Counts');
    expect(root.querySelector('[role="tablist"]')).toBeNull();
    expect(root.querySelector('.db-tab')!.textContent).toBe('Counts');
    expect(columns(root)).toEqual(['Name', 'Count']);
    expect(root.querySelector('.inline-database-title')!.textContent).toContain('Jobs › Counts');
  });

  it('finds the view by id as well, ignoring case in a name', async () => {
    expect(columns(await open('v1'))).toEqual(['Name', 'Role', 'Count']);
    cleanup();
    expect(columns(await open('COUNTS'))).toEqual(['Name', 'Count']);
  });

  it('shows the database with its tabs when the view is gone, rather than nothing', async () => {
    const root = await open('Deleted view');
    expect(root.querySelectorAll('[role="tab"]')).toHaveLength(2);
    expect(root.querySelector('.inline-database-title')!.textContent).toBe('Jobs');
  });
});
