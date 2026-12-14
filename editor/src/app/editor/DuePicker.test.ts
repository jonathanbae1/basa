// @vitest-environment happy-dom
// The picker of a to-do's date and reminder: what each choice writes into the line, and what it refuses.
import { Editor } from '@tiptap/core';
import type { JSONContent } from '@tiptap/core';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { docToMarkdown } from '../../core/markdown/serialize';
import type { DocNode } from '../../core/model';
import { setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { preloadOverlays } from '../components/lazyOverlay';
import { act, change, cleanup, click, createElement, render } from '../components/database/testkit';
import { DuePicker } from './DuePicker';
import { createExtensions } from './extensions';

const toast = vi.fn();
let editor: Editor;

beforeAll(async () => { await preloadOverlays(); });
beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  // Friday 11 December 2026, 10:00
  vi.setSystemTime(new Date(2026, 11, 11, 10, 0));
  toast.mockClear();
  setHost({ getPreferences: () => ({ locale: 'en', reminders: [] }), toast } as unknown as EditorHost);
});
afterEach(() => {
  cleanup();
  editor?.view.dom.parentElement?.remove();
  editor?.destroy();
  vi.useRealTimers();
});

async function open(source: string, onClose = vi.fn()) {
  editor = new Editor({
    element: document.body.appendChild(document.createElement('div')),
    extensions: createExtensions({
      getTitle: () => null, subscribe: () => () => {}, open: () => {}, findPages: () => [], createPage: () => null,
      resolveTarget: () => null, createFromTarget: () => null, renderEmbed: () => null, openTag: () => {},
      createChild: () => null, openDate: () => {}, onBlockMenu: () => {}, resolvePage: () => null,
    }),
    content: markdownToDoc(source) as JSONContent,
  });
  // a position at the end of the first line, where the chip sits
  const line = 2 + editor.state.doc.firstChild!.firstChild!.firstChild!.content.size;
  await render(createElement(DuePicker, { editor, pos: line, anchor: new DOMRect(40, 40, 60, 20), onClose }));
  return onClose;
}
const saved = () => docToMarkdown(editor.getJSON() as DocNode, { titleOf: () => null });
const popover = () => document.querySelector<HTMLElement>('.due-popover');
const button = (label: string | RegExp) => [...document.querySelectorAll<HTMLButtonElement>('.due-popover button')]
  .find((node) => (typeof label === 'string' ? node.textContent === label : label.test(node.textContent ?? '')))!;
const day = (key: string) => document.querySelector<HTMLElement>(`.due-popover [data-day="${key}"]`)!;
const times = () => [...document.querySelectorAll<HTMLElement>('.due-times button')];

describe('the picker of a to-do', () => {
  it('accepts a complete quick date, but never drops extra words or writes a past reminder', async () => {
    await open('- [ ] Review ^a1\n');
    const input = document.querySelector<HTMLInputElement>('.due-popover input[name="when"]')!;
    const submit = async (value: string) => {
      await change(input, value);
      await act(async () => { input.form!.requestSubmit(); });
    };
    await submit('내일 오후 3시');
    expect(saved()).toBe('- [ ] Review 📅 2026-12-12 15:00 ^a1\n');
    await submit('today 9am');
    expect(toast).toHaveBeenCalledWith('That time has already passed.', { tone: 'error' });
    await submit('Review tomorrow');
    expect(input.getAttribute('aria-invalid')).toBe('true');
    expect(saved()).toBe('- [ ] Review 📅 2026-12-12 15:00 ^a1\n');
  });

  it('writes a day at once and stays open for the reminder, which a day offers only from today on', async () => {
    const onClose = await open('- [ ] Send invoice ^a1\n');
    expect(document.querySelector('.due-remind')).toBeNull();
    await click(button('Tomorrow'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-12 ^a1\n');
    expect(popover()).not.toBeNull();
    expect(onClose).not.toHaveBeenCalled();
    expect(document.querySelector('.due-heading')!.textContent).toBe('Remind me at');
    expect(button('Tomorrow').getAttribute('aria-pressed')).toBe('true');
    await click(day('2026-12-21'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-21 ^a1\n');
    expect(popover()).not.toBeNull();
  });

  it('takes Today, Tomorrow and Next week, the Monday after this week', async () => {
    await open('- [ ] Send invoice\n');
    await click(button('Next week'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-14\n');
    await click(button('Today'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-11\n');
  });

  it('sets, moves and clears the reminder time with the three presets, and takes another time', async () => {
    await open('- [ ] Send invoice 📅 2026-12-15\n');
    expect(times().map((node) => node.textContent?.replace(/\s/g, ' '))).toEqual(['9:00 AM', '1:00 PM', '6:00 PM', 'Other…']);
    await click(times()[0]!);
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-15 09:00\n');
    expect(times()[0]!.getAttribute('aria-pressed')).toBe('true');
    await click(times()[1]!);
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-15 13:00\n');
    await click(times()[1]!);
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-15\n');
    await click(times()[3]!);
    await change(document.querySelector<HTMLInputElement>('.due-other input')!, '07:30');
    await act(async () => { document.querySelector<HTMLFormElement>('.due-other')!.requestSubmit(); });
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-15 07:30\n');
    expect(document.querySelector('.due-other')).toBeNull();
  });

  it('offers no reminder for a day that has gone by', async () => {
    await open('- [ ] Send invoice 📅 2026-12-01\n');
    expect(document.querySelector('.due-remind')).toBeNull();
    expect(button('Clear').disabled).toBe(false);
  });

  it('refuses a time that has already passed today with the message of the date menu, and writes nothing', async () => {
    await open('- [ ] Send invoice 📅 2026-12-11\n');
    vi.setSystemTime(new Date(2026, 11, 11, 14, 0));
    await click(times()[1]!);
    expect(toast).toHaveBeenCalledWith('That time has already passed.', { tone: 'error' });
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-11\n');
    await click(times()[2]!);
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-11 18:00\n');
  });

  it('keeps the reminder time when the day moves, unless the time is then past', async () => {
    await open('- [ ] Send invoice 📅 2026-12-15 09:00\n');
    await click(day('2026-12-16'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-16 09:00\n');
    await click(button('Today'));
    expect(saved()).toBe('- [ ] Send invoice 📅 2026-12-11\n');
  });

  it('clears the date and the time and closes', async () => {
    const onClose = await open('- [ ] Call Meta 📅 2026-11-20 09:00 #work ^a1\n');
    await click(button('Clear'));
    expect(saved()).toBe('- [ ] Call Meta #work ^a1\n');
    expect(onClose).toHaveBeenCalled();
  });

  it('closes when the to-do it is for is gone', async () => {
    const onClose = await open('- [ ] Send invoice\n');
    await act(async () => { editor.commands.clearContent(); });
    expect(onClose).toHaveBeenCalled();
  });
});
