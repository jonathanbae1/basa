// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';

// one fake observer for the module's single shared one; `fire` reports elements as near the viewport
class FakeObserver {
  static last: FakeObserver | undefined;
  observed = new Set<Element>();
  constructor(private readonly callback: IntersectionObserverCallback) {
    FakeObserver.last = this;
  }
  observe(element: Element) { this.observed.add(element); }
  unobserve(element: Element) { this.observed.delete(element); }
  disconnect() { this.observed.clear(); }
  fire(element: Element) {
    this.callback([{ target: element, isIntersecting: true } as unknown as IntersectionObserverEntry],
      this as unknown as IntersectionObserver);
  }
}

// each test imports the module afresh (after `vi.resetModules`), since its observer and per-task count are module state
describe('drawNearViewport', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it('draws the first blocks of a page at once and the rest when they come near the viewport', async () => {
    vi.stubGlobal('IntersectionObserver', FakeObserver);
    const { drawNearViewport, DRAW_AT_ONCE } = await import('./nearViewport');
    const drawn: number[] = [];
    const elements = Array.from({ length: DRAW_AT_ONCE + 2 }, () => document.createElement('div'));
    elements.forEach((element, index) => drawNearViewport(element, () => drawn.push(index)));
    expect(drawn).toEqual(Array.from({ length: DRAW_AT_ONCE }, (_, index) => index));

    FakeObserver.last!.fire(elements[DRAW_AT_ONCE + 1]!);
    expect(drawn.at(-1)).toBe(DRAW_AT_ONCE + 1);
    expect(drawn).not.toContain(DRAW_AT_ONCE);

    // the next page load (a later task) draws at once again
    await Promise.resolve();
    drawNearViewport(document.createElement('div'), () => drawn.push(99));
    expect(drawn.at(-1)).toBe(99);
  });

  it('never draws a block that was removed before it came near', async () => {
    vi.stubGlobal('IntersectionObserver', FakeObserver);
    const { drawNearViewport, DRAW_AT_ONCE } = await import('./nearViewport');
    for (let i = 0; i < DRAW_AT_ONCE; i++) drawNearViewport(document.createElement('div'), () => {});
    const late = document.createElement('div');
    let drew = false;
    const cancel = drawNearViewport(late, () => { drew = true; });
    cancel();
    FakeObserver.last!.fire(late);
    expect(drew).toBe(false);
  });
});
