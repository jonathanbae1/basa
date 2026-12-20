import type { SideObject } from '@floating-ui/dom';
import { chromeInsets } from '../../bridge/chrome';

// What floating menus keep clear of at the window's edges: `base` on every side, and at the top also what the shell's
// bars cover. On the iPhone the page runs under the navigation bar, and the web view reports that bar's height as the
// top safe-area inset; elsewhere the inset is 0. A host that sends `chrome` measures both edges itself (safe areas
// included), and those insets replace the probe.
// Without it, a menu that opened above the line went under the bar.
let probe: HTMLElement | null = null;

export function edgePadding(base: number): SideObject {
  const chrome = chromeInsets();
  if (chrome) return { top: base + chrome.top, right: base, bottom: base + chrome.bottom, left: base };
  if (!probe) {
    probe = document.createElement('div');
    probe.style.cssText = 'position: fixed; visibility: hidden; pointer-events: none; padding-top: env(safe-area-inset-top, 0px)';
    probe.setAttribute('aria-hidden', 'true');
    document.body.append(probe);
  }
  const top = parseFloat(getComputedStyle(probe).paddingTop) || 0;
  return { top: base + top, right: base, bottom: base, left: base };
}
