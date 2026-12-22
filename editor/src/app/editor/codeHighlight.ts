import type { Node as ProseNode } from '@tiptap/pm/model';
import { CodeBlock } from '@tiptap/extension-code-block';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { EditorView } from '@tiptap/pm/view';
import { createLowlight } from 'lowlight';
import { inlineEdit, remapDecorations, textblockAround } from './changedSpan';

// Syntax highlighting of code blocks. The grammars are about 160 KB, so they load when the first code block is shown
// (loadGrammars) and every open editor then redraws its highlighting; until then a block is plain text.
const lowlight = createLowlight();
const GRAMMARS = 'basaGrammarsLoaded';
const views = new Set<EditorView>();
let loading: Promise<void> | undefined;
let loaded = false;

export function loadGrammars(): Promise<void> {
  loading ??= import('./grammars').then(({ common }) => {
    lowlight.register(common);
    loaded = true;
    for (const view of views) view.dispatch(view.state.tr.setMeta(GRAMMARS, true));
  });
  return loading;
}

type Run = { text: string; classes: string[] };

// hast nodes of a highlight result as runs of text with the classes that apply to them
function runs(nodes: ReturnType<typeof lowlight.highlight>['children'], inherited: string[] = []): Run[] {
  return nodes.flatMap((node): Run[] => {
    if (node.type === 'text') return [{ text: node.value, classes: inherited }];
    if (node.type !== 'element') return [];
    const classes = node.properties.className;
    return runs(node.children as typeof nodes, Array.isArray(classes) ? [...inherited, ...classes.map(String)] : inherited);
  });
}

// Structural edits (for example Return in a list) can move a whole tree.
// Node identity includes the language and text; never re-tokenize unchanged
// code, or retain nodes once the document and undo history let them go.
const tokens = new WeakMap<ProseNode, Run[]>();

function highlights(doc: ProseNode, name: string, start: number, end: number): Decoration[] {
  const decorations: Decoration[] = [];
  doc.nodesBetween(start, end, (node, pos) => {
    if (node.type.name !== name) return !node.isTextblock;
    let highlighted = tokens.get(node);
    if (!highlighted) {
      const text = node.textContent;
      const language: string | null = node.attrs.language;
      const result = language && lowlight.registered(language) ? lowlight.highlight(language, text) : lowlight.highlightAuto(text);
      highlighted = runs(result.children);
      tokens.set(node, highlighted);
    }
    let from = pos + 1;
    for (const run of highlighted) {
      const to = from + run.text.length;
      if (run.classes.length) decorations.push(Decoration.inline(from, to, { class: run.classes.join(' ') }));
      from = to;
    }
    return false;
  });
  return decorations;
}

// Only a changed code block needs new tokens. Ordinary prose edits just
// shift the positions of existing highlights, without walking the document.
export const HighlightedCodeBlock = CodeBlock.extend({
  addProseMirrorPlugins() {
    const name = this.name;
    const key = new PluginKey<DecorationSet>('lowlight');
    return [...(this.parent?.() ?? []), new Plugin<DecorationSet>({
      key,
      state: {
        init: (_, { doc }) => loaded ? DecorationSet.create(doc, highlights(doc, name, 0, doc.content.size)) : DecorationSet.empty,
        apply: (tr, decorations, oldState, { doc }) => {
          if (!loaded) return decorations;
          if (tr.getMeta(GRAMMARS)) return DecorationSet.create(doc, highlights(doc, name, 0, doc.content.size));
          if (!tr.docChanged) return decorations;
          const edit = inlineEdit(tr);
          if (edit && doc.resolve(edit.from).parent.type.name !== name) return decorations.map(tr.mapping, doc);
          return remapDecorations(decorations, tr, oldState.doc, doc, textblockAround,
            (from, to) => highlights(doc, name, from, to));
        },
      },
      props: { decorations: (state) => key.getState(state) },
      view(view) {
        views.add(view);
        return { destroy() { views.delete(view); } };
      },
    })];
  },
});
