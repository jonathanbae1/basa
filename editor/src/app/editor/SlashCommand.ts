import { Extension, type Editor, type Range } from '@tiptap/core';
import { Fragment, type Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, PluginKey, TextSelection, type Transaction } from '@tiptap/pm/state';
import Suggestion from '@tiptap/suggestion';
import {
  Activity, Bookmark, CalendarDays, CalendarRange, ChartArea, ChartColumn, ChartLine, ChartNetwork, ChartPie,
  ChartRadar, ChartScatter, ChevronRight, CircleDot, Cloud, CodeXml, Columns2, Columns3, Grid3x3, Heading, Heading1,
  Heading2, Heading3, Heading4, Heading5, Heading6, Highlighter, Image, Info, Link2, List, ListChecks, ListOrdered, ListTodo, ListTree, Minus,
  Paperclip, Pilcrow, Quote, Radar, Scale, Sigma, Table, Table2, Workflow, type LucideIcon,
} from 'lucide-react';
import { slashItems, slashSearch, youtubeId, type InsertNode, type SlashAction } from '../../core/loader';
import { fetchLinkPreview } from '../../host/desktop';
import type { LinkPreview } from '../../host/EditorHost';
import { pickFiles, settlePickedFiles } from '../../host/files';
import { openDialog, toast } from '../../host/ui';
import { getState } from '../../host/workspace';
import { openLinkedViewPicker } from '../components/database/LinkedViewPicker';
import { t } from '../i18n';
import { editMathNear } from './Extras';
import { insertFiles } from './Media';
import { removeRefusedLinks, viewAnchor } from './PageLink';
import { renderSuggestion, type MenuItem } from './SuggestionMenu';
import { listItemAtCursor, listKind, turnListItem } from './turnInto';
import { bookmarkCallout, bookmarkableUrl } from './bookmark';

export interface SlashOptions {
  createChild: (kind: 'database') => { id: string; done: Promise<boolean> } | null;
}

const icons: Readonly<Record<string, LucideIcon>> = {
  Activity, Bookmark, CalendarDays, CalendarRange, ChartArea, ChartColumn, ChartLine, ChartNetwork, ChartPie,
  ChartRadar, ChartScatter, ChevronRight, CircleDot, Cloud, CodeXml, Columns2, Columns3, Grid3x3, Heading, Heading1,
  Heading2, Heading3, Heading4, Heading5, Heading6, Highlighter, Image, Info, Link2, List, ListChecks, ListOrdered, ListTodo, ListTree, Minus,
  Paperclip, Pilcrow, Quote, Radar, Scale, Sigma, Table, Table2, Workflow,
};

function slashCatalog() {
  const items = slashItems();
  return {
    items,
    byId: new Map(items.map((item) => [item.id, item])),
  };
}

let catalog: ReturnType<typeof slashCatalog> | undefined;
const slashKey = new PluginKey('slashCommand');

export const SlashCommand = Extension.create<SlashOptions>({
  name: 'slashCommand',
  priority: 1100,
  addOptions: () => ({ createChild: () => null }),
  addProseMirrorPlugins() {
    const { editor, options } = this;
    return [Suggestion<MenuItem, MenuItem>({
      editor,
      pluginKey: slashKey,
      char: '/',
      allowSpaces: true,
      // A selection change can continue a query, but cannot start one in existing text.
      shouldShow: ({ transaction, range }) => {
        const previous = slashKey.getState(editor.state);
        return transaction.docChanged || (previous?.active && previous.range.from === range.from);
      },
      allow: ({ state }) => !state.selection.$from.parent.type.spec.code
        && !(state.storedMarks ?? state.selection.$from.marks()).some((mark) => mark.type.spec.code),
      findSuggestionMatch: ({ $position }) => {
        if (!$position.parent.isTextblock) return null;
        const before = $position.parent.textBetween(0, $position.parentOffset, '',
          (node) => node.type.name === 'hardBreak' ? '\n' : '\ufffc');
        const text = /(?:^|[ \n])(\/[^\n]*)$/.exec(before)?.[1];
        if (text === undefined) return null;
        return { text, query: text.slice(1), range: { from: $position.pos - text.length, to: $position.pos } };
      },
      items: ({ query }) => {
        const { items, byId } = catalog ??= slashCatalog();
        // Translated per call: the shell can change the language while the editor stays mounted.
        const titles = items.map((item) => t(item.titleKey));
        const keywords = items.map((item) => t(item.keywordsKey));
        return slashSearch(query, titles, keywords).map(({ id, section }) => {
          const item = byId.get(id)!;
          return {
            id,
            title: t(item.titleKey),
            description: t(item.descriptionKey),
            icon: icons[item.icon],
            hint: item.hint ?? undefined,
            section: section ? t(`slash.sections.${section}`) : undefined,
          };
        });
      },
      command: ({ editor: liveEditor, range, props }) => {
        const action = (catalog ??= slashCatalog()).byId.get(props.id)?.action;
        if (!action) return;
        consumeRange(liveEditor, range);
        runAction(liveEditor, action, options);
      },
      render: renderSuggestion(() => t('slash.menu.insertBlock'), () => t('slash.menu.noMatchingBlocks'), 'insert'),
    })];
  },
});

