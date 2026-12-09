import type React from 'react';

export const DRAG_THRESHOLD = 4;
export const EDGE_SCROLL = 24;
export const MAX_SCROLL_STEP = 16;

export interface PointerDrag {
  // the pointer travelled past the threshold, so this is a drag and no longer a click
  start?: () => void;
  move: (x: number, y: number) => void;
  // `committed` is false when the drag was cancelled
  end: (committed: boolean) => void;
}

// a drag along one axis with pointer capture, as the column resizer does it. under the threshold it stays a
// click; escape and a cancelled pointer end it without a drop
export function trackDrag(event: React.PointerEvent<HTMLElement>, axis: 'x' | 'y', drag: PointerDrag): void {
  if (event.button !== 0) return;
  const target = event.currentTarget;
  const { pointerId } = event;
  const origin = axis === 'x' ? event.clientX : event.clientY;
  let started = false;
  let cancelled = false;
  let ended = false;
  let finished = false;
  target.setPointerCapture(pointerId);
  const end = (committed: boolean) => {
    if (!started || ended) return;
    ended = true;
    drag.end(committed);
  };
  const move = (moved: PointerEvent) => {
    if (cancelled || moved.pointerId !== pointerId) return;
    if (!started) {
      if (Math.abs((axis === 'x' ? moved.clientX : moved.clientY) - origin) < DRAG_THRESHOLD) return;
      started = true;
      drag.start?.();
    }
    drag.move(moved.clientX, moved.clientY);
  };
  const key = (pressed: KeyboardEvent) => {
    if (pressed.key !== 'Escape' || !started) return;
    pressed.preventDefault();
    pressed.stopPropagation();
    cancelled = true;
    end(false);
  };
  // the click that follows the pointer going up after a drag must not also open what the header opens
  const swallow = (click: Event) => {
    click.preventDefault();
    click.stopPropagation();
  };
  const finish = (drop: boolean) => {
    if (finished) return;
    finished = true;
    target.removeEventListener('pointermove', move);
    target.removeEventListener('pointerup', up);
    target.removeEventListener('pointercancel', cancel);
    target.removeEventListener('lostpointercapture', cancel);
    document.removeEventListener('keydown', key, true);
    if (target.hasPointerCapture(pointerId)) target.releasePointerCapture(pointerId);
    if (!started) return;
    target.addEventListener('click', swallow, { capture: true, once: true });
    setTimeout(() => target.removeEventListener('click', swallow, true), 0);
    end(drop && !cancelled);
  };
  const up = () => finish(true);
  const cancel = () => finish(false);
  target.addEventListener('pointermove', move);
  target.addEventListener('pointerup', up);
  target.addEventListener('pointercancel', cancel);
  target.addEventListener('lostpointercapture', cancel);
  document.addEventListener('keydown', key, true);
}

// where a pointer coordinate falls among a row of siblings, as a gap index and the neighbour it is beside.
// `items` are the siblings in order, `at` the pointer position along the axis, `midpoint` each sibling's centre
export function dropGap(
  items: readonly HTMLElement[],
  at: number,
  axis: 'x' | 'y',
): { gap: number; beside: HTMLElement | undefined; side: 'before' | 'after' } {
  const found = items.findIndex((item) => {
    const box = item.getBoundingClientRect();
    return axis === 'x' ? at < box.left + box.width / 2 : at < box.top + box.height / 2;
  });
  const gap = found < 0 ? items.length : found;
  return { gap, beside: items[gap] ?? items[gap - 1], side: gap < items.length ? 'before' : 'after' };
}
