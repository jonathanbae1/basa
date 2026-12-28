import { Extension } from '@tiptap/core';
import { Plugin, Selection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';

/** Puts the caret on an empty last line, adding the line when the page does not end with one. */
export function typeAtEnd(view: EditorView): void {
  const { tr, doc, schema } = view.state;
  const last = doc.lastChild;
  const paragraph = schema.nodes.paragraph!;
  if (last?.type !== paragraph || last.content.size) tr.insert(doc.content.size, paragraph.create());
  view.dispatch(tr.setSelection(Selection.atEnd(tr.doc)));
  view.focus();
}

const blankAreaClick = new Plugin({
  props: {
    handleDOMEvents: {
      mousedown(view, event) {
        if (event.button !== 0 || !view.editable || event.target !== view.dom) return false;
        const doc = view.state.doc;
        const last = doc.lastChild;
        if (!last) return false;
        const element = view.nodeDOM(doc.content.size - last.nodeSize);
        if (!(element instanceof Element) || event.clientY <= element.getBoundingClientRect().bottom) return false;

        event.preventDefault();
        typeAtEnd(view);
        return true;
      },
    },
  },
});

export const ClickBelow = Extension.create({
  name: 'clickBelow',
  addProseMirrorPlugins: () => [blankAreaClick],
});