function consumeRange(editor: Editor, { from, to }: Range) {
  if (from === to) return;
  const tr = editor.state.tr.delete(from, to);
  tr.setSelection(TextSelection.create(tr.doc, from));
  editor.view.dispatch(tr);
}

function runAction(editor: Editor, action: SlashAction, options: SlashOptions) {
  switch (action.kind) {
    case 'turn':
      slashTurn(editor, action.target);
      break;
    case 'insertBlock':
      if (action.node.type === 'table') {
        const { rows, columns: cols, headerRow: withHeaderRow } = action.node;
        editor.commands.insertTable({ rows, cols, withHeaderRow });
      } else {
        const node = makeBlock(editor, action.node);
        if (node) placeBlock(editor, node, action.select);
      }
      break;
    case 'pickFiles':
      void pickFiles(action.accept, action.multiple).then((files) => {
        if (!files.length) return;
        if (editor.isDestroyed) {
          settlePickedFiles(files, 'failed');
          return;
        }
        return insertFiles(editor, files);
      });
      break;
    case 'sourceDialog':
      if (action.language === 'markdown' && action.onSave === 'imageIfYoutubeId') {
        openDialog({ kind: 'source', title: t(action.titleKey), value: '', language: action.language,
          onSave(value) {
            const src = value.trim();
            if (editor.isDestroyed || !youtubeId(src)) return;
            const node = editor.schema.nodes.image?.create({ src, alt: '' });
            if (node) placeBlock(editor, node, 'node');
          },
        });
      } else if (action.language === 'markdown' && action.onSave === 'bookmark') {
        openDialog({ kind: 'source', title: t(action.titleKey), value: '', language: action.language,
          onSave(value) {
            const src = value.trim();
            if (editor.isDestroyed) return;
            if (!bookmarkableUrl(src)) { toast(t('editor.bookmarkUrlInvalid'), { tone: 'error' }); return; }
            let at = editor.state.selection.from;
            const follow = ({ transaction }: { transaction: Transaction }) => {
              if (transaction.docChanged) at = transaction.mapping.map(at, -1);
            };
            editor.on('transaction', follow);
            void (async () => {
              let preview: LinkPreview | null = null;
              try { preview = await fetchLinkPreview(src); } catch { preview = null; }
              editor.off('transaction', follow);
              if (editor.isDestroyed || !editor.isEditable) return;
              placeBlock(editor, bookmarkCallout(editor.schema, src, preview), 'after', at);
            })();
          },
        });
      }
      break;
    case 'mathDialog': {
      const type = editor.schema.nodes[action.block ? 'blockMath' : 'inlineMath'];
      if (!type) break;
      const node = type.create({ latex: '' });
      if (action.block) {
        const at = placeBlock(editor, node, 'node');
        if (at !== null) editMathNear(editor, at);
      } else if (editor.commands.insertContent(node.toJSON())) {
        editMathNear(editor, editor.state.selection.from - node.nodeSize);
      }
      break;
    }
    case 'toggleMark':
      editor.commands.toggleMark(action.mark);
      break;
    case 'createChild': {
      const child = options.createChild('database');
      if (!child) break;
      const title = getState().pages[child.id]?.title || t('page.untitled');
      insertPageLink(editor, child.id, title, action.embed, null);
      void removeRefusedLinks(editor, child);
      break;
    }
    case 'linkedViewPicker': {
      const { left, right, top, bottom } = editor.view.coordsAtPos(editor.state.selection.from);
      openLinkedViewPicker(new DOMRect(left, top, right - left, bottom - top), (id, label, view) => {
        if (editor.isDestroyed) return;
        insertPageLink(editor, id, label, true, view === null ? null : viewAnchor(view));
        editor.view.focus();
      });
      break;
    }
    case 'insertText':
      editor.view.dispatch(editor.state.tr.insertText(action.text));
      break;
  }
}

function makeBlock(editor: Editor, spec: Exclude<InsertNode, { type: 'table' }>): PMNode | undefined {
  const type = editor.schema.nodes[spec.type];
  if (!type) return undefined;
  switch (spec.type) {
    case 'columns': {
      const column = editor.schema.nodes.column?.createAndFill();
      return column ? type.create(null, Array<PMNode>(spec.columns).fill(column)) : undefined;
    }
    case 'codeBlock':
      return type.create(spec.attrs, editor.schema.text(spec.text));
    case 'callout': {
      const paragraph = editor.schema.nodes.paragraph;
      return paragraph ? type.create(spec.attrs, paragraph.create(null, spec.text ? editor.schema.text(spec.text) : null)) : undefined;
    }
    case 'button':
    case 'htmlEmbed':
      return type.create(spec.attrs);
    default:
      return type.create();
  }
}

