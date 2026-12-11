// Mouse selections should settle before the formatting menu is shown; touch and keyboard keep their own behavior.
export function selectionToolbarDelay(dom: HTMLElement, hide: () => void, show: () => void) {
  let blocked = false;
  let dragging = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const cancel = () => { clearTimeout(timer); timer = undefined; };
  const down = (event: PointerEvent) => {
    if (event.pointerType !== 'mouse' || event.button !== 0) return;
    cancel();
    blocked = dragging = true;
    hide();
  };
  const up = (event: PointerEvent) => {
    if (!dragging || event.pointerType !== 'mouse') return;
    dragging = false;
    timer = setTimeout(() => { blocked = false; timer = undefined; show(); }, 100);
  };
  const abort = () => { if (!dragging) return; dragging = false; blocked = false; cancel(); };
  const key = () => { if (!dragging && timer !== undefined) { cancel(); blocked = false; } };
  dom.addEventListener('pointerdown', down);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', abort);
  dom.addEventListener('keydown', key);
  return {
    isBlocked: () => blocked,
    destroy: () => {
      cancel();
      dom.removeEventListener('pointerdown', down);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', abort);
      dom.removeEventListener('keydown', key);
    },
  };
}
