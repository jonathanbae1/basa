import type { Editor } from '@tiptap/core';
import { closeHistory } from '@tiptap/pm/history';
import type { Node as PmNode } from '@tiptap/pm/model';
import type { NodeView } from '@tiptap/pm/view';
import { dateLocale } from '../../i18n';
import { drawNearViewport } from '../nearViewport';
import type { CardState } from './cardForm';
import type { GridState } from './dataTable';
import type { WidgetState } from './widget';
import type { previewBlock } from './render';

const fences = ['stats', 'timeline', 'chart', 'compare', 'agent-run', 'ui'];
export const richLanguages = [...fences, ...fences.map(name => `basa-${name}`)];
export function isRich(node: PmNode): boolean {
  return node.type.name === 'callout' ? ['status', 'source'].includes(node.attrs.kind) : richLanguages.includes(node.attrs.language);
}

// What the preview knows of the person's work in the source: `edited` is set when they typed in it while it was open,
// and `replace` writes the normal form of the block over its text as one step that can be undone. `grid` is the state of
// a block's data table and `card` of a callout's form, which are drawn again with every write and so cannot hold it;
// `setAttrs` writes a callout's header as one step that can be undone. A widget sets `refresh` to take a changed block
// into the controls it has drawn, so that none of them loses the focus or the pointer; false draws the block again.
// `widget` holds its choices that are not in the page, and `end` is the position after the block.
export type RichSession = {
  edited: boolean; grid: GridState; card: CardState;
  replace(text: string): void;
  setAttrs(attrs: { title: string | null; meta: string | null }): void;
  end(): number | undefined;
  widget: WidgetState;
  refresh?: (node: PmNode) => boolean;
};

// ProseMirror retains the actual source as contentDOM. A preview never replaces a node or handles composition events
// from the source. The transactions it makes are the `replace` of a session: when the person switches a block they
// edited back to Preview, when they change a cell of a chart's data table, and when they use a control of a widget.
// Loading a page and writes by others leave the source as it is.
export function richView(initial: PmNode, editor: Editor, getPos: () => number | undefined): NodeView {
  let node = initial;
  const callout = node.type.name === 'callout';
  const dom = document.createElement('div');
  dom.className = 'rich-block';
  const preview = document.createElement('div');
  preview.contentEditable = 'false';
  const source = document.createElement(callout ? 'div' : 'pre');
  const body = document.createElement(callout ? 'div' : 'code');
  source.className = 'rich-source';
  source.append(body);
  dom.append(preview, source);
  let dispose: (() => void) | undefined;
  let dead = false;
  let changed = false;
  const session: RichSession = {
    edited: false,
    grid: { open: false, cell: null },
    card: { open: false, field: null },
    widget: { draft: new Map(), held: new Map(), touched: new Set(), running: null, tabs: new Map(), focus: null },
    end() {
      const pos = getPos();
      return typeof pos === 'number' ? pos + node.nodeSize : undefined;
    },
    replace(text) {
      const pos = getPos();
      if (typeof pos !== 'number' || !editor.isEditable) return;
      const tr = editor.state.tr.insertText(text, pos + 1, pos + node.nodeSize - 1);
      editor.view.dispatch(closeHistory(tr));
    },
    setAttrs(attrs) {
      const pos = getPos();
      if (typeof pos !== 'number' || !editor.isEditable) return;
      const tr = editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...attrs });
      editor.view.dispatch(closeHistory(tr));
    },
  };
  // A change of this block's text with the selection left inside it is the person typing there.
  const onTransaction = () => {
    const typed = changed;
    changed = false;
    const pos = getPos();
    if (!typed || source.dataset.open !== 'true' || typeof pos !== 'number') return;
    const { from, to } = editor.state.selection;
    if (from > pos && to < pos + node.nodeSize) session.edited = true;
  };
  editor.on('transaction', onTransaction);
  let render: typeof previewBlock | undefined;
  function draw() {
    if (session.refresh?.(node)) return;
    dispose?.();
    preview.replaceChildren();
    source.hidden = false;
    dispose = render?.(node, editor, preview, source, dateLocale() === 'ko', session);
  }
  const cancel = drawNearViewport(dom, () => {
    void import('./render').then(module => {
      if (dead) return;
      render = module.previewBlock;
      draw();
    }).catch((error: unknown) => {
      if (dead) return;
      console.error('Block preview unavailable', error);
      source.hidden = false;
      preview.textContent = dateLocale() === 'ko' ? '미리보기를 열지 못했습니다. 원본을 표시합니다.' : 'Preview unavailable. Showing the source.';
    });
  });
  return {
    dom, contentDOM: body,
    update(next) {
      if (next.type !== node.type || !isRich(next)) return false;
      const differs = !node.eq(next);
      if (next.textContent !== node.textContent) changed = true;
      node = next;
      if (differs && render) draw();
      return true;
    },
    stopEvent: event => preview.contains(event.target as Node),
    ignoreMutation: mutation => mutation.type !== 'selection' && !body.contains(mutation.target),
    destroy() { dead = true; editor.off('transaction', onTransaction); cancel(); dispose?.(); },
  };
}
