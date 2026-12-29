// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PageMeta } from '../../core/model';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { applyMirror } from '../../host/mirror';
import { act, byLabel, byText, cleanup, click, createElement, mountDatabase, render } from './database/testkit';
import { CoverBanner, CoverPicker } from './Cover';

afterEach(cleanup);

const host = { pickFiles: vi.fn(), settlePickedFiles: vi.fn(), storeFiles: vi.fn(), fileUrl: vi.fn(), toast: vi.fn() };
const original = getHost();
const onClose = vi.fn();
let mounted: ReturnType<typeof mountDatabase>;

beforeEach(() => {
  for (const method of Object.values(host)) method.mockReset();
  onClose.mockReset();
  applyMirror([]);
  mounted = mountDatabase({ properties: [], views: [] }, [], []);
  setHost({ ...(getHost() as object), ...host } as unknown as EditorHost);
});
afterEach(() => setHost(original));

const page = (cover: string | null): PageMeta => ({ id: 'db', title: 'Jobs', cover }) as PageMeta;
const commands = () => mounted.execute.mock.calls.flatMap((call) => call[0]);
const lastCover = () => commands().filter((command) => command.type === 'page.setCover').at(-1);

async function picker(cover: string | null) {
  const container = await render(createElement('button', null, 'anchor'));
  await render(createElement(CoverPicker, { page: page(cover), anchor: container.querySelector('button')!, onClose }));
  return document.querySelector<HTMLElement>('.cover-picker')!;
}

describe('CoverBanner', () => {
  it('draws nothing for no cover or an empty one', async () => {
    expect((await render(createElement(CoverBanner, { page: page(null), editable: true }))).firstElementChild).toBeNull();
    expect((await render(createElement(CoverBanner, { page: page(''), editable: true }))).firstElementChild).toBeNull();
  });

  it('draws a gradient as its class, and an image as the url the host gives', async () => {
    const gradient = (await render(createElement(CoverBanner, { page: page('gradient-4'), editable: false }))).firstElementChild as HTMLElement;
    expect(gradient.className).toBe('page-cover cover-gradient-4');
    expect(gradient.querySelector('.page-cover-actions')).toBeNull();
    host.fileUrl.mockReturnValue('basa://files/Pictures/a.png');
    const image = (await render(createElement(CoverBanner, { page: page('Pictures/a b.png'), editable: false }))).firstElementChild as HTMLElement;
    expect(image.className).toBe('page-cover cover-image');
    expect(image.getAttribute('style')).toContain('url("basa://files/Pictures/a.png")');
    expect(host.fileUrl).toHaveBeenCalledWith('Pictures/a b.png');
    const blank = (await render(createElement(CoverBanner, { page: page('   '), editable: false }))).firstElementChild as HTMLElement;
    expect(blank.className).toBe('page-cover cover-image');
    expect(blank.getAttribute('style')).toBeNull();
  });

  it('opens the picker on a cover tap without removing the picture', async () => {
    await render(createElement(CoverBanner, { page: page('gradient-1'), editable: true }));
    await click(byLabel('Choose cover'));
    expect(document.querySelector('.cover-picker')).not.toBeNull();
    expect(lastCover()).toBeUndefined();
    await click(document.querySelector<HTMLElement>('.cover-picker .popover-actions button:last-child')!);
    expect(lastCover()).toMatchObject({ type: 'page.setCover', id: 'db', cover: null });
  });

  it('offers Change and Remove to an editable page', async () => {
    const banner = (await render(createElement(CoverBanner, { page: page('gradient-1'), editable: true }))).firstElementChild as HTMLElement;
    expect([...banner.querySelectorAll('.page-cover-actions .button.small')].map((button) => button.textContent)).toEqual(['Change', 'Remove']);
    await click(byText('button', 'Change'));
    expect(document.querySelector('.cover-picker')).not.toBeNull();
    await click(banner.querySelectorAll<HTMLElement>('.page-cover-actions button')[1]!);
    expect(lastCover()).toMatchObject({ type: 'page.setCover', id: 'db', cover: null });
  });
});

describe('CoverPicker', () => {
  it('lists twelve gradients with the one in use marked, and Remove only when there is a cover', async () => {
    const withCover = await picker('gradient-3');
    const choices = [...withCover.querySelectorAll('.cover-choice')];
    expect(choices.map((choice) => choice.getAttribute('aria-label'))).toEqual(Array.from({ length: 12 }, (_, i) => `Gradient ${i + 1}`));
    expect(choices.filter((choice) => choice.classList.contains('is-active')).map((choice) => choice.className)).toEqual(['cover-choice cover-gradient-3 is-active']);
    expect([...withCover.querySelectorAll('.popover-actions button')].map((button) => button.textContent)).toEqual(['Use an image', 'Remove']);
    expect(document.activeElement).toBe(choices[0]);
    cleanup();
    const without = await picker(null);
    expect([...without.querySelectorAll('.popover-actions button')].map((button) => button.textContent)).toEqual(['Use an image']);
  });

  it('sets a gradient and closes, and Remove clears the cover and closes', async () => {
    await picker('gradient-3');
    await click(byLabel('Gradient 7'));
    expect(lastCover()).toMatchObject({ cover: 'gradient-7' });
    expect(onClose).toHaveBeenCalledTimes(1);
    await click(byText('button', 'Remove'));
    expect(lastCover()).toMatchObject({ cover: null });
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('sends the first picked file to the host as it is and uses the path it stores', async () => {
    const file = Object.defineProperty(new File([], 'big.bin'), 'size', { value: 200 * 1024 * 1024 });
    host.pickFiles.mockResolvedValue([file, new File([], 'second')]);
    host.storeFiles.mockResolvedValue({ ok: true, value: [{ id: 'Pictures/big.bin', name: 'big.bin', type: '', size: 1, createdAt: 0 }] });
    await picker(null);
    await click(byText('button', 'Use an image'));
    await act(async () => {});
    expect(host.pickFiles).toHaveBeenCalledWith('image/*', false);
    expect(host.storeFiles).toHaveBeenCalledWith([file]);
    expect(lastCover()).toMatchObject({ cover: 'Pictures/big.bin' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('stays open when no file is chosen, and tells the error when the host refuses the file', async () => {
    host.pickFiles.mockResolvedValueOnce([]);
    await picker(null);
    await click(byText('button', 'Use an image'));
    await act(async () => {});
    expect(host.storeFiles).not.toHaveBeenCalled();
    host.pickFiles.mockResolvedValueOnce([new File([], 'a.png')]);
    host.storeFiles.mockResolvedValueOnce({ ok: false, error: 'disk full' });
    await click(byText('button', 'Use an image'));
    await act(async () => {});
    expect(host.toast).toHaveBeenCalledWith('disk full', { tone: 'error' });
    expect(commands()).toEqual([]);
    expect(onClose).not.toHaveBeenCalled();
  });
});
