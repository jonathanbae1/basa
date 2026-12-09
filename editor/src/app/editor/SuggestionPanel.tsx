import { Popover as BasePopover } from '@base-ui/react/popover';
import { useMemo } from 'react';
import { edgePadding } from '../components/safeArea';
import { SuggestionMenu } from './SuggestionMenu';
import type { SuggestionPanelProps } from './SuggestionMenu';

// the list keeps this far from the caret and from the edges of the window
const DISTANCE = 6;
const EDGE = 8;

// The list of a suggestion (the slash menu, the emoji, page and date suggestions) in a Base UI Popover beside the caret.
// Focus never goes in: the caret stays in ProseMirror and the editor's own key handling (see renderSuggestion) moves the
// highlight and chooses, so the popover neither takes focus as it opens nor gives it back, and it is shown for as long as
// the suggestion is active: Base UI is not allowed to close it (Escape and a press outside are the suggestion's own).
export default function SuggestionPanel({ rect, handle, ...props }: SuggestionPanelProps) {
  const margin = useMemo(() => edgePadding(EDGE), []);
  // without a caret rectangle the list sits at the top left corner, where it used to be drawn
  const reference = useMemo(() => ({ getBoundingClientRect: () => rect ?? new DOMRect() }), [rect]);

  return (
    <BasePopover.Root open modal={false} onOpenChange={(_open, details) => details.cancel()}>
      <BasePopover.Portal>
        <BasePopover.Positioner
          className="suggestion-layer"
          anchor={reference}
          positionMethod="fixed"
          side="bottom"
          align="start"
          sideOffset={DISTANCE}
          collisionPadding={margin}
          // below the caret, above it when there is no room, and shifted along the line to stay inside the window
          collisionAvoidance={{ side: 'flip', align: 'shift', fallbackAxisSide: 'none' }}
        >
          <BasePopover.Popup role="presentation" className="suggestion-popup" initialFocus={false} finalFocus={false}>
            <SuggestionMenu ref={handle} {...props} />
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  );
}
