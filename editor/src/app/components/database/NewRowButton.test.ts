// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DatabaseDef } from '../../../core/model';
import type { Command, EditorHost } from '../../../host/EditorHost';
import { setHost } from '../../../host/EditorHost';
import { openPage } from '../../../host/router';
import { NewRowButton } from './NewRowButton';
import { byLabel, cleanup, click, createElement, menuItem, menuLabels, mountDatabase, render } from './testkit';

vi.mock('../../../host/router', () => ({ openPage: vi.fn() }));

afterEach(cleanup);

const template = (id: string, title: string, templateFor = 'db') => ({
  id, path: `${id}.md`, title, icon: null, parent: null, extra: { templateFor },
});
const base: DatabaseDef = {
  properties: [], views: [{ id: 'v', type: 'table', name: 'Table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }],
};

async function open(database: DatabaseDef, templates = [template('t1', 'Interview'), template('t2', 'Cold email'), template('t3', 'Elsewhere', 'other')]) {
  mountDatabase(database, [], templates);
  // commands are only recorded here: the templates' own commands belong to the core
  const execute = vi.fn((_commands: Command[]) => ({ ok: true as const, value: undefined }));
  setHost({ execute, getPreferences: () => ({ locale: 'en' }), toast: vi.fn() } as unknown as EditorHost);
  const created = vi.fn();
  await render(createElement(NewRowButton, { dbId: 'db', onCreated: created }));
  return { execute, created };
}
const sent = (execute: { mock: { calls: Array<[Command[]]> } }, call = execute.mock.calls.length - 1): Command[] =>
  execute.mock.calls[call]![0];
const openMenu = () => click(byLabel('New row options'));

describe('the New button', () => {
  it('makes an empty row when the database has no default template, and hands it over', async () => {
    const { execute, created } = await open(base);
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'New')!);
    expect(sent(execute)).toEqual([expect.objectContaining({ type: 'page.create', parentId: 'db' })]);
    const command = sent(execute)[0] as Extract<Command, { type: 'page.create' }>;
    expect(created).toHaveBeenCalledWith(command.id);
  });

  it('makes the row from the default template when there is one', async () => {
    const { execute, created } = await open({ ...base, defaultTemplate: 't2' });
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'New')!);
    expect(sent(execute)[0]).toMatchObject({ type: 'page.createFromTemplate', templateId: 't2', parentId: 'db' });
    expect(created).toHaveBeenCalledTimes(1);
  });

  it('does not hand over a row the host refused', async () => {
    const { created } = await open(base);
    setHost({ execute: () => ({ ok: false, error: 'no' }), getPreferences: () => ({ locale: 'en' }), toast: vi.fn() } as unknown as EditorHost);
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'New')!);
    expect(created).not.toHaveBeenCalled();
  });
});

describe('the arrow menu', () => {
  it('lists the templates of this database only, then Empty page, New template and Set as default', async () => {
    await open(base);
    await openMenu();
    expect(menuLabels()).toEqual(['Interview', 'Cold email', 'Empty page', 'New template', 'Set as default']);
  });

  it('with no templates offers Empty page and New template, and no default to set', async () => {
    await open(base, []);
    await openMenu();
    expect(menuLabels()).toEqual(['Empty page', 'New template']);
  });

  it('a template makes a row from it', async () => {
    const { execute, created } = await open(base);
    await openMenu();
    await click(menuItem('Cold email'));
    expect(sent(execute)).toEqual([
      expect.objectContaining({ type: 'page.createFromTemplate', templateId: 't2', parentId: 'db', tzOffsetMinutes: 0 - new Date().getTimezoneOffset() }),
    ]);
    expect(created).toHaveBeenCalledTimes(1);
  });

  it('Empty page makes an empty row even when a default template is set', async () => {
    const { execute } = await open({ ...base, defaultTemplate: 't1' });
    await openMenu();
    await click(menuItem('Empty page'));
    expect(sent(execute)).toEqual([expect.objectContaining({ type: 'page.create', parentId: 'db' })]);
  });

  it('New template makes an empty template for this database and opens it', async () => {
    const { execute } = await open(base);
    await openMenu();
    await click(menuItem('New template'));
    const command = sent(execute)[0] as Extract<Command, { type: 'page.createTemplate' }>;
    expect(command).toMatchObject({ type: 'page.createTemplate', templateFor: 'db' });
    // no title is sent: the template is untitled, and a row made from it is untitled too
    expect('title' in command).toBe(false);
    expect(openPage).toHaveBeenCalledWith(command.id);
  });

  it('shows a template with no title as "Untitled template", in the list and in Set as default', async () => {
    await open(base, [template('t1', 'Untitled'), template('t2', ''), template('t3', 'Interview')]);
    await openMenu();
    expect(menuLabels().slice(0, 4)).toEqual(['Untitled template', 'Untitled template', 'Interview', 'Empty page']);
    await click(menuItem('Set as default'));
    expect(menuLabels().slice(-4)).toEqual(['Untitled template', 'Untitled template', 'Interview', 'No default']);
  });

  it('marks the default template', async () => {
    await open({ ...base, defaultTemplate: 't2' });
    await openMenu();
    expect(menuItem('Cold email').getAttribute('aria-checked')).toBe('true');
    expect(menuItem('Interview').getAttribute('aria-checked')).toBe('false');
  });

  it('Set as default lists the templates and None, and writes defaultTemplate', async () => {
    const { execute } = await open(base);
    await openMenu();
    await click(menuItem('Set as default'));
    expect(menuLabels().slice(-3)).toEqual(['Interview', 'Cold email', 'No default']);
    await click([...document.querySelectorAll<HTMLButtonElement>('.menu-item')].filter((item) => item.textContent === 'Interview').at(-1)!);
    expect(sent(execute)[0]).toMatchObject({ type: 'database.set', id: 'db', database: { defaultTemplate: 't1' } });
  });

  it('No default takes the default away', async () => {
    const { execute } = await open({ ...base, defaultTemplate: 't1' });
    await openMenu();
    await click(menuItem('Set as default'));
    await click(menuItem('No default'));
    const set = sent(execute)[0] as Extract<Command, { type: 'database.set' }>;
    expect(set.type).toBe('database.set');
    expect('defaultTemplate' in set.database).toBe(false);
  });
});
