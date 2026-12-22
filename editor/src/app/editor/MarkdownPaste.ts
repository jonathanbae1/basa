import { Extension } from '@tiptap/core';
import { Fragment, Slice, type Node as PmNode, type Schema } from '@tiptap/pm/model';
import { Plugin, Selection } from '@tiptap/pm/state';
import { markdownToDoc, parseWikiLink } from '../../core/markdown/parse';
import type { PageId } from '../../core/model';
import { parseBasaPageLink } from './BasaLink';
import { toast } from '../../host/ui';

const blockSyntax = /^(?:#{1,6}[ \t]+\S|[ \t]*(?:(?:[-+*]|\d+[.)])[ \t]+\S|>)|```|\|[^\n]*\|[ \t]*$)/m;
const inlineSyntax = /\*\*[^*\r\n]+\*\*|\[[^\]\r\n]+\]\([^\s)]+\)/;

declare module '@tiptap/core' {
  interface Commands<ReturnType> { markdownPaste: { insertMarkdown: (text: string) => ReturnType } }
}

const notionBlocks = /<(?:aside|callout)[\s>]/i;

export function looksLikeMarkdown(text: string): boolean {
  return blockSyntax.test(text) || inlineSyntax.test(text) || notionBlocks.test(text);
}

// Notion's enhanced Markdown writes a callout as an indented `<callout icon="..">` block; the Markdown reader knows
// the `<aside>` form that Notion's own export uses, with the icon leading the first line.
const notionCallout = /^([ \t]*)<callout\b([^>]*)>[ \t]*\n([\s\S]*?)\n[ \t]*<\/callout>[ \t]*$/gim;

export function normalizeNotionCallouts(text: string): string {
  return text.replace(notionCallout, (_all, indent: string, attrs: string, body: string) => {
    const icon = /\bicon="([^"]*)"/.exec(attrs)?.[1]?.trim();
    const dedent = new RegExp(`^${indent}(?:\\t|  )?`);
    const content = body.split('\n').map((line) => line.replace(dedent, '')).join('\n').trim();
    return `<aside>\n${icon ? `${icon} ` : ''}${content}\n\n</aside>`;
  });
}

// An HTML clipboard is left to the editor's own HTML reader, except Notion's callouts: the HTML reader would drop the
// `<aside>` wrapper, so those go through the Markdown text the same copy carries.
function takesMarkdownPath(clipboard: DataTransfer, text: string): boolean {
  const html = clipboard.getData('text/html');
  return !html || (/<aside[\s>]/i.test(html) && notionBlocks.test(text));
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

type ResolvePage = (title: string) => PageId | null;

function markdownSlice(schema: Schema, text: string, resolvePage: ResolvePage): Slice {
  const parsed = schema.nodeFromJSON(markdownToDoc(normalizeNotionCallouts(text), { resolvePage }));
  return new Slice(parsed.content, 0, 0);
}

export const MarkdownPaste = Extension.create<{ resolvePage: ResolvePage; titleOf: (id: PageId) => string | null }>({
  name: 'markdownPaste',
  addOptions: () => ({ resolvePage: () => null, titleOf: () => null }),
  addCommands() {
    const { resolvePage } = this.options;
    return {
      // Text known to be Markdown, so nothing is guessed as it is for a paste. It goes after a selection, not over it.
      insertMarkdown: (text) => ({ tr, dispatch }) => {
        if (!dispatch) return true;
        const { $to } = tr.selection;
        if ($to.parent.type.spec.code) {
          tr.insertText(text, $to.pos);
          return true;
        }
        // An empty range, never a selection found nearby: that can be the image or attachment itself.
        const steps = tr.steps.length;
        tr.replaceRange($to.pos, $to.pos, markdownSlice(tr.doc.type.schema, text, resolvePage));
        if (tr.steps.length === steps) return false;
        const end = tr.mapping.slice(steps).map($to.pos);
        tr.setSelection(Selection.near(tr.doc.resolve(end), -1)).scrollIntoView();
        return true;
      },
    };
  },
  addProseMirrorPlugins() {
    const { resolvePage, titleOf } = this.options;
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
          if (!clipboard || !takesMarkdownPath(clipboard, clipboard.getData('text/plain'))) return false;
          // Inside code the text is pasted as it is, line breaks included.
          const { $from } = view.state.selection;
          if ($from.parent.type.spec.code || (view.state.storedMarks ?? $from.marks()).some(mark => mark.type.spec.code)) return false;
          const text = clipboard.getData('text/plain');
          const copiedPage = /^\[\[([^\[\]\r\n]{1,400})\]\]$/.exec(text);
          if (copiedPage) {
            const { target, alias, anchor } = parseWikiLink(copiedPage[1]!, false);
            const id = target && resolvePage(target);
            const pageLink = view.state.schema.nodes.pageLink;
            if (!id || !pageLink) return false;
            const chip = pageLink.create({ id, label: alias ?? target, alias, anchor });
            view.dispatch(view.state.tr.replaceSelectionWith(chip).scrollIntoView());
            return true;
          }
          const basaLink = parseBasaPageLink(text);
          const linkedTitle = basaLink && titleOf(basaLink.id);
          if (basaLink && linkedTitle) {
            const pageLink = view.state.schema.nodes.pageLink;
            if (!pageLink) return false;
            const chip = pageLink.create({ id: basaLink.id, label: linkedTitle, anchor: basaLink.anchor });
            view.dispatch(view.state.tr.replaceSelectionWith(chip).scrollIntoView());
            return true;
          }
          if (!looksLikeMarkdown(text)) return false;
          try {
            view.dispatch(view.state.tr.replaceSelection(markdownSlice(view.state.schema, text, resolvePage)).scrollIntoView());
          } catch (error) {
            toast(error instanceof Error ? error.message : String(error), { tone: 'error' });
          }
          return true;
        },
      },
    })];
  },
});
