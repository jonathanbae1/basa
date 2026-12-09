import { Extension, Node } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';
import type { EditorState, Transaction } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { calloutNodeView } from './Extras';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    callout: { setCallout: () => ReturnType };
  }
}

const optionalCalloutAttrs = ['kind', 'title', 'icon', 'meta', 'fold'] as const;
const calloutTones: Record<string, true> = { note: true, tip: true, warning: true, danger: true };

const attributes = {
  blockId: { default: null, rendered: false },
  tone: {
    default: 'note',
    parseHTML(element: HTMLElement) {
      const tone = element.dataset.tone;
      return tone && Object.hasOwn(calloutTones, tone) ? tone : 'note';
    },
    renderHTML: (attrs: Record<string, unknown>) => ({ 'data-tone': attrs.tone }),
  },
  ...Object.fromEntries(optionalCalloutAttrs.map((name) => [name, {
    default: null,
    parseHTML: (element: HTMLElement) => element.getAttribute(`data-${name}`),
    renderHTML: (attrs: Record<string, unknown>) => attrs[name] ? { [`data-${name}`]: attrs[name] } : {},
  }])),
};

export const Callout = Node.create({
  name: 'callout',
  group: 'block',
  content: 'block+',
  defining: true,
  addAttributes: () => attributes,
  addNodeView: () => calloutNodeView(),
  parseHTML: () => [{ tag: 'div[data-callout]' }],
  renderHTML: ({ HTMLAttributes }) => ['div', { ...HTMLAttributes, 'data-callout': '', class: 'callout' }, 0],
  addCommands() {
    return { setCallout: () => ({ commands }) => commands.wrapIn(this.name) };
  },
});

type Match = { from: number; to: number };
type Find = { query: string; regex: boolean; matches: Match[]; current: number };
type Dispatch = (tr: Transaction) => void;
const emptyFind: Find = { query: '', regex: false, matches: [], current: 0 };
const findKey = new PluginKey<Find>('findReplace');
const inlineSlot = '\ufffc';

function scan(doc: PMNode, query: string, regex: boolean): Match[] {
  const matches: Match[] = [];
  if (query === '') return matches;
  let pattern: RegExp;
  try {
    pattern = new RegExp(regex ? query : query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');
  } catch (error) {
    if (error instanceof SyntaxError) return matches;
    throw error;
  }
  doc.descendants((node, start) => {
    if (!node.isTextblock) return;
    const text = node.textBetween(0, node.content.size, '', inlineSlot);
    for (const hit of text.matchAll(pattern)) {
      const from = start + 1 + hit.index;
      if (hit[0].length) matches.push({ from, to: from + hit[0].length });
    }
    return false;
  });
  return matches;
}

export function findMatches(state: EditorState, query: string, regex: boolean): Match[] {
  return scan(state.doc, query, regex);
}

export function getFindState(state: EditorState): Find {
  return findKey.getState(state) ?? emptyFind;
}

function atOrAfter(matches: Match[], pos: number): number {
  return Math.max(0, matches.findIndex(({ from }) => from >= pos));
}

export function setFindQuery(state: EditorState, dispatch: Dispatch, query: string, regex = getFindState(state).regex): void {
  const matches = findMatches(state, query, regex);
  dispatch(state.tr.setMeta(findKey, { query, regex, matches, current: atOrAfter(matches, state.selection.from) }));
}

export function stepFind(state: EditorState, dispatch: Dispatch, direction: 1 | -1): void {
  const find = getFindState(state);
  const count = find.matches.length;
  if (!count) return;
  const current = (find.current + direction + count) % count;
  const { from, to } = find.matches[current]!;
  dispatch(state.tr.setSelection(TextSelection.create(state.doc, from, to))
    .setMeta(findKey, { ...find, current }).scrollIntoView());
}

// Regex replacement intentionally runs on the hit alone: a lookaround can find a
// hit in the document without matching the same text on its own.
function applyHit(tr: Transaction, { from, to }: Match, replacement: string, pattern: RegExp | null): number {
  let inserted = replacement;
  if (pattern) {
    const original = tr.doc.textBetween(from, to, '', inlineSlot);
    inserted = original.replace(pattern, replacement);
    if (original === inserted) return original.length;
  }
  tr.insertText(inserted, from, to);
  return inserted.length;
}

export function replaceCurrent(state: EditorState, dispatch: Dispatch, replacement: string): void {
  const { matches: hits, current, query, regex } = getFindState(state);
  const hit = hits[current];
  if (!hit) return;
  const { tr } = state;
  const pattern = regex ? new RegExp(query, 'gi') : null;
  const caret = hit.from + applyHit(tr, hit, replacement, pattern);
  const matches = scan(tr.doc, query, regex);
  tr.setSelection(TextSelection.create(tr.doc, caret));
  dispatch(tr.setMeta(findKey, { query, regex, matches, current: atOrAfter(matches, caret) }).scrollIntoView());
}

export function replaceAll(state: EditorState, dispatch: Dispatch, replacement: string): number {
  const find = getFindState(state);
  const count = find.matches.length;
  if (!count) return 0;
  const pattern = find.regex ? new RegExp(find.query, 'gi') : null;
  const { tr } = state;
  // Later edits cannot shift earlier hits in the original match set.
  for (let i = count - 1; i >= 0; i--) applyHit(tr, find.matches[i]!, replacement, pattern);
  // insertText may move the caret when it touches the selection; keep the mapped original selection instead.
  const { selection } = state;
  if (selection instanceof TextSelection) {
    const anchor = tr.doc.resolve(tr.mapping.map(selection.anchor, -1));
    const head = tr.doc.resolve(tr.mapping.map(selection.head, -1));
    tr.setSelection(TextSelection.between(anchor, head));
  } else tr.setSelection(selection.map(tr.doc, tr.mapping));
  dispatch(tr);
  return count;
}

export const FindReplace = Extension.create({
  name: 'findReplace',
  addProseMirrorPlugins() {
    return [new Plugin<Find>({
      key: findKey,
      state: {
        init: () => emptyFind,
        apply(tr, previous) {
          const update = tr.getMeta(findKey) as Find | undefined;
          if (update) return update;
          if (!tr.docChanged || !previous.query) return previous;
          const matches = scan(tr.doc, previous.query, previous.regex);
          const current = Math.max(0, Math.min(previous.current, matches.length - 1));
          return { ...previous, matches, current };
        },
      },
      props: {
        decorations(state) {
          const { matches, current } = getFindState(state);
          return DecorationSet.create(state.doc, matches.map(({ from, to }, i) =>
            Decoration.inline(from, to, { class: i === current ? 'find-match is-current' : 'find-match' })));
        },
      },
    })];
  },
});
