import { ChevronsUpDown } from 'lucide-react';
import type { ReactElement } from 'react';
import { lazyOverlay } from './lazyOverlay';

export interface SelectOption<T extends string> {
  value: T;
  label: string;
  detail?: string;
}

export interface SelectProps<T extends string> {
  label: string;
  value: T | null;
  options: Array<SelectOption<T>>;
  onChange: (value: T) => void;
  placeholder?: string;
  disabled?: boolean;
}

// the button is drawn at once, as the list it opens comes from a chunk of its own (see lazyOverlay)
export const Select = lazyOverlay<SelectProps<string>>(() => import('./SelectPanel') as never, (props) => (
  <button type="button" aria-label={props.label} aria-haspopup="listbox" aria-expanded="false" className="select-button" disabled={props.disabled}>
    {props.value === null ? <span className="select-placeholder">{props.placeholder}</span> : <span>{props.options.find((option) => option.value === props.value)?.label ?? props.value}</span>}
    <ChevronsUpDown size={14} strokeWidth={2} />
  </button>
)) as unknown as <T extends string>(props: SelectProps<T>) => ReactElement;
