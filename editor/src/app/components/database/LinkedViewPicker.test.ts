// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DatabaseDef, ViewDef } from '../../../core/model';
import { getMirror } from '../../../host/mirror';
import { databasesMatching, openLinkedViewPicker, viewRefFor } from './LinkedViewPicker';
import { act, byLabel, byText, change, cleanup, click, key, mountDatabase } from './testkit';

afterEach(cleanup);

const view = (id: string, name: string): ViewDef =>
  ({ id, type: 'table', name, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }) as ViewDef;
const database = (...views: ViewDef[]): DatabaseDef => ({ properties: [], views });
const page = (id: string, title: string, extra: Record<string, unknown> = {}) => ({ id, path: `${id}.md`, title, icon: null, parent: null, ...extra });

// 'db' is the first database of the mirror, the others come with it
function mount() {
  mountDatabase(database(view('v1', 'Table'), view('v2', 'Board'), view('v3', 'By status')), [], [
    page('books', 'Books', { database: database(view('b1', 'Table')) }),
    page('old', 'Old jobs', { database: database(view('o1', 'Table')), trashedAt: 1 }),
    page('notes', 'Jobs notes'),
    page('archive', 'Jobs archive', { database: database(view('a1', 'Table')), archivedAt: 1 }),
  ]);
}

describe('databasesMatching', () => {
  it('finds databases only, not pages, trashed or archived ones', () => {
    mount();
    expect(databasesMatching(getMirror(), '').map((item) => item.id).sort()).toEqual(['books', 'db']);
    expect(databasesMatching(getMirror(), 'jobs').map((item) => item.id)).toEqual(['db']);
  });

  it('puts titles that begin with the text before titles that only contain it, and ignores case and accents', () => {
    mountDatabase(database(view('v1', 'Table')), [], [
      page('a', 'Reading list', { database: database(view('x', 'Table')) }),
      page('b', 'Great reads', { database: database(view('y', 'Table')) }),
      page('c', 'Éclair log', { database: database(view('z', 'Table')) }),
    ]);
    expect(databasesMatching(getMirror(), 'REA').map((item) => item.id)).toEqual(['a', 'b']);
    expect(databasesMatching(getMirror(), 'eclair').map((item) => item.id)).toEqual(['c']);
  });

  it('stops at the limit', () => {
    mount();
    expect(databasesMatching(getMirror(), '', 1)).toHaveLength(1);
  });
});

describe('viewRefFor', () => {
  it('names a view by its name when that reads safely in a link and no other view has it', () => {
    const db = database(view('v1', 'Board'), view('v2', 'Table'));
    expect(viewRefFor(db, db.views[0]!)).toBe('Board');
  });

  it('falls back to the id for a name that would break a link, an empty name and a repeated name', () => {
    const db = database(view('v1', 'A|B'), view('v2', 'C]'), view('v3', ''), view('v4', 'Same'), view('v5', 'same'), view('v6', 'H#1'));
    for (const item of db.views) expect(viewRefFor(db, item)).toBe(item.id);
  });
});

describe('the picker', () => {
  const open = () => {
    mount();
    const picked = vi.fn();
    act(() => {
      openLinkedViewPicker(new DOMRect(10, 10, 0, 16), picked);
    });
    return picked;
  };
  const rows = () => [...document.querySelectorAll('.relation-option')].map((item) => item.textContent);

  it('lists the databases and narrows them as a name is typed', async () => {
    open();
    expect(rows()).toEqual(['Books', 'Jobs']);
    await change(byLabel<HTMLInputElement>('Search databases'), 'job');
    expect(rows()).toEqual(['Jobs']);
    await change(byLabel<HTMLInputElement>('Search databases'), 'zzz');
    expect(rows()).toEqual([]);
    expect(document.body.textContent).toContain('No databases match.');
  });

  it('hands over a database with one view straight away, with no view named', async () => {
    const picked = open();
    await click(byText('.relation-option', 'Books'));
    expect(picked).toHaveBeenCalledWith('books', 'Books', null);
  });

  it('asks which view for a database with several, and hands over the one chosen by name', async () => {
    const picked = open();
    await click(byText('.relation-option', 'Jobs'));
    expect(picked).not.toHaveBeenCalled();
    expect(rows()).toEqual(['All views', 'Table', 'Board', 'By status']);
    await click(byText('.relation-option', 'Board'));
    expect(picked).toHaveBeenCalledWith('db', 'Jobs', 'Board');
  });

  it('hands over the whole database with All views', async () => {
    const picked = open();
    await click(byText('.relation-option', 'Jobs'));
    await click(byText('.relation-option', 'All views'));
    expect(picked).toHaveBeenCalledWith('db', 'Jobs', null);
  });

  it('goes back from the views to the databases', async () => {
    open();
    await click(byText('.relation-option', 'Jobs'));
    await click(document.querySelector<HTMLButtonElement>('.link-button')!);
    expect(rows()).toEqual(['Books', 'Jobs']);
  });

  it('Enter picks the first match', async () => {
    const picked = open();
    await key(byLabel('Search databases'), 'Enter');
    expect(picked).toHaveBeenCalledWith('books', 'Books', null);
  });

  it('closes after a pick', async () => {
    open();
    await click(byText('.relation-option', 'Books'));
    expect(document.querySelector('.popover')).toBeNull();
  });
});