function placeBlock(editor: Editor, block: PMNode, select: 'node' | 'after' | 'firstCell' | 'firstColumn' | 'endOfText', position?: number): number | null {
  const { state } = editor;
  const start = position ?? state.selection.from;
  if (start < 0 || start > state.doc.content.size) return null;
  const $from = state.doc.resolve(start);
  if (!$from.parent.isTextblock) return null;
  const depth = $from.depth;
  const parent = $from.node(depth - 1);
  const containerType = parent.type.name;
  const leadOfItem = (containerType === 'listItem' || containerType === 'taskItem') && $from.index(depth - 1) === 0;
  const replace = !leadOfItem && !$from.parent.content.size && ['paragraph', 'heading'].includes($from.parent.type.name);
  const beforeText = !leadOfItem && !replace && $from.parentOffset === 0 && $from.parent.content.size > 0;
  const at = replace || beforeText ? $from.before() : $from.after();
  const end = replace ? $from.after() : at;
  const needsParagraph = select === 'after' && !beforeText;
  const inserted = needsParagraph ? Fragment.fromArray([block, state.schema.nodes.paragraph!.create()]) : Fragment.from(block);
  const index = $from.index(depth - 1) + (at === $from.after() && !replace ? 1 : 0);
  if (!parent.canReplace(index, index + Number(replace), inserted)) return null;
  const tr = state.tr.replaceWith(at, end, inserted);
  if (select === 'node' && !beforeText) tr.setSelection(NodeSelection.create(tr.doc, at));
  else if (select === 'firstColumn') tr.setSelection(TextSelection.create(tr.doc, at + 3));
  else if (select === 'endOfText' && !beforeText) tr.setSelection(TextSelection.create(tr.doc, at + block.nodeSize - 1));
  else tr.setSelection(TextSelection.near(tr.doc.resolve(at + block.nodeSize), 1));
  editor.view.dispatch(tr.scrollIntoView());
  return at;
}

export function slashTurn(editor: Editor, target: Extract<SlashAction, { kind: 'turn' }>['target']) {
  const { state } = editor;
  const { $from } = state.selection;
  const listPos = listItemAtCursor(editor);
  if (listPos !== null) {
    if (target.kind === 'callout') return;
    const current = listKind(state.doc.resolve(listPos).parent);
    turnListItem(editor, listPos, target.kind === current ? { kind: 'paragraph' } : target);
    return;
  }
  switch (target.kind) {
    case 'paragraph':
      if (editor.isActive('blockquote')) editor.chain().setParagraph().lift('blockquote').run();
      else if ($from.parent.type.name !== 'detailsSummary') editor.commands.setParagraph();
      return;
    case 'heading':
      if ($from.parent.type.name === 'detailsSummary') editor.commands.updateAttributes('detailsSummary', { level: target.level });
      else editor.commands.setHeading({ level: target.level });
      return;
    case 'bulletList':
      editor.commands.toggleBulletList();
      return;
    case 'orderedList':
      editor.commands.toggleOrderedList();
      return;
    case 'taskList':
      editor.commands.toggleTaskList();
      return;
    case 'checklist':
      editor.chain().toggleTaskList().updateAttributes('taskList', { checklist: true }).run();
      return;
    case 'codeBlock':
      editor.commands.setCodeBlock();
      return;
    case 'blockquote':
      editor.commands.wrapIn('blockquote');
      return;
    case 'callout':
      editor.commands.setCallout();
      return;
    case 'toggle': {
      const { details, detailsSummary, detailsContent } = editor.schema.nodes;
      if (!details || !detailsSummary || !detailsContent || !$from.parent.isBlock) return;
      const wrapped = details.create({ open: target.level !== undefined }, [
        detailsSummary.create({ level: target.level ?? null }), detailsContent.create(null, $from.parent),
      ]);
      const outer = $from.node($from.depth - 1);
      const index = $from.index($from.depth - 1);
      if (!outer.canReplaceWith(index, index + 1, details)) return;
      const start = $from.before();
      const tr = state.tr.replaceWith(start, $from.after(), wrapped);
      editor.view.dispatch(tr.setSelection(TextSelection.create(tr.doc, start + 2)).scrollIntoView());
      return;
    }
  }
}

function insertPageLink(editor: Editor, id: string, label: string, embed: boolean, anchor: string | null) {
  editor.commands.insertContent([{ type: 'pageLink', attrs: { id, label, anchor, ...(embed && { embed }) } }, { type: 'text', text: ' ' }]);
}

