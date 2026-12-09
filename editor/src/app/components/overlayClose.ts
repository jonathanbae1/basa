import { useCallback, useEffect, useRef, useState } from 'react';

// What an overlay needs whose caller shows it by mounting it and hides it by unmounting it from `onClose`: Base UI never
// gets to close such an overlay, so it does not return focus either. This does both. The function it returns asks the
// caller to close once, because the unmount that follows moves focus, which Base UI would take for one more reason to
// close. Focus goes back, on unmount, to the element that had it when the overlay mounted: the button that opened it, or
// ProseMirror when it was opened from the page.
export function useOverlayClose(onClose: () => void): () => void {
  const [opener] = useState(() => document.activeElement);
  const close = useRef(onClose);
  close.current = onClose;
  const closed = useRef(false);

  useEffect(
    () => () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    },
    [opener],
  );

  return useCallback(() => {
    if (closed.current) return;
    closed.current = true;
    close.current();
  }, []);
}
