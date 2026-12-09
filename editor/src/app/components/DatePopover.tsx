import { lazyOverlay } from './lazyOverlay';

export interface DatePopoverProps {
  label: string;
  anchor: HTMLElement;
  // the day the property holds, as YYYY-MM-DD; anything else, the empty text included, means none is chosen
  value: string;
  // a day was chosen; the popover closes after it
  onPick: (day: string) => void;
  // when given, the popover offers a Clear that calls it and closes
  onClear?: () => void;
  onClose: () => void;
}

// A month calendar in a popover beside its anchor, on the same Base UI panel as Popover (in a chunk of its own, see
// lazyOverlay): a click or Enter on a day picks it, Today picks today, Clear empties the value, and Escape or a press
// outside closes it without a change.
export const DatePopover = lazyOverlay<DatePopoverProps>(() => import('./DatePopoverPanel'));
