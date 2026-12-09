import type { ReactElement, ReactNode } from 'react';
import { lazyOverlay } from './lazyOverlay';

export interface ComboboxProps<T> {
  anchor: HTMLElement;
  // names the panel, and the field in it
  label: string;
  inputLabel: string;
  placeholder: string;
  query: string;
  onQuery: (query: string) => void;
  // what matches the query; the caller filters, since what counts as a match is the caller's
  items: T[];
  itemKey: (item: T) => string;
  itemLabel: (item: T) => string;
  isSelected: (item: T) => boolean;
  // a click, or Enter on the highlighted item; the caller decides what choosing it means, and whether the panel closes
  onToggle: (item: T) => void;
  renderItem: (item: T) => ReactNode;
  // Enter in the field when no item is highlighted
  onEnter?: () => void;
  empty?: ReactNode;
  // plain rows under the list, such as the one that creates what was typed
  after?: ReactNode;
  className: string;
  listClassName: string;
  itemClassName: string;
  onClose: () => void;
}

// the panel is the Base UI Combobox, in a chunk of its own (see lazyOverlay)
export const Combobox = lazyOverlay<ComboboxProps<unknown>>(() => import('./ComboboxPanel') as never) as unknown as <T>(props: ComboboxProps<T>) => ReactElement;
