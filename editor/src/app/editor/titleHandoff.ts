import { Extension } from '@tiptap/core';

// Backspace at the start of a first plain line, or the up arrow at the start of the body, moves the caret up into
// the page title, the way Return in the title came down. No text moves with it: the title is saved by a
// rename and the body by a page write, so joining the line onto the title could lose it when one of the two is
// refused.
export function titleHandoff(onExitTop: () => void): Extension {
  return Extension.create({
    name: 'titleHandoff',
    addKeyboardShortcuts() {
      return {
        Backspace: ({ editor }) => {
          const { selection, doc } = editor.state;
          if (!selection.empty || selection.from !== 1 || doc.firstChild?.type.name !== 'paragraph') return false;
          onExitTop();
          return true;
        },
        ArrowUp: ({ editor }) => {
          const { selection } = editor.state;
          if (!selection.empty || selection.from > 1) return false;
          onExitTop();
          return true;
        },
      };
    },
  });
}
