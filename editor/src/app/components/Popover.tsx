import type { Placement } from '@floating-ui/dom';
import type { ReactNode } from 'react';
import { lazyOverlay } from './lazyOverlay';

export interface PopoverProps {
  label: string;
  children: ReactNode;
  anchor: HTMLElement | DOMRect;
  placement?: Placement;
  onClose: () => void;
  className?: string;
  // where the panel is drawn; the body of the page unless the caller owns a node of its own that it removes with the panel
  container?: HTMLElement;
}

// A floating panel in the body of the page, beside its anchor, on Base UI's Popover (in a chunk of its own, see lazyOverlay).
// Escape and a press outside of it ask the caller to close it; the caller decides what closing means.
export const Popover = lazyOverlay<PopoverProps>(() => import('./PopoverPanel'));
