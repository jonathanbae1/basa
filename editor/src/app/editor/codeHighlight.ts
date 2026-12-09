import { findChildren } from '@tiptap/core';
import { CodeBlock } from '@tiptap/extension-code-block';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { EditorView } from '@tiptap/pm/view';
import { createLowlight } from 'lowlight';

// Syntax highlighting of code blocks. The grammars are about 160 KB, so they load when the first code block is shown
// (loadGrammars) and every open editor then redraws its highlighting; until then a block is plain text.
const lowlight = createLowlight();
const GRAMMARS = 'basaGrammarsLoaded';
const views = new Set<EditorView>();
let loading: Promise<void> | undefined;

export function loadGrammars(): Promise<void> {
  loading ??= import('./grammars').then(({ common }) => {
    lowlight.register(common);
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

function decorate(doc: Parameters<typeof DecorationSet.create>[0], name: string): DecorationSet {
  if (lowlight.listLanguages().length === 0) return DecorationSet.empty;
  const decorations: Decoration[] = [];
  for (const block of findChildren(doc, (node) => node.type.name === name)) {
    const text = block.node.textContent;
    const language: string | null = block.node.attrs.language;
    const result = language && lowlight.registered(language) ? lowlight.highlight(language, text) : lowlight.highlightAuto(text);
    let from = block.pos + 1;
    for (const run of runs(result.children)) {
      const to = from + run.text.length;
      if (run.classes.length) decorations.push(Decoration.inline(from, to, { class: run.classes.join(' ') }));
      from = to;
    }
  }
  return DecorationSet.create(doc, decorations);
}

// A code block with highlighting that follows the document: the decorations are rebuilt when an edit touches a code
// block or changes how many there are, and when the grammars arrive, and are otherwise only mapped through the edit.
export const HighlightedCodeBlock = CodeBlock.extend({
  addProseMirrorPlugins() {
    const name = this.name;
    const key = new PluginKey<DecorationSet>('lowlight');
    return [...(this.parent?.() ?? []), new Plugin<DecorationSet>({
      key,
      state: {
        init: (_, { doc }) => decorate(doc, name),
        apply: (transaction, decorations, oldState, newState) => {
          if (transaction.getMeta(GRAMMARS)) return decorate(newState.doc, name);
          if (!transaction.docChanged) return decorations;
          const oldNodes = findChildren(oldState.doc, (node) => node.type.name === name);
          const newNodes = findChildren(newState.doc, (node) => node.type.name === name);
          const inBlock = [oldState.selection.$head.parent.type.name, newState.selection.$head.parent.type.name].includes(name);
          const covered = transaction.steps.some((step) => {
            const { from, to } = step as unknown as { from?: number; to?: number };
            return from !== undefined && to !== undefined && oldNodes.some((node) => node.pos >= from && node.pos + node.node.nodeSize <= to);
          });
          if (inBlock || newNodes.length !== oldNodes.length || covered) return decorate(transaction.doc, name);
          return decorations.map(transaction.mapping, transaction.doc);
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
