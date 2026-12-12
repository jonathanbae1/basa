import { Extension } from '@tiptap/core';
import type { Editor } from '@tiptap/core';
import { Fragment } from '@tiptap/pm/model';
import type { Node as PMNode } from '@tiptap/pm/model';
import { Selection } from '@tiptap/pm/state';
import { blockCounts as countTexts } from '../../core/loader';
import { getHost } from '../../host/EditorHost';
import { t } from '../i18n';
import { movableBlock } from './BlockHandle';
import { selectedBlocks } from './BlockSelect';
import type { BlockRange } from './BlockSelect';

function address(doc: PMNode, pos: number, range: BlockRange | null): BlockRange | null {
  if (range) return range;
  const node = doc.nodeAt(pos);
  return node?.isBlock ? { from: pos, to: pos + node.nodeSize } : null;
}

function eligibleTextblock(node: PMNode | null): node is PMNode {
  return (node?.type.name === 'paragraph' || node?.type.name === 'heading') && node.textContent.trim() !== '';
}

export function linkable(editor: Editor, pos: number): boolean {
  return eligibleTextblock(editor.state.doc.nodeAt(pos));
}

export function copyBlockLink(editor: Editor, pos: number, pageTitle: string): void {
  const { doc, tr } = editor.state;
  let paragraph = doc.nodeAt(pos);
  while (paragraph && !paragraph.isTextblock) {
    pos++;
    paragraph = paragraph.firstChild;
  }
  if (!eligibleTextblock(paragraph)) return;
  let id = paragraph.attrs.blockId as string | null;
  if (!id) {
    id = crypto.getRandomValues(new Uint32Array(1))[0]!.toString(36);
    editor.view.dispatch(tr.setNodeAttribute(pos, 'blockId', id));
  }
  const title = pageTitle.replace(/[\[\]|#^]/g, ' ').trim();
  const host = getHost();
  void host.copyText(`[[${title}#^${id}]]`).then((copied) => {
    if (copied) host.toast(t('editor.blockLinkCopied'), {});
    else host.toast(t('editor.couldNotCopy'), { tone: 'error' });
  });
}

function withoutIds(node: PMNode): PMNode {
  if (node.isText) return node;
  const children: PMNode[] = [];
  node.forEach((child) => children.push(withoutIds(child)));
  const content = Fragment.fromArray(children);
  return node.attrs.blockId == null
    ? node.copy(content)
    : node.type.create({ ...node.attrs, blockId: null }, content, node.marks);
}

export function duplicateBlocks(editor: Editor, pos: number, range: BlockRange | null): void {
  const { doc, tr } = editor.state;
  const span = address(doc, pos, range);
  if (!span) return;
  const copies: PMNode[] = [];
  doc.slice(span.from, span.to).content.forEach((node) => copies.push(withoutIds(node)));
  const fragment = Fragment.fromArray(copies);
  tr.insert(span.to, fragment);
  tr.setSelection(Selection.near(tr.doc.resolve(span.to + fragment.size), -1));
  editor.view.dispatch(tr);
}

export function deleteBlocks(editor: Editor, pos: number, range: BlockRange | null): void {
  const span = address(editor.state.doc, pos, range);
  if (span) editor.view.dispatch(editor.state.tr.deleteRange(span.from, span.to));
}

export function blockCounts(editor: Editor, pos: number, range: BlockRange | null): { words: number; characters: number } {
  const doc = editor.state.doc;
  const span = address(doc, pos, range);
  const texts: string[] = [];
  if (span) doc.nodesBetween(span.from, span.to, (node) => {
    if (!node.isTextblock) return;
    texts.push(node.textContent);
    return false;
  });
  return countTexts(texts);
}

export function blockShortcuts(pageTitle: () => string): Extension {
  return Extension.create({
    name: 'blockShortcuts',
    addKeyboardShortcuts() {
      const editor = this.editor;
      const target = () => {
        const range = selectedBlocks(editor.state);
        return { range, pos: range?.from ?? movableBlock(editor.state)?.start };
      };
      return {
        'Mod-d': () => {
          const { range, pos } = target();
          if (!editor.isEditable || pos === undefined) return false;
          duplicateBlocks(editor, pos, range);
          return true;
        },
        'Mod-Ctrl-l': () => {
          const { pos } = target();
          if (!editor.isEditable || pos === undefined || !linkable(editor, pos)) return false;
          copyBlockLink(editor, pos, pageTitle());
          return true;
        },
      };
    },
  });
}
