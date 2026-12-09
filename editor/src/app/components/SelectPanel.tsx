import { Select as BaseSelect } from '@base-ui/react/select';
import { Check, ChevronsUpDown } from 'lucide-react';
import { useMemo } from 'react';
import type { SelectProps } from './Select';
import { edgePadding } from './safeArea';

const EDGE = 8;

// A button that shows the chosen option and opens the list of all of them, with the chosen one over the button as in a
// macOS pop-up menu (where there is room for that; a touch opens the list below the button). Typing a few letters jumps to
// the option that starts with them. The list is not modal, so a press on the panel that holds the button, which closes
// its own popover only when the press lands outside that, still lands on it.
export default function SelectPanel<T extends string>(props: SelectProps<T>) {
  const { label, value, options } = props;
  const margin = useMemo(() => edgePadding(EDGE), []);
  return (
    <BaseSelect.Root<T>
      value={value}
      disabled={props.disabled}
      modal={false}
      onValueChange={(next) => {
        if (next !== null) props.onChange(next);
      }}
    >
      <BaseSelect.Trigger className="select-button" aria-label={label}>
        <BaseSelect.Value>
          {(chosen: T | null) =>
            chosen === null ? (
              <span className="select-placeholder">{props.placeholder}</span>
            ) : (
              <span>{options.find((option) => option.value === chosen)?.label ?? chosen}</span>
            )
          }
        </BaseSelect.Value>
        <ChevronsUpDown size={14} strokeWidth={2} />
      </BaseSelect.Trigger>
      <BaseSelect.Portal>
        <BaseSelect.Positioner className="select-layer" positionMethod="fixed" align="start" sideOffset={4} collisionPadding={margin}>
          <BaseSelect.Popup className="select-popover popover" aria-label={label}>
            <BaseSelect.List className="select-options">
              {options.map((option) => (
                <BaseSelect.Item key={option.value} value={option.value} label={option.label} className="select-option">
                  <span className="select-option-text">
                    <BaseSelect.ItemText>{option.label}</BaseSelect.ItemText>
                    {option.detail ? <span className="select-option-detail">{option.detail}</span> : null}
                  </span>
                  <BaseSelect.ItemIndicator>
                    <Check size={14} strokeWidth={2} />
                  </BaseSelect.ItemIndicator>
                </BaseSelect.Item>
              ))}
            </BaseSelect.List>
          </BaseSelect.Popup>
        </BaseSelect.Positioner>
      </BaseSelect.Portal>
    </BaseSelect.Root>
  );
}
