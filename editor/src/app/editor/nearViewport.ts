// Draw formulas near the viewport so opening a long page does not wait for formulas below the fold.
// The first formulas draw immediately, so their source is not shown before rendering.

/** How far outside the viewport a block starts to draw, so a scroll rarely reaches one that has not. */
const MARGIN = '800px 0px';
/** How many formulas of one page load draw at once, before the rest wait for the viewport. */
export const DRAW_AT_ONCE = 12;

let observer: IntersectionObserver | undefined;
const waiting = new Map<Element, () => void>();
let drawnInTask = 0;
let resetQueued = false;

function watch(): IntersectionObserver {
  observer ??= new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const draw = waiting.get(entry.target);
      waiting.delete(entry.target);
      observer?.unobserve(entry.target);
      draw?.();
    }
  }, { rootMargin: MARGIN });
  return observer;
}

/**
 * Runs `draw` now while the page being built has drawn fewer than `DRAW_AT_ONCE` (a page's node views are all made in
 * one task), otherwise once `element` comes near the viewport. Returns what cancels a draw that has not run.
 */
export function drawNearViewport(element: Element, draw: () => void): () => void {
  if (!resetQueued) {
    resetQueued = true;
    queueMicrotask(() => { drawnInTask = 0; resetQueued = false; });
  }
  if (drawnInTask < DRAW_AT_ONCE || typeof IntersectionObserver === 'undefined') {
    drawnInTask++;
    draw();
    return () => {};
  }
  waiting.set(element, draw);
  watch().observe(element);
  return () => {
    waiting.delete(element);
    observer?.unobserve(element);
  };
}
