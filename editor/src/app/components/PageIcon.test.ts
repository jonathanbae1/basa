// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { PageMeta } from '../../core/model';
import { cleanup, createElement, render } from './database/testkit';
import { PageIcon } from './PageIcon';

afterEach(cleanup);

const draw = async (patch: Partial<PageMeta>) => {
  const page = { id: 'p', kind: 'page', icon: null, dailyDate: null, encrypted: false, ...patch } as PageMeta;
  const container = await render(createElement(PageIcon, { page }));
  return container.firstElementChild!;
};

describe('PageIcon', () => {
  it.each([
    ['page', 'lucide-file-text', 'icon-kind-page'],
    ['journal', 'lucide-book-open', 'icon-kind-journal'],
    ['database', 'lucide-table-2', 'icon-kind-database'],
    ['canvas', 'lucide-layout-dashboard', 'icon-kind-canvas'],
    ['templates', 'lucide-layout-template', 'icon-kind-templates'],
  ])('draws an icon for a %s', async (kind, icon, marker) => {
    const svg = await draw({ kind: kind as PageMeta['kind'] });
    expect(svg.classList.contains(icon)).toBe(true);
    expect(svg.classList.contains(marker)).toBe(true);
    expect(svg.getAttribute('width')).toBe('15');
    expect(svg.getAttribute('stroke-width')).toBe('1.75');
  });

  it('marks a page of a day, with a calendar for a plain page and the icon of its kind for the others', async () => {
    const plain = await draw({ dailyDate: '2026-03-05' });
    expect(plain.classList.contains('lucide-calendar-days')).toBe(true);
    expect(plain.classList.contains('icon-kind-daily')).toBe(true);
    expect(plain.classList.contains('icon-kind-page')).toBe(false);
    const journal = await draw({ kind: 'journal', dailyDate: '2026-03-05' });
    expect(journal.classList.contains('lucide-book-open')).toBe(true);
    expect(journal.classList.contains('icon-kind-daily')).toBe(true);
  });

  it('draws the emoji of the page, whatever the string is, when there is one', async () => {
    const emoji = await draw({ icon: '📘', kind: 'database' });
    expect(emoji.className).toBe('emoji-text');
    expect(emoji.textContent).toBe('📘');
    expect((await draw({ icon: 'Hi' })).textContent).toBe('Hi');
    expect((await draw({ icon: '' })).tagName.toLowerCase()).toBe('svg');
  });

  it('draws the icon of its kind for the document emoji of an imported page, and leaves the file alone', async () => {
    const page = await draw({ icon: '📄' });
    expect(page.tagName.toLowerCase()).toBe('svg');
    expect(page.classList.contains('lucide-file-text')).toBe(true);
    const database = await draw({ icon: '📄', kind: 'database' });
    expect(database.classList.contains('lucide-table-2')).toBe(true);
    expect((await draw({ icon: '📃' })).textContent).toBe('📃');
  });

  it('draws a lock for an encrypted page before anything else', async () => {
    const lock = await draw({ encrypted: true, icon: '📘', dailyDate: '2026-03-05' });
    expect(lock.classList.contains('lucide-lock')).toBe(true);
    expect(lock.classList.contains('icon-kind-locked')).toBe(true);
  });
});
