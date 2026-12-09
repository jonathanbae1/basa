// @vitest-environment happy-dom
// in its own file: the chips share one ResizeObserver, created by the first chip a file renders, and this file's is a stub
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { UrlChip } from './PropertyValue';
import { act, cleanup, createElement, render } from './testkit';

afterEach(cleanup);

describe('a link chip in a card of a given width', () => {
  let measure: () => void = () => {};
  const widths = { bound: 0 };
  beforeEach(() => {
    vi.stubGlobal('ResizeObserver', class { constructor(callback: ResizeObserverCallback) { measure = () => callback([{ target: document.querySelector('li')! } as unknown as ResizeObserverEntry], this as unknown as ResizeObserver); } observe() {} unobserve() {} });
    // happy-dom has no layout: the widths are those of a chip with a 90 wide domain and a 20 character, 120 wide last part
    const size = (element: Element, bound: number) => element.matches('li') ? bound : element.matches('.url-chip') ? 100 : element.matches('.url-chip-text') ? 74 : 0;
    // the first 13 characters of the last part (12 and the ellipsis) are 78 wide
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ font: '', measureText: () => ({ width: 78 }) } as unknown as CanvasRenderingContext2D);
    vi.spyOn(window, 'getComputedStyle').mockReturnValue({ paddingLeft: '0px', paddingRight: '0px' } as CSSStyleDeclaration);
    vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(function (this: HTMLElement) { return size(this, widths.bound); });
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockImplementation(function (this: HTMLElement) { return this.matches('.url-chip-lead') ? 90 : this.matches('.url-chip-tail') ? 120 : 0; });
  });
  afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

  async function chip(width: number) {
    widths.bound = width;
    await render(createElement('ul', null, createElement('li', null, createElement(UrlChip, { url: 'https://github.com/example/basa/blob/main/GUIDE.md#3-setup' }))));
    await act(async () => { measure(); });
    return document.querySelector<HTMLElement>('.url-chip-lead')!;
  }

  it('shows it when the domain and twelve characters of the last part fit', async () => {
    // room = width - 26 of chrome; the domain 90 and 12 characters and the ellipsis (78) need 168
    expect((await chip(194)).classList.contains('is-off')).toBe(false);
  });

  it('leaves it out, whole, one pixel short of that, and keeps the address in the tooltip', async () => {
    const lead = await chip(193);
    expect(lead.classList.contains('is-off')).toBe(true);
    expect(lead.getAttribute('aria-hidden')).toBe('true');
    expect(document.querySelector<HTMLElement>('.url-chip')!.title).toContain('github.com/example');
  });
});
