import { Extension, InputRule, wrappingInputRule, type AnyExtension } from '@tiptap/core';
import Blockquote from '@tiptap/extension-blockquote';
import Code from '@tiptap/extension-code';
import { Details, DetailsContent, DetailsSummary } from '@tiptap/extension-details';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import { Placeholder } from '@tiptap/extensions';
import { TextSelection } from '@tiptap/pm/state';
import StarterKit from '@tiptap/starter-kit';
import type { PageId } from '../../core/model';
import { t } from '../i18n';
import { BlockHandle, type BlockMenuRequest } from './BlockHandle';
import { Callout, FindReplace } from './Blocks';
import { BlockSelect } from './BlockSelect';
import { Button } from './Button';
import { ClickBelow } from './ClickBelow';
import { DueChip, type DueChipRequest } from './DueChip';
import { BlockIds, blockSchema } from './BlockSchema';
import { inlineSchema } from './InlineSchema';
import { EmojiSuggest } from './EmojiSuggest';
import { CodeBlock, Highlight, MathViewTracker, RawBlock, Tags, TextColor, mathExtensions } from './Extras';
import { htmlEmbed } from './HtmlEmbed';
import { LongUrl } from './LongUrl';
import { MarkdownPaste } from './MarkdownPaste';
import { OwnCaret } from './OwnCaret';
import { FileAttachment, FileDrop, Image } from './Media';
import { PageLink, type PageLinkOptions } from './PageLink';
import { pasteLimit } from './PasteLimit';
import { PasteMenu } from './PasteMenu';
import { SlashCommand } from './SlashCommand';
import { Column, Columns, DateMention, TableOfContents } from './Structure';
import { TableControls, type TableMenuRequest } from './TableControls';
import { TablePaste } from './TablePaste';
import { tableLayout } from './TableLayout';
import { IndentTaskItem, IndentedLines, KeepTab, lineContent } from './turnInto';
import { Typography } from './Typography';

interface ExtensionOptions extends PageLinkOptions {
  onBlockMenu(request: BlockMenuRequest): void;
  onTableMenu?(request: TableMenuRequest): void;
  resolvePage(title: string): PageId | null;
  openTag(tag: string): void;
  createChild(kind: 'database'): { id: string; done: Promise<boolean> } | null;
  currentPage?(): { id: PageId; title: string } | null;
  openDate(date: Date): void;
  dateMenu?(date: Date, anchor: HTMLElement): void;
  dueChip?(request: DueChipRequest): void;
}

const quote = Blockquote.extend({
  addInputRules() {
    return [wrappingInputRule({ type: this.type, find: /^["“]\s$/ })];
  },
});

const toggleTitle = DetailsSummary.extend({
  addAttributes() {
    return {
      level: {
        default: null,
        parseHTML: element => Number(element.dataset.level) || null,
        renderHTML: ({ level }) => level ? { 'data-level': level } : {},
      },
    };
  },
  addInputRules() {
    return [new InputRule({
      find: /^(#{1,6}) $/,
      handler: ({ state, range, match }) => {
        const at = state.doc.resolve(range.from);
        if (at.parent.type !== this.type) return null;
        state.tr.delete(range.from, range.to).setNodeMarkup(at.before(), undefined, {
          ...at.parent.attrs, level: match[1]!.length,
        });
      },
    })];
  },
});

const toggleShortcut = Extension.create({
  name: 'toggleShortcut',
  priority: 1000,
  addInputRules() {
    return [new InputRule({
      find: /^ *> $/,
      handler: ({ state, range }) => {
        const { details, detailsSummary, detailsContent, heading, paragraph } = state.schema.nodes;
        const start = state.doc.resolve(range.from);
        const line = start.parent;
        if (line.type !== paragraph && line.type !== heading) return null;
        const index = start.index(start.depth - 1);
        if (!start.node(start.depth - 1).canReplaceWith(index, index + 1, details!)) return null;
        const withoutTrigger = line.cut(range.to - start.start());
        const title = detailsSummary!.create({ level: line.attrs.level ?? null }, lineContent(detailsSummary!, withoutTrigger));
        const body = detailsContent!.create(null, paragraph!.create());
        const toggle = details!.create({ open: true, blockId: line.attrs.blockId }, [title, body]);
        const tr = state.tr.replaceWith(start.before(), start.after(), toggle);
        tr.setSelection(TextSelection.create(tr.doc, start.before() + 2));
      },
    })];
  },
});

const starter = StarterKit.configure({
  code: false, codeBlock: false, blockquote: false, trailingNode: false,
  dropcursor: { width: 2, color: 'var(--accent)' },
  heading: { levels: [1, 2, 3, 4, 5, 6] },
  link: {
    defaultProtocol: 'https', protocols: ['http', 'https', 'mailto', 'file', 'basa'],
    openOnClick: false, linkOnPaste: true, autolink: true,
    HTMLAttributes: { target: null, rel: 'noopener noreferrer nofollow' },
  },
});

const placeholder = Placeholder.configure({
  showOnlyCurrent: true, includeChildren: false, showOnlyWhenEditable: true,
  placeholder: ({ node, editor }) => {
    if (node.type.name === 'heading' || node.type.name === 'detailsSummary') {
      return node.attrs.level
        ? t('editor.headingPlaceholder', { level: node.attrs.level })
        : t('editor.toggleTitlePlaceholder');
    }
    return t(editor.isEmpty ? 'editor.placeholderEmpty' : 'editor.placeholder');
  },
});

const toggle = Details.configure({ persist: true, HTMLAttributes: { class: 'toggle' } });

export function createExtensions(options: ExtensionOptions): AnyExtension[] {
  const { onBlockMenu, onTableMenu, resolvePage, openTag, createChild, currentPage, openDate, dateMenu, dueChip, ...pageLink } = options;
  const { resolveTarget, findPages } = pageLink;
  return [
    BlockIds, ...blockSchema, ...inlineSchema, ...tableLayout, ...htmlEmbed,
    Button.configure({ findPages, resolveTarget }), ...pasteLimit,
    starter, quote, toggleShortcut, Typography, Code.extend({ excludes: '' }), CodeBlock,
    Highlight, TextColor, RawBlock, ...mathExtensions(), MathViewTracker, Tags(openTag),
    TaskList, TaskItem.configure({ nested: true }), IndentedLines, IndentTaskItem, KeepTab,
    Table.configure({ resizable: true }), TableRow, TableHeader, TableCell,
    placeholder, PageLink.configure(pageLink), SlashCommand.configure({ createChild }), EmojiSuggest,
    Image, FileAttachment, FileDrop, Callout, Columns, Column, TableOfContents,
    DateMention.configure({ findPages, openDate, ...(dateMenu && { dateMenu }) }), DueChip.configure(dueChip ? { openDue: dueChip } : {}),
    toggle, toggleTitle, DetailsContent, FindReplace, PasteMenu, ClickBelow, OwnCaret, LongUrl,
    BlockHandle.configure({ onMenu: onBlockMenu }),
    TableControls.configure(onTableMenu ? { onMenu: onTableMenu } : {}),
    BlockSelect, MarkdownPaste.configure({ resolvePage, titleOf: pageLink.getTitle }), TablePaste.configure(currentPage ? { currentPage } : {}),
  ];
}
