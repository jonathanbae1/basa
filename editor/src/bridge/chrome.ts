// The iPhone shell's chrome over the page (spec/BRIDGE.md, `chrome`, `scroll` and `scrollToTop`). The page runs under
// the shell's glass: the web view is full bleed, the host measures how much of its top and bottom the shell covers
// (safe areas included) and sends it, and the page keeps its content clear of that at rest while it flows under the
// glass when it scrolls. Nothing here runs until the host sends `chrome`, so the desktop apps are untouched.
import { cancelViewFollow } from './viewState';

export interface ChromeInsets { top: number; bottom: number }
export interface ScrollReport { type: 'scroll'; pageId: string; top: number }

let current: ChromeInsets | null = null;
const listeners = new Set<(insets: ChromeInsets | null) => void>();

// what the shell covers at the top and bottom of the web view, in CSS pixels; null while no host sent `chrome`
export function chromeInsets(): ChromeInsets | null {
  return current;
}

export function subscribeChrome(listener: (insets: ChromeInsets | null) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

// `insets` null takes the chrome away again (tests; a host that stops using it)
export function setChromeInsets(insets: ChromeInsets | null, root: HTMLElement = document.documentElement): boolean {
  if (current?.top === insets?.top && current?.bottom === insets?.bottom) return false;
  current = insets;
  if (insets) {
    root.style.setProperty('--chrome-top', `${insets.top}px`);
    root.style.setProperty('--chrome-bottom', `${insets.bottom}px`);
    root.dataset.chrome = '';
  } else {
    root.style.removeProperty('--chrome-top');
    root.style.removeProperty('--chrome-bottom');
    delete root.dataset.chrome;
  }
  for (const listener of [...listeners]) listener(insets);
  return true;
}

function inset(value: unknown, name: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) throw new Error(`chrome ${name} is a number of pixels, 0 or more`);
  return value;
}

export function parseInsets(message: Record<string, unknown>): ChromeInsets {
  return { top: inset(message.top, 'top'), bottom: inset(message.bottom, 'bottom') };
}

function reducedMotion(): boolean {
  return document.documentElement.hasAttribute('data-reduced-motion') || matchMedia('(prefers-reduced-motion: reduce)').matches;
}

// Reports how far the page is scrolled and returns it to the top. One report a frame at most, and only when the
// whole-pixel offset changed, so a fling is a handful of small messages a frame and a page at rest sends none. The
// reports carry the page they were taken on: the reporter is detached while another page loads, so a scroll of the
// page being left never reaches the host as that of the next one.
export class PageChrome {
  private scroller: HTMLElement | null = null;
  private pageId: string | null = null;
  private frame = 0;
  private last = -1;
  private readonly onScroll = () => this.schedule();

  constructor(private readonly post: (report: ScrollReport) => void) {}

  set(message: Record<string, unknown>): boolean {
    const changed = setChromeInsets(parseInsets(message));
    // the first `chrome` of a page that is already shown: report where it is
    if (changed && this.scroller) this.reset();
    return true;
  }

  // `scroller` shows the page `pageId`; the host hears of its offset from the next frame on
  attach(scroller: HTMLElement | null, pageId: string | null): void {
    if (scroller === this.scroller && pageId === this.pageId) return;
    this.detach();
    if (!scroller || pageId === null) return;
    this.scroller = scroller;
    this.pageId = pageId;
    scroller.addEventListener('scroll', this.onScroll, { passive: true });
    this.reset();
  }

  detach(): void {
    this.scroller?.removeEventListener('scroll', this.onScroll);
    if (this.frame) cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.scroller = null;
    this.pageId = null;
    this.last = -1;
  }

  // Scrolls the page of `pageId` back to its top. false when there was nothing to do: another page, a page already at
  // its top, or a block lifted by touch, whose drag the scroll would pull out from under the finger. The selection and
  // the keyboard stay as they are.
  scrollToTop(pageId: unknown): boolean {
    const scroller = this.scroller;
    if (!scroller?.isConnected || pageId !== this.pageId || scroller.scrollTop <= 0) return false;
    if (document.querySelector('.block-ghost')) return false;
    cancelViewFollow();
    scroller.scrollTo({ top: 0, behavior: reducedMotion() ? 'auto' : 'smooth' });
    return true;
  }

  private reset(): void {
    this.last = -1;
    this.schedule();
  }

  private schedule(): void {
    if (this.frame || !current) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      const { scroller, pageId } = this;
      if (!scroller || pageId === null || !current) return;
      // the overscroll above the top is no offset
      const top = Math.max(0, Math.round(scroller.scrollTop));
      if (top === this.last) return;
      this.last = top;
      this.post({ type: 'scroll', pageId, top });
    });
  }
}
