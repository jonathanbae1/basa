import type { Editor } from '@tiptap/core';
import { lazyOverlay } from '../components/lazyOverlay';

export interface DuePickerProps {
  editor: Editor;
  // a position inside the first paragraph of the to-do; the picker follows it as the page changes
  pos: number;
  anchor: DOMRect;
  onClose: () => void;
}

// The picker of a to-do's due date and reminder, in a popover beside its chip, in a chunk of its own (see lazyOverlay):
// shortcuts, a month calendar, then the time of the reminder and Clear. A day or a time is written to the line at once and
// the popover stays open; Escape or a press outside closes it.
export const DuePicker = lazyOverlay<DuePickerProps>(() => import('./DuePickerPanel'));
