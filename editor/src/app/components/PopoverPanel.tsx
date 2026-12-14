import { Popover as BasePopover } from '@base-ui/react/popover';
import { useMemo, useRef } from 'react';
import type { PopoverProps } from './Popover';
import { useOverlayClose } from './overlayClose';
import { sides } from './placement';
import { edgePadding } from './safeArea';

// the panel keeps this far from its anchor and from the edges of the window
const DISTANCE = 6;
const EDGE = 8;

// what takes focus when a panel opens: the element the content marks, else its first button or field
const focusTarget = (panel: HTMLElement): HTMLElement | null =>
  panel.querySelector<HTMLElement>('[data-autofocus]') ?? panel.querySelector<HTMLElement>('button, input');

// The caller shows the panel by mounting it and hides it by unmounting it from `onClose`, so Base UI does not return focus
// itself; useOverlayClose gives it back to the element that had it when the panel opened (the button, or ProseMirror).
export default function PopoverPanel(props: PopoverProps) {
  const { anchor } = props;
  const leave = useOverlayClose(props.onClose, anchor);
  const panel = useRef<HTMLDivElement>(null);
  const margin = useMemo(() => edgePadding(EDGE), []);
  const reference = useMemo(() => (anchor instanceof HTMLElement ? anchor : { getBoundingClientRect: () => anchor }), [anchor]);
  const { side, align } = sides(props.placement ?? 'bottom-start');

  return (
    <BasePopover.Root
      open
      modal={false}
      onOpenChange={(open, details) => {
        if (open) return;
        // a press on the anchor belongs to the anchor's own click, which decides whether the panel stays
        if (details.reason === 'outside-press' && anchor instanceof HTMLElement && details.event.target instanceof Node && anchor.contains(details.event.target)) {
          details.cancel();
          return;
        }
        leave();
      }}
    >
      <BasePopover.Portal container={props.container}>
        <BasePopover.Positioner className="popover-layer" anchor={reference} positionMethod="fixed" side={side} align={align} sideOffset={DISTANCE} collisionPadding={margin}>
          <BasePopover.Popup
            ref={panel}
            aria-label={props.label}
            className={['popover', 'panel-popover', props.className].filter(Boolean).join(' ')}
            initialFocus={() => (panel.current ? focusTarget(panel.current) : true)}
            finalFocus={false}
          >
            {props.children}
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  );
}
