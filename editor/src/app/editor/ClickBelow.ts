import { Extension } from '@tiptap/core';
import { Plugin, Selection } from '@tiptap/pm/state';

const blankAreaClick = new Plugin({
  props: {
    handleDOMEvents: {
      mousedown(view, event) {
        if (event.button !== 0 || !view.editable || event.target !== view.dom) return false;
        const doc = view.state.doc;
        const last = doc.lastChild;
        if (!last) return false;
        const end = doc.content.size;
        const element = view.nodeDOM(end - last.nodeSize);
        if (!(element instanceof Element) || event.clientY <= element.getBoundingClientRect().bottom) return false;

        const paragraph = doc.type.schema.nodes.paragraph!;
        const tr = view.state.tr;
        if (last.type !== paragraph || last.content.size) tr.insert(end, paragraph.create());
        event.preventDefault();
        view.dispatch(tr.setSelection(Selection.atEnd(tr.doc)));
        view.focus();
        return true;
      },
    },
  },
});

export const ClickBelow = Extension.create({
  name: 'clickBelow',
  addProseMirrorPlugins: () => [blankAreaClick],
});
