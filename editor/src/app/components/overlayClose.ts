import { useCallback, useEffect, useRef, useState } from 'react';

// WebKit can leave a contenteditable focused when a button is clicked. Focusing
// that stale caret on dismissal scrolls to it, even with preventScroll. Buttons
// in independent controls (including non-editable embeds) own their overlays.
// Inline editor actions like a date mention still belong to the text selection.
export function useOverlayClose(onClose: () => void, anchor: HTMLElement | DOMRect): () => void {
  const trigger = anchor instanceof HTMLButtonElement &&
    anchor.parentElement?.closest('[contenteditable]')?.getAttribute('contenteditable') !== 'true' ? anchor : null;
  const [opener] = useState(() => trigger ?? document.activeElement);
  const close = useRef(onClose);
  close.current = onClose;
  const closed = useRef(false);

  useEffect(() => {
    // Let the trigger's click toggle the overlay once. Otherwise the preceding
    // mousedown can blur and close it first, then click opens it again.
    const holdFocus = (event: MouseEvent) => { if (event.button === 0) event.preventDefault(); };
    trigger?.addEventListener('mousedown', holdFocus);
    return () => {
      trigger?.removeEventListener('mousedown', holdFocus);
      if (!(opener instanceof HTMLElement) || !opener.isConnected) return;
      const active = opener.ownerDocument.activeElement;
      if (!active || active === opener.ownerDocument.body) opener.focus({ preventScroll: true });
    };
  }, [opener, trigger]);

  return useCallback(() => {
    if (closed.current) return;
    closed.current = true;
    close.current();
  }, []);
}
