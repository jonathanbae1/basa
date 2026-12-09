// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { DatabaseDef } from '../../core/model';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { getState, useWorkspace } from '../../host/workspace';
import { INTO_KEY, REPEATS, RepeatBar, destinationOf, pagePath, repeatOf, withRecurrence } from './RepeatBar';
import { byLabel, byText, change, choose, cleanup, click, createElement, mountDatabase, render } from './database/testkit';

afterEach(cleanup);

const database: DatabaseDef = { properties: [], views: [] };
type Extra = Record<string, unknown>;

const base = { icon: null };
const pages = (extra: Extra, tpls: Extra = {}, more: Array<Record<string, unknown>> = []) => [
  { ...base, id: 'tpls', path: 'Templates.md', title: 'Templates', parent: null, kind: 'templates' as const, extra: tpls },
  { ...base, id: 'tpl', path: 'Templates/Weekly review.md', title: 'Weekly review', parent: 'tpls', extra },
  { ...base, id: 'work', path: 'Work.md', title: 'Work', parent: null },
  { ...base, id: 'meetings', path: 'Work/Meetings.md', title: 'Meetings', parent: 'work' },
  { ...base, id: 'cafe', path: 'Cafe.md', title: 'Café', parent: null },
  { ...base, id: 'blank', path: 'Blank.md', title: '', parent: null },
  { ...base, id: 'gone', path: 'Gone.md', title: 'Gone', parent: null, trashedAt: 5 },
  { ...base, id: 'goneChild', path: 'Gone/Child.md', title: 'Child', parent: 'gone' },
  ...more,
] as never[];

function Live({ editable = true }: { editable?: boolean }) {
  return createElement(RepeatBar, { page: useWorkspace().pages['tpl']!, editable });
}

async function open(extra: Extra, options: { device?: string; tpls?: Extra; more?: Array<Record<string, unknown>> } = {}) {
  const mounted = mountDatabase(database, [], pages(extra, options.tpls, options.more));
  setHost({ ...getHost(), getPreferences: () => ({ locale: 'en', deviceId: options.device }) } as unknown as EditorHost);
  const container = await render(createElement(Live));
  return { mounted, container };
}

const offered = () => [...document.querySelectorAll<HTMLElement>('.move-target')].map((item) => [item.textContent, item.style.paddingLeft]);

describe('the keys of a repeating template', () => {
  it('names the periods the core makes pages for', () => {
    expect(REPEATS).toEqual(['daily', 'weekdays', 'weekly', 'monthly']);
  });

  it.each([
    [{ repeat: ' WEEKDAYS ' }, 'weekdays'],
    [{ repeat: 'Daily' }, 'daily'],
    [{ repeat: 'yearly' }, null],
    [{ repeat: 5 }, null],
    [{ repeat: null }, null],
    [{ Repeat: 'monthly', repeat: 'daily' }, 'daily'],
  ])('reads the period of %j as %s', (extra, period) => {
    expect(repeatOf(extra)).toBe(period);
  });

  it.each([
    ['[[Work/Meetings|the meetings]]', 'Work/Meetings'],
    ['[[A#h]]', 'A#h'],
    ['A', 'A'],
    ['[[a]] [[b]]', 'a]] [[b'],
    ['[[ ]]', null],
    ['', null],
    [5, null],
    [null, null],
  ])('reads the destination %j as %s', (value, text) => {
    expect(destinationOf({ 'repeat-into': value })).toBe(text);
  });

  it('keeps the order and spelling of the keys and puts new ones last, without changing what it was given', () => {
    const given = { b: 1, Repeat: 'daily', c: 2 };
    expect(Object.entries(withRecurrence(given, { repeat: 'weekly', [INTO_KEY]: '[[Work]]' }))).toEqual([
      ['b', 1], ['Repeat', 'weekly'], ['c', 2], ['repeat-into', '[[Work]]'],
    ]);
    expect(given).toEqual({ b: 1, Repeat: 'daily', c: 2 });
    expect(withRecurrence({ repeat: 'daily' }, { missing: null })).toEqual({ repeat: 'daily' });
  });

  it('writes the path of a page as the titles from the top, and nothing for a page that is not there', async () => {
    mountDatabase(database, [], pages({}, {}, [{ ...base, id: 'blank2', path: 'Work/Blank.md', title: '', parent: 'work' }]));
    const state = getState();
    expect(pagePath(state, 'meetings')).toBe('Work/Meetings');
    expect(pagePath(state, 'tpl')).toBe('Templates/Weekly review');
    expect(pagePath(state, 'blank2')).toBe('Work/Untitled');
    expect(pagePath(state, 'nope')).toBe('');
  });
});

describe('the pages a template may send its pages to', () => {
  it('are listed by title with children below their page, without the trash or the Templates page', async () => {
    await open({ repeat: 'daily' });
    await click(byText('button.button', 'Top level'));
    expect(offered()).toEqual([
      ['Top level', ''],
      ['Café', '12px'],
      ['Jobs', '12px'],
      ['Untitled', '12px'],
      ['Work', '12px'],
      ['Meetings', '28px'],
    ]);
  });

  it('are found by what is typed, folded and trimmed, in a flat list, with no Top level', async () => {
    await open({ repeat: 'daily' });
    await click(byText('button.button', 'Top level'));
    const field = byLabel<HTMLInputElement>('Find a page');
    for (const query of ['caf', 'CAFÉ', ' cafe ']) {
      await change(field, query);
      expect(offered()).toEqual([['Café', '12px']]);
    }
    await change(field, 'meet');
    expect(offered()).toEqual([['Meetings', '12px']]);
    await change(field, 'work meet');
    expect(offered()).toEqual([]);
    expect(document.querySelector('.move-empty')!.textContent).toBe('No matching pages.');
  });
});

describe('choosing a period', () => {
  it('leaves the device of the Templates page alone when it is set to Never', async () => {
    const { mounted } = await open({ repeat: 'weekly', 'repeat-into': '[[Work]]' }, { device: 'dev-1', tpls: { note: 'kept' } });
    await choose('Repeat', 'Never');
    expect(mounted.page('tpl').extra).toEqual({});
    expect(mounted.page('tpls').extra).toEqual({ note: 'kept' });
    expect(mounted.execute).toHaveBeenCalledTimes(1);
    expect(mounted.execute.mock.calls[0]![0]).toHaveLength(1);
  });

  it('writes to the Templates page only when it names no device and this device is known', async () => {
    const { mounted } = await open({}, { tpls: { repeatScheduler: 7 } });
    await choose('Repeat', 'Every day');
    // no device id: the template alone
    expect(mounted.execute.mock.calls[0]![0]).toHaveLength(1);
    cleanup();
    const second = await open({}, { device: 'dev-1', tpls: { repeatScheduler: 7 } });
    await choose('Repeat', 'Every day');
    // a number is not a name for a device
    expect(second.mounted.page('tpls').extra).toEqual({ repeatScheduler: 'dev-1' });
  });
});
