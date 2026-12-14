import { Combobox as BaseCombobox } from '@base-ui/react/combobox';
import { useMemo, useRef } from 'react';
import type { ComboboxProps } from './Combobox';
import { useOverlayClose } from './overlayClose';
import { edgePadding } from './safeArea';

const DISTANCE = 6;
const EDGE = 8;

// A panel beside its anchor with a search field over a list of items, on Base UI's Combobox with the field inside the
// panel. The selection is the caller's: Base UI shows which items are selected and moves the highlight with the arrow
// keys, while a click or Enter on an item only reports it to `onToggle`. Escape and a press outside close it.
export default function ComboboxPanel<T>(props: ComboboxProps<T>) {
  const { anchor, items } = props;
  const leave = useOverlayClose(props.onClose, anchor);
  const margin = useMemo(() => edgePadding(EDGE), []);
  const highlighted = useRef<T | undefined>(undefined);

  return (
    <BaseCombobox.Root<T, true>
      open
      multiple
      modal={false}
      items={items}
      // the caller has filtered the items, and the typed text is not a choice
      filter={null}
      value={items.filter(props.isSelected)}
      inputValue={props.query}
      itemToStringLabel={props.itemLabel}
      onValueChange={() => {}}
      onInputValueChange={(next, details) => {
        // choosing an item would clear the field; whether it is cleared is the caller's to say
        if (!details.isItemPress) props.onQuery(next);
      }}
      onItemHighlighted={(item) => {
        highlighted.current = item;
      }}
      onOpenChange={(open, details) => {
        // a press on the anchor belongs to the anchor's own click; a choice does not close the panel by itself
        if (open || details.reason === 'item-press') return;
        if (details.reason === 'outside-press' && details.event.target instanceof Node && anchor.contains(details.event.target)) {
          details.cancel();
          return;
        }
        leave();
      }}
    >
      <BaseCombobox.Portal>
        <BaseCombobox.Positioner className="combobox-layer" anchor={anchor} positionMethod="fixed" side="bottom" align="start" sideOffset={DISTANCE} collisionPadding={margin}>
          <BaseCombobox.Popup className={`popover panel-popover ${props.className}`} aria-label={props.label} initialFocus finalFocus={false}>
            <BaseCombobox.Input
              className="text-input small"
              aria-label={props.inputLabel}
              placeholder={props.placeholder}
              onKeyDown={(event) => {
                if (event.key !== 'Enter' || highlighted.current !== undefined) return;
                // with nothing highlighted Enter is the caller's, and not Base UI's, which would close the panel
                event.preventBaseUIHandler();
                event.preventDefault();
                props.onEnter?.();
              }}
            />
            <BaseCombobox.List className={props.listClassName}>
              {(item: T) => (
                <BaseCombobox.Item key={props.itemKey(item)} value={item} className={props.itemClassName} onClick={() => props.onToggle(item)}>
                  {props.renderItem(item)}
                </BaseCombobox.Item>
              )}
            </BaseCombobox.List>
            {items.length === 0 && props.empty}
            {props.after}
          </BaseCombobox.Popup>
        </BaseCombobox.Positioner>
      </BaseCombobox.Portal>
    </BaseCombobox.Root>
  );
}
