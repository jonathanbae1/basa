import { Extension } from '@tiptap/core';
import { Fragment, Slice, type Node as PmNode } from '@tiptap/pm/model';
import { Plugin } from '@tiptap/pm/state';
import { markdownToDoc } from '../../core/markdown/parse';
import type { PageId } from '../../core/model';
import { toast } from '../../host/ui';

const blockSyntax = /^(?:#{1,6}[ \t]+\S|[ \t]*(?:(?:[-+*]|\d+[.)])[ \t]+\S|>)|```|\|[^\n]*\|[ \t]*$)/m;
const inlineSyntax = /\*\*[^*\r\n]+\*\*|\[[^\]\r\n]+\]\([^\s)]+\)/;

export function looksLikeMarkdown(text: string): boolean {
  return blockSyntax.test(text) || inlineSyntax.test(text);
}

const checkbox = /^\[([ xX])\]([ \t]+|$)/;

function normalizeChecklists(fragment: Fragment): Fragment {
  if (!fragment.size) return fragment;
  let changed = false;
  const children: PmNode[] = [];
  fragment.forEach((node) => {
    const content = normalizeChecklists(node.content);
    let child = content === node.content ? node : node.copy(content);
    if (child.type.name === 'bulletList' && child.childCount) {
      const { taskList, taskItem } = child.type.schema.nodes;
      if (taskList && taskItem) {
        const items: PmNode[] = [];
        child.forEach((item) => {
          const first = item.firstChild;
          const prefix = first?.isTextblock && checkbox.exec(first.textBetween(0, first.content.size, '', '\ufffc'));
          if (prefix && first) {
            const paragraph = first.copy(first.content.cut(prefix[0].length));
            items.push(taskItem.create({ ...item.attrs, checked: prefix[1] !== ' ' }, item.content.replaceChild(0, paragraph)));
          }
        });
        if (items.length === child.childCount) child = taskList.create(child.attrs, items);
      }
    }
    changed ||= child !== node;
    children.push(child);
  });
  return changed ? Fragment.fromArray(children) : fragment;
}

export const MarkdownPaste = Extension.create<{ resolvePage: (title: string) => PageId | null }>({
  name: 'markdownPaste',
  addOptions: () => ({ resolvePage: () => null }),
  addProseMirrorPlugins() {
    const { resolvePage } = this.options;
    return [new Plugin({
      props: {
        transformPasted(slice) {
          const content = normalizeChecklists(slice.content);
          if (slice.content === content) return slice;
          const open = Slice.maxOpen(content);
          return new Slice(content, Math.min(open.openStart, slice.openStart), Math.min(open.openEnd, slice.openEnd));
        },
        handlePaste(view, event) {
          const clipboard = event.clipboardData;
          if (!clipboard || clipboard.getData('text/html')) return false;
          const text = clipboard.getData('text/plain');
          const copiedPage = /^\[\[([^\[\]\r\n]+)\]\]$/.exec(text);
          const { $from } = view.state.selection;
          if (copiedPage && !$from.parent.type.spec.code && !$from.marks().some((mark) => mark.type.spec.code)) {
            const id = resolvePage(copiedPage[1]!);
            const pageLink = view.state.schema.nodes.pageLink;
            if (id && pageLink) {
              view.dispatch(view.state.tr.replaceSelectionWith(pageLink.create({ id, label: copiedPage[1] })).scrollIntoView());
              return true;
            }
          }
          if (!looksLikeMarkdown(text)) return false;
          try {
            const parsed = view.state.schema.nodeFromJSON(markdownToDoc(text, { resolvePage }));
            view.dispatch(view.state.tr.replaceSelection(new Slice(parsed.content, 0, 0)).scrollIntoView());
          } catch (error) {
            toast(error instanceof Error ? error.message : String(error), { tone: 'error' });
          }
          return true;
        },
      },
    })];
  },
});
