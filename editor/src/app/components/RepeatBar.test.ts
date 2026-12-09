// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { DatabaseDef } from '../../core/model';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { getState, useWorkspace } from '../../host/workspace';
import { INTO_KEY, LAST_KEY, REPEAT_KEY, RepeatBar, destinationOf, isTemplatePage, repeatOf, withRecurrence } from './RepeatBar';
import { byLabel, byText, change, choose, cleanup, click, createElement, mountDatabase, render } from './database/testkit';
import type { Mounted } from './database/testkit';

afterEach(cleanup);

const database: DatabaseDef = { properties: [], views: [] };

type Extra = Record<string, unknown>;

// the Templates page with the template `tpl`, and pages the template may make its pages in
const pages = (extra: Extra, tpls: Extra = {}) => [
  { id: 'tpls', path: 'Templates.md', title: 'Templates', icon: null, parent: null, kind: 'templates' as const, extra: tpls },
  { id: 'tpl', path: 'Templates/Weekly review.md', title: 'Weekly review', icon: null, parent: 'tpls', extra },
  { id: 'work', path: 'Work.md', title: 'Work', icon: null, parent: null },
  { id: 'meetings', path: 'Work/Meetings.md', title: 'Meetings', icon: null, parent: 'work' },
  { id: 'old', path: 'Work/Old.md', title: 'Old', icon: null, parent: 'work' },
];

function Live({ editable }: { editable: boolean }) {
  return createElement(RepeatBar, { page: useWorkspace().pages['tpl']!, editable });
}

async function open(extra: Extra, editable = true, options: { device?: string; tpls?: Extra } = {}) {
  const mounted = mountDatabase(database, [], pages(extra, options.tpls));
  // the shell sends this device's id with the preferences
  setHost({ ...getHost(), getPreferences: () => ({ locale: 'en', deviceId: options.device }) } as unknown as EditorHost);
  const container = await render(createElement(Live, { editable }));
  return { mounted, container };
}

const extraOf = (mounted: Mounted) => mounted.page('tpl').extra;

// the last page.setFields the bar sent for the template
function lastFields(mounted: Mounted) {
  const sent = mounted.execute.mock.calls.flatMap((call) => call[0]).filter((command) => command.type === 'page.setFields' && command.id === 'tpl');
  const last = sent.at(-1);
  if (!last || last.type !== 'page.setFields') throw new Error('no page.setFields was sent');
  return last;
}

