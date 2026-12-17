import type { Editor } from '@tiptap/core';
import type { Node as PmNode } from '@tiptap/pm/model';
import type { NodeView } from '@tiptap/pm/view';
import { dateLocale } from '../../i18n';
import { drawNearViewport } from '../nearViewport';
import type { previewBlock } from './render';

const fences = ['stats', 'timeline', 'chart', 'compare', 'agent-run'];
export const richLanguages = [...fences, ...fences.map(name => `basa-${name}`)];
export function isRich(node: PmNode): boolean {
  return node.type.name === 'callout' ? ['status', 'source'].includes(node.attrs.kind) : richLanguages.includes(node.attrs.language);
}

// ProseMirror retains the actual source as contentDOM. A preview never replaces
// a node, creates a transaction, or handles composition events from the source.
export function richView(initial: PmNode, editor: Editor): NodeView {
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
  let render: typeof previewBlock | undefined;
  function draw() {
    dispose?.();
    preview.replaceChildren();
    source.hidden = false;
    dispose = render?.(node, editor, preview, source, dateLocale() === 'ko');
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
      const changed = !node.eq(next);
      node = next;
      if (changed && render) draw();
      return true;
    },
    stopEvent: event => preview.contains(event.target as Node),
    ignoreMutation: mutation => mutation.type !== 'selection' && !body.contains(mutation.target),
    destroy() { dead = true; cancel(); dispose?.(); },
  };
}
