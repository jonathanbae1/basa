import type { Editor } from '@tiptap/core';
import type { Node as PmNode } from '@tiptap/pm/model';
import { parseRich } from '../../../core/richBlocks';
import { renderCard } from './cards';
import { isPlainChart, renderChart } from './chart';
import './view.css';

export function previewBlock(node: PmNode, editor: Editor, preview: HTMLElement, source: HTMLElement, ko: boolean) {
  const callout = node.type.name === 'callout';
  const kind: string = callout ? node.attrs.kind : node.attrs.language;
  const body = callout ? node.textBetween(0, node.content.size, '\n', leaf => leaf.type.name === 'hardBreak' ? '\n' : '\ufffc') : node.textContent;
  const meta: string = node.attrs.meta ?? '';
  const title: string = node.attrs.title ?? '';
  let plain = true;
  if (callout) node.descendants(child => {
    if (!child.isText && child.type.name !== 'paragraph' && child.type.name !== 'hardBreak') plain = false;
    return plain;
  });
  const result = plain ? parseRich(kind, body, meta, title) : { warning: ko ? '일반 텍스트만 입력하세요.' : 'Expected plain text.' };
  function warning(message: string) {
    const note = document.createElement('div');
    note.className = 'rich-warning';
    note.setAttribute('role', 'status');
    note.textContent = message.startsWith(`${kind}.`) || message.startsWith(`${kind}:`) ? message : `${kind}: ${message}`;
    preview.append(note);
    if (callout) {
      const raw = document.createElement('pre');
      raw.textContent = `> [!${kind}${meta ? `|${meta}` : ''}] ${title}\n> ${body.replaceAll('\n', '\n> ')}`;
      preview.append(raw);
    }
    source.hidden = callout;
    if (!callout && editor.isFocused) source.dataset.open = 'true';
  }
  if ('warning' in result) { warning(result.warning); return; }
  const { block } = result;
  // A kind or a shape without a preview keeps its source on view.
  if (block.kind === 'compare' || (block.kind === 'chart' && !isPlainChart(block))
    || (block.kind === 'timeline' && !block.items) || (block.kind === 'stats' && block.items.some(item => item.value === undefined))) return;
  const target = document.createElement('div');
  preview.append(target);
  if (block.kind !== 'chart') renderCard(target, block, ko);
  if (callout) { source.hidden = true; return; }
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'rich-toggle';
  preview.prepend(toggle);
  const sync = () => {
    const failed = target.hasAttribute('data-warning');
    const raw = source.dataset.open === 'true';
    toggle.hidden = failed;
    target.hidden = raw && !failed;
    source.hidden = !failed && !raw;
    toggle.textContent = raw ? (ko ? '미리보기' : 'Preview') : (ko ? '원본' : 'Source');
    toggle.setAttribute('aria-expanded', String(!source.hidden));
  };
  toggle.onclick = () => { source.dataset.open = String(source.hidden); sync(); };
  if (block.kind !== 'chart') { sync(); return; }
  const stop = renderChart(target, block, editor, ko);
  const observer = new MutationObserver(sync);
  observer.observe(target, { attributes: true, attributeFilter: ['data-warning'] });
  sync();
  return () => { stop(); observer.disconnect(); };
}