describe('the repeat bar of a template', () => {
  it('writes the period under its key and keeps every other key of the template', async () => {
    const { mounted } = await open({ templateFor: 'db', note: 'kept' });
    await choose('Repeat', 'Every week');
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', note: 'kept', repeat: 'weekly' });
    // the whole of the keys travel: page.setFields replaces the template's keys
    expect(lastFields(mounted).extra).toEqual({ templateFor: 'db', note: 'kept', repeat: 'weekly' });
  });

  describe('and the device that makes the pages', () => {
    const tplsExtra = (mounted: Mounted) => mounted.page('tpls').extra;

    it('names this device on the Templates page when the first repeat is set, and the template in the same batch', async () => {
      const { mounted } = await open({}, true, { device: 'dev-1' });
      await choose('Repeat', 'Every week');
      expect(tplsExtra(mounted)).toEqual({ repeatScheduler: 'dev-1' });
      expect(extraOf(mounted)).toEqual({ repeat: 'weekly' });
      expect(mounted.execute).toHaveBeenCalledTimes(1);
    });

    it('leaves a device that is named alone, and says nothing about it', async () => {
      const { mounted, container } = await open({ repeat: 'daily' }, true, { device: 'dev-1', tpls: { repeatScheduler: 'dev-2' } });
      expect(container.textContent).not.toContain('No device makes these pages yet.');
      await choose('Repeat', 'Every week');
      expect(tplsExtra(mounted)).toEqual({ repeatScheduler: 'dev-2' });
    });

    it('says no device makes the pages of a repeating template that has none named, and takes the job on a click', async () => {
      const { mounted, container } = await open({ repeat: 'daily' }, true, { device: 'dev-1', tpls: { note: 'kept' } });
      expect(container.textContent).toContain('No device makes these pages yet.');
      // nothing was written to say so: opening writes nothing
      expect(mounted.execute).not.toHaveBeenCalled();
      await click(byText('button', 'Make them on this device'));
      expect(tplsExtra(mounted)).toEqual({ note: 'kept', repeatScheduler: 'dev-1' });
      expect(container.textContent).not.toContain('No device makes these pages yet.');
    });

    it('offers nothing in a page that is not editable', async () => {
      const { container } = await open({ repeat: 'daily' }, false, { device: 'dev-1' });
      expect(container.textContent).not.toContain('Make them on this device');
    });
  });

  it('writes the destination as a link by the place of the page, a nested page by its whole path', async () => {
    const { mounted, container } = await open({ repeat: 'daily' });
    expect(container.textContent).toContain('makes a new page in');
    await click(byText('button.button', 'Top level'));
    await click(byText('.move-target', 'Meetings'));
    expect(extraOf(mounted)).toEqual({ repeat: 'daily', 'repeat-into': '[[Work/Meetings]]' });
    await click(byText('button.button', 'Work/Meetings'));
    await click(byText('.move-target', 'Top level'));
    expect(extraOf(mounted)).toEqual({ repeat: 'daily' });
  });

  it('offers neither the Templates page nor a page inside it as a destination', async () => {
    await open({ repeat: 'daily' });
    await click(byText('button.button', 'Top level'));
    const offered = [...document.querySelectorAll('.move-target')].map((item) => item.textContent);
    // `Jobs` is the database the test kit mounts
    expect(offered).toEqual(['Top level', 'Jobs', 'Work', 'Meetings', 'Old']);
  });

  it('finds the page to offer by what is typed', async () => {
    await open({ repeat: 'daily' });
    await click(byText('button.button', 'Top level'));
    await change(byLabel<HTMLInputElement>('Find a page'), 'meet');
    expect([...document.querySelectorAll('.move-target')].map((item) => item.textContent)).toEqual(['Meetings']);
  });

  it('turning it off removes the period, the destination and the last period made, and nothing else', async () => {
    const { mounted } = await open({ templateFor: 'db', repeat: 'weekly', 'repeat-into': '[[Work]]', 'repeat-last': '2026-11-16', note: 'kept' });
    await choose('Repeat', 'Never');
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', note: 'kept' });
  });

  it('finds the keys whatever their case and writes them back under the name they have', async () => {
    const { mounted, container } = await open({ Repeat: 'Weekly', 'Repeat-Into': '[[Work]]' });
    expect(container.textContent).toContain('Every week');
    expect(byText('button.button', 'Work')).toBeTruthy();
    await choose('Repeat', 'Every day');
    expect(extraOf(mounted)).toEqual({ Repeat: 'daily', 'Repeat-Into': '[[Work]]' });
  });

  it('shows a period it does not know as never, with no destination to set', async () => {
    const { container } = await open({ repeat: 'hourly' });
    expect(container.textContent).toContain('Never');
    expect(container.querySelector('.button.small')).toBeNull();
  });

  it('shows the database of a database template as the destination until another is chosen', async () => {
    const { mounted } = await open({ repeat: 'daily', templateFor: 'work' });
    expect(byText('button.button', 'Work')).toBeTruthy();
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('writes nothing in a page that is not editable', async () => {
    const { mounted } = await open({ repeat: 'daily' }, false);
    expect(byLabel<HTMLButtonElement>('Repeat').disabled).toBe(true);
    expect(byText<HTMLButtonElement>('button.button', 'Top level').disabled).toBe(true);
    expect(mounted.execute).not.toHaveBeenCalled();
  });
});

describe('the keys of a repeating template', () => {
  it('are read and changed whatever their case, and null removes one', () => {
    expect(repeatOf({ Repeat: ' Weekdays ' })).toBe('weekdays');
    expect(repeatOf({ repeat: 'sometimes' })).toBeNull();
    expect(repeatOf({})).toBeNull();
    expect(destinationOf({ 'repeat-into': '[[Work/Meetings|the meetings]]' })).toBe('Work/Meetings');
    expect(destinationOf({ 'repeat-into': '  ' })).toBeNull();
    expect(withRecurrence({ Repeat: 'daily', note: 1 }, { [REPEAT_KEY]: 'weekly', [INTO_KEY]: '[[Work]]' })).toEqual({
      Repeat: 'weekly', note: 1, 'repeat-into': '[[Work]]',
    });
    expect(withRecurrence({ repeat: 'daily', 'repeat-last': 'x' }, { [REPEAT_KEY]: null, [LAST_KEY]: null })).toEqual({});
  });

  it('belong to a page directly under the Templates page and to no other', () => {
    const mounted = mountDatabase(database, [], pages({}));
    const state = getState();
    expect(isTemplatePage(state, mounted.page('tpl'))).toBe(true);
    expect(isTemplatePage(state, mounted.page('work'))).toBe(false);
    expect(isTemplatePage(state, mounted.page('tpls'))).toBe(false);
  });
});
