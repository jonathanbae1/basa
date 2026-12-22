import type { Editor } from '@tiptap/core';
import { Fragment, type Node as PMNode } from '@tiptap/pm/model';
import { NodeSelection, Selection, TextSelection } from '@tiptap/pm/state';
import { useEditorState } from '@tiptap/react';
import { BubbleMenu, type BubbleMenuProps } from '@tiptap/react/menus';
import {
  ArrowDown, ArrowDownToLine, ArrowLeft, ArrowLeftToLine, ArrowRight, ArrowRightToLine, ArrowUp, ArrowUpToLine,
  Bold, CaseLower, CaseUpper, ChevronRight, Code, CodeXml, Copy, Download, ExternalLink, Eye, EyeOff, FaceSlightlySmiling,
  Heading1, Heading2, Heading3, Heading4, Heading5, Heading6, Highlighter, Image, Info, Italic, Link2, Link2Off,
  List, ListChecks, ListOrdered, ListTodo, Palette, Pencil, Pilcrow, Quote, Repeat, Sparkles, Strikethrough, Trash, Type, Underline,
  type LucideIcon,
} from 'lucide-react';
import { Fragment as ReactFragment, useEffect, useMemo, useRef, useState, type MouseEvent } from 'react';
import {
  blockKind, blockMenu, inlineToolbar, linkMenu, tableGripMenu, turnTargets,
  type BlockFacts, type EditorMenu, type HeadingLevel, type Label, type MenuNode,
} from '../../core/loader';
import { getHost } from '../../host/EditorHost';
import { COLORS, type ColorName } from '../../core/model';
import { formatShortcut } from '../../host/actions';
import { copyImageFile, downloadFile } from '../../host/attachments';
import { copyText, openVaultLink } from '../../host/desktop';
import { setPreferences } from '../../host/preferences';
import { pageOfHref } from './BasaLink';
import { openDialog, toast } from '../../host/ui';
import { currentPagePath } from '../../host/workspace';
import { nativeFormatBar } from '../../touch/keyboardBar';
import { Menu, type MenuEntry } from '../components/Menu';
import { dateLocale, t, tp } from '../i18n';
import { colorLabel } from '../i18n/labels';
import { blockCounts, copyBlockLink, deleteBlocks, duplicateBlocks } from './BlockActions';
import { moveBlock, type BlockMenuRequest } from './BlockHandle';
import { selectedBlocks, type BlockRange } from './BlockSelect';
import { pasteChoiceOpen } from './PasteMenu';
import type { TableMenuRequest } from './TableControls';
import {
  deleteColumn, deleteRow, duplicateColumn, duplicateRow, insertColumn, insertRow,
  moveColumn, moveRow, setHeaderColumn, tableShape,
} from './tableCommands';
import { listItemAtCursor, listKind, turnListItem, type TurnTarget } from './turnInto';
import { selectionToolbarDelay } from './selectionToolbar';

const icons: Readonly<Record<string, LucideIcon>> = {
  ArrowDown, ArrowDownToLine, ArrowLeft, ArrowLeftToLine, ArrowRight, ArrowRightToLine, ArrowUp, ArrowUpToLine,
  Bold, CaseLower, CaseUpper, ChevronRight, Code, CodeXml, Copy, Download, ExternalLink, Eye, EyeOff, FaceSlightlySmiling,
  Heading1, Heading2, Heading3, Heading4, Heading5, Heading6, Highlighter, Image, Info, Italic, Link2, Link2Off,
  List, ListChecks, ListOrdered, ListTodo, Palette, Pencil, Pilcrow, Quote, Repeat, Strikethrough, Trash, Type, Underline,
};

function menuIcon(name: string): LucideIcon | undefined {
  return icons[name] ?? icons[name.replace(/(^|-)([a-z\d])/g, (_match, _leading, first: string) => first.toUpperCase())];
}

function labelText({ key, params }: Label): string {
  return params?.colour ? t(key, { colour: t(params.colour) }) : t(key);
}

function menuEntries(nodes: MenuNode[], select: (id: string) => void, updatedAt: number | null): MenuEntry[] {
  return nodes.map((node) => {
    if ('separator' in node) return { separator: node.separator };
    if ('counts' in node) {
      const footer: string[] = [];
      if (node.edited && updatedAt !== null) {
        footer.push(t('editor.lastEdited'), new Date(updatedAt).toLocaleString(dateLocale(), { dateStyle: 'medium', timeStyle: 'short' }));
      }
      footer.push(t('editor.blockCounts', {
        words: tp('editor.blockWords', node.counts.words),
        characters: tp('editor.blockCharacters', node.counts.characters),
      }));
      return { footer };
    }
    const label = labelText(node.label);
    if (!('id' in node)) return { heading: label };
    const icon = node.icon ? menuIcon(node.icon) : undefined;
    if ('submenu' in node) return { label, icon, submenu: menuEntries(node.submenu, select, updatedAt) };
    return {
      label, icon, danger: node.danger, disabled: node.disabled ?? undefined, checked: node.checked ?? undefined,
      shortcut: node.shortcut ?? undefined,
      onSelect: () => select(node.id),
    };
  });
}

function ActionMenu({ menu, rect, select, onClose, updatedAt = null }: {
  menu: EditorMenu; rect: DOMRect; select: (id: string) => void; onClose: () => void; updatedAt?: number | null;
}) {
  const { surface, entries } = menu;
  const items = menuEntries(entries, select, updatedAt);
  return <Menu anchor={rect} entries={items} onClose={onClose} label={labelText(surface.label)} placement={surface.placement}
    search={surface.search ? labelText(surface.search) : undefined}
    noResults={surface.noResults ? labelText(surface.noResults) : undefined} />;
}

function blockLevel(node: PMNode): number | null {
  if (node.type.name === 'heading') return node.attrs.level ?? null;
  if (node.type.name === 'details') return node.firstChild?.attrs.level ?? null;
  return null;
}

export function currentKind(editor: Editor, pos: number): { kind: string; level: number | null } | null {
  const { doc } = editor.state;
  const node = doc.nodeAt(pos);
  if (!node) return null;
  const type = node.type.name;
  const parent = type === 'listItem' || type === 'taskItem' ? listKind(doc.resolve(pos).parent) : null;
  return blockKind(type, parent, blockLevel(node));
}

function firstTextblock(node: PMNode, pos: number): { node: PMNode; pos: number } | undefined {
  if (node.isTextblock) return { node, pos };
  let first: { node: PMNode; pos: number } | undefined;
  node.descendants((child, offset) => {
    if (first) return false;
    if (!child.isTextblock) return true;
    first = { node: child, pos: pos + 1 + offset };
    return false;
  });
  return first;
}

function turnTextblock(editor: Editor, node: PMNode, target: TurnTarget): { block: PMNode; text: number } | undefined {
  const { nodes } = editor.schema;
  let inline = node.content;
  if (target.kind === 'codeBlock') {
    const code = nodes.codeBlock;
    if (!code) return;
    const text = node.textBetween(0, node.content.size, '', (child) => child.type.name === 'hardBreak' ? '\n' : '');
    return { block: code.create(node.type === code ? node.attrs : null, text ? editor.schema.text(text) : null), text: 1 };
  }
  if (target.kind === 'heading') {
    const heading = nodes.heading;
    if (!heading) return;
    const br = nodes.hardBreak;
    if (node.type.spec.code && br && node.textContent.includes('\n')) {
      const parts: PMNode[] = [];
      node.textContent.split('\n').forEach((line, index) => {
        if (index) parts.push(br.create());
        if (line) parts.push(editor.schema.text(line));
      });
      inline = Fragment.fromArray(parts);
    }
    return { block: heading.create({ level: target.level }, inline), text: 1 };
  }
  const paragraph = nodes.paragraph!.create(null, inline);
  switch (target.kind) {
    case 'paragraph': return { block: paragraph, text: 1 };
    case 'blockquote':
      return nodes.blockquote && { block: nodes.blockquote.create(null, paragraph), text: 2 };
    case 'toggle': {
      const { details, detailsSummary, detailsContent } = nodes;
      if (!details || !detailsSummary || !detailsContent) return;
      if (!detailsSummary.validContent(inline)) {
        const allowed: PMNode[] = [];
        inline.forEach((child) => { if (detailsSummary.contentMatch.matchType(child.type)) allowed.push(child); });
        inline = Fragment.fromArray(allowed);
      }
      const summary = detailsSummary.create({ level: target.level ?? null }, inline);
      const body = detailsContent.createAndFill();
      return body ? { block: details.create({ open: true }, [summary, body]), text: 2 + inline.size } : undefined;
    }
    case 'bulletList':
    case 'orderedList':
    case 'taskList':
    case 'checklist': {
      const task = target.kind === 'taskList' || target.kind === 'checklist';
      const list = nodes[task ? 'taskList' : target.kind];
      const item = nodes[task ? 'taskItem' : 'listItem'];
      const attrs = target.kind === 'checklist' ? { checklist: true } : null;
      return list && item ? { block: list.create(attrs, item.create(null, paragraph)), text: 3 } : undefined;
    }
  }
}

export function turnInto(editor: Editor, pos: number, target: TurnTarget): void {
  const { state } = editor;
  const { doc, selection } = state;
  const node = doc.nodeAt(pos);
  if (!node) return;
  const leaf = firstTextblock(node, pos);
  if (!leaf) return;
  const $leaf = doc.resolve(leaf.pos);
  const root = node.type.name;
  const parent = $leaf.parent.type.name;
  const offset = selection.$from.parent === leaf.node ? selection.$from.parentOffset : 0;

  let start = leaf.pos;
  let replaced = leaf.node;
  let before: PMNode | undefined;
  const after: PMNode[] = [];
  if (root === 'details' || parent === 'details' && leaf.node.type.name === 'detailsSummary') {
    start = root === 'details' ? pos : $leaf.before();
    const details = doc.nodeAt(start)!;
    if (target.kind === 'toggle') {
      const summary = details.firstChild!;
      editor.view.dispatch(state.tr.setNodeMarkup(start + 1, undefined, { ...summary.attrs, level: target.level ?? null }));
      return;
    }
    replaced = details;
    details.child(1).forEach((child) => after.push(child));
  } else if (root === 'callout' || root === 'blockquote' || parent === 'callout' || parent === 'blockquote') {
    start = root === 'callout' || root === 'blockquote' ? pos : $leaf.before();
    replaced = doc.nodeAt(start)!;
    const depth = doc.resolve(start).depth + 1;
    const index = $leaf.index(depth);
    if (index > 0) before = replaced.copy(replaced.content.cut(0, $leaf.posAtIndex(index, depth) - start - 1));
    if (index + 1 < replaced.childCount) {
      after.push(replaced.copy(replaced.content.cut($leaf.posAtIndex(index + 1, depth) - start - 1)));
    }
  } else if (root === 'figure' || parent === 'figure') {
    start = root === 'figure' ? pos : $leaf.before();
    replaced = doc.nodeAt(start)!;
    if (target.kind !== 'toggle') {
      editor.commands.setTextSelection(leaf.pos + 1 + offset);
      return;
    }
    before = replaced.copy(replaced.content.replaceChild(1, leaf.node.type.create()));
  } else {
    for (let depth = $leaf.depth; depth > 0; depth--) {
      const kind = $leaf.node(depth).type.name;
      if (kind !== 'listItem' && kind !== 'taskItem') continue;
      if (root.endsWith('List') && listKind(node) === target.kind) return;
      turnListItem(editor, $leaf.before(depth), target);
      return;
    }
  }

  const converted = turnTextblock(editor, leaf.node, target);
  if (!converted) return;
  const content = Fragment.fromArray(before ? [before, converted.block, ...after] : [converted.block, ...after]);
  const $start = doc.resolve(start);
  const index = $start.index();
  if (!$start.parent.canReplace(index, index + 1, content)) return;
  const tr = state.tr.replaceWith(start, start + replaced.nodeSize, content);
  const at = start + (before?.nodeSize ?? 0) + converted.text;
  const caret = target.kind === 'toggle' ? at : at + Math.min(offset, tr.doc.resolve(at).parent.content.size);
  editor.view.dispatch(tr.setSelection(TextSelection.create(tr.doc, caret)).scrollIntoView());
}

export function setHeading(editor: Editor, level: HeadingLevel): void {
  const { selection } = editor.state;
  const summary = selection.$from.parent;
  if (summary.type.name === 'detailsSummary') {
    const pos = selection.$from.before();
    editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...summary.attrs, level: summary.attrs.level === level ? null : level }));
    return;
  }
  const turnTo: TurnTarget = editor.isActive('heading', { level }) ? { kind: 'paragraph' } : { kind: 'heading', level };
  const item = listItemAtCursor(editor);
  if (item !== null) {
    const { $anchor, $head } = selection;
    if (turnListItem(editor, item, turnTo) && $anchor.sameParent($head)) {
      const at = editor.state.selection.$from.start();
      const size = editor.state.selection.$from.parent.content.size;
      editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc,
        at + Math.min(size, $anchor.parentOffset), at + Math.min(size, $head.parentOffset))));
    }
  } else if (turnTo.kind === 'heading') editor.commands.setHeading({ level });
  else editor.commands.setParagraph();
}

function blockFacts(node: PMNode, counts: BlockFacts['counts'], editedKnown: boolean): BlockFacts {
  const { tone, icon, title, align, fileId } = node.attrs;
  return { nodeType: node.type.name, level: blockLevel(node), text: node.textContent, tone, icon, title, align, fileId, checklist: node.attrs.checklist === true, counts, editedKnown };
}

function imageAction(editor: Editor, pos: number, id: string) {
  const { doc, schema } = editor.state;
  const node = doc.nodeAt(pos);
  if (!node || (node.type.name !== 'image' && node.type.name !== 'figure')) return;
  if (id === 'image:copy' || id === 'image:save') {
    const fileId = node.attrs.fileId;
    if (typeof fileId === 'string') void (id === 'image:copy' ? copyImageFile(fileId) : downloadFile(fileId));
    return;
  }
  const actions = {
    'image:align:left': 'left', 'image:align:center': 'center', 'image:align:right': 'right',
  } as const;
  const align = actions[id as keyof typeof actions];
  if (!align && id !== 'image:addCaption') return;
  const anchor = node.type === schema.nodes.figure ? pos + 1 : pos;
  editor.view.dispatch(editor.state.tr.setSelection(NodeSelection.create(doc, anchor)));
  if (align) editor.commands.setImageAlign(align);
  else editor.commands.addCaption();
  editor.view.focus();
}

export function imageMenuEntries(editor: Editor, pos: number): MenuEntry[] {
  const node = editor.state.doc.nodeAt(pos);
  if (!node || (node.type.name !== 'image' && node.type.name !== 'figure')) return [];
  const facts = blockFacts(node, { words: 0, characters: 0 }, false);
  // Removing file availability asks the same table for the shared alignment/caption group alone.
  const { entries } = blockMenu({ ...facts, fileId: null });
  const end = entries.findIndex((entry) => 'separator' in entry);
  return menuEntries(entries.slice(0, end + 1), (id) => imageAction(editor, pos, id), null);
}

function paintBlocks(editor: Editor, pos: number, range: BlockRange | null, mode: string, value: string) {
  const mark = editor.schema.marks[mode === 'text' ? 'textColor' : 'highlight'];
  if (!mark) return;
  const named = COLORS.find((color) => color === value);
  const from = range?.from ?? pos;
  const to = range?.to ?? (pos + (editor.state.doc.nodeAt(pos)?.nodeSize ?? 0));
  const tr = editor.state.tr.removeMark(from, to, mark);
  if (named) {
    tr.addMark(from, to, mark.create({ color: named }));
    setPreferences({ lastColor: { kind: mode === 'text' ? 'text' : 'bg', color: named } });
  }
  editor.view.dispatch(tr);
  editor.view.focus();
}

function calloutAction(editor: Editor, pos: number, id: string) {
  const update = (attrs: Record<string, string | null>) => {
    if (editor.isDestroyed) return;
    const node = editor.state.doc.nodeAt(pos);
    if (node?.type.name !== 'callout') return;
    const tr = editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...attrs });
    editor.view.dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve(pos + 1))));
  };
  switch (id) {
    case 'callout:changeIcon':
      openDialog({ kind: 'emoji', title: t('editor.calloutIcon'), current: editor.state.doc.nodeAt(pos)?.attrs.icon ?? null,
        onPick: (icon) => update({ icon }) });
      break;
    case 'callout:removeIcon': update({ icon: 'none' }); break;
    case 'callout:showIcon': update({ icon: null }); break;
    case 'callout:addTitle':
      update({ title: '' });
      requestAnimationFrame(() => {
        const element = editor.isDestroyed ? null : editor.view.nodeDOM(pos);
        if (element instanceof HTMLElement) element.querySelector<HTMLInputElement>('.callout-title')?.focus();
      });
      break;
    default: {
      const tone = id.slice('callout:tone:'.length);
      update({ tone, kind: tone });
    }
  }
}

// A menu that closes without an action leaves the block it picked with a node selection, and the next character typed
// would replace the whole block. The selection becomes a text selection instead: the one the page had before the menu,
// when that was inside the block, and otherwise the end of the block's text (beside the block when it has none).
function caretInBlock(editor: Editor, request: BlockMenuRequest): void {
  if (editor.isDestroyed) return;
  const { pos, before } = request;
  const { state } = editor;
  const { doc, selection } = state;
  const node = doc.nodeAt(pos);
  if (!node || !(selection instanceof NodeSelection) || selection.from !== pos) return;
  const end = pos + node.nodeSize;
  let target: Selection | null = null;
  if (before instanceof TextSelection && before.from >= pos && before.to <= end) {
    target = TextSelection.create(doc, before.anchor, before.head);
  } else {
    const last = Selection.findFrom(doc.resolve(end), -1, true);
    target = last && last.from > pos ? last : Selection.findFrom(doc.resolve(end), 1, true) ?? Selection.findFrom(doc.resolve(pos), -1, true);
  }
  if (target) editor.view.dispatch(state.tr.setSelection(target));
}

export function BlockMenu({ editor, request, pageTitle, updatedAt, onClose }: {
  editor: Editor; request: BlockMenuRequest; pageTitle: string; updatedAt: number | null; onClose: () => void;
}) {
  const { pos, rect } = request;
  const node = editor.state.doc.nodeAt(pos);
  if (!node) return null;
  const picked = selectedBlocks(editor.state);
  const range = picked && pos >= picked.from && pos < picked.to ? picked : null;
  const menu = blockMenu(blockFacts(node, blockCounts(editor, pos, range), updatedAt !== null));
  let acted = false;
  const handle = (id: string) => {
    acted = true;
    if (id.startsWith('turnInto:')) {
      const target = turnTargets().find(({ slashId }) => slashId === id.slice('turnInto:'.length))?.target;
      if (!target) return;
      if (range) {
        const starts: number[] = [];
        editor.state.doc.nodesBetween(range.from, range.to, (_block, start) => { starts.push(start); return false; });
        for (let i = starts.length - 1; i >= 0; i--) turnInto(editor, starts[i]!, target);
      } else turnInto(editor, pos, target);
      editor.view.focus();
      return;
    }
    if (id.startsWith('colour:')) {
      const [, kind, value] = id.split(':');
      paintBlocks(editor, pos, range, kind!, value!);
      return;
    }
    if (id.startsWith('callout:')) { calloutAction(editor, pos, id); return; }
    if (id.startsWith('image:')) { imageAction(editor, pos, id); return; }
    switch (id) {
      case 'copyLink': copyBlockLink(editor, pos, pageTitle); break;
      case 'duplicate': duplicateBlocks(editor, pos, range); break;
      case 'delete': deleteBlocks(editor, pos, range); break;
      case 'moveUp': case 'moveDown':
        moveBlock(editor.state, editor.view.dispatch, id === 'moveUp' ? -1 : 1);
        editor.view.focus();
        break;
    }
  };
  // The menu has focus while it is open. Handing focus back to the element that had it is not enough: the browser then
  // puts its caret at the start of the page and ProseMirror takes that for the selection. view.focus() writes
  // ProseMirror's own selection into the page first. An action runs right after the menu asks to close; when none has
  // by the end of that turn nothing was chosen, and the block is no longer left picked.
  const close = () => {
    editor.view.focus();
    onClose();
    queueMicrotask(() => { if (!acted) caretInBlock(editor, request); });
  };
  return <ActionMenu menu={menu} rect={rect} select={handle} updatedAt={updatedAt} onClose={close} />;
}

export function TableGripMenu({ editor, request, onClose }: { editor: Editor; request: TableMenuRequest; onClose: () => void }) {
  const { axis, index, rect, tablePos } = request;
  const shape = tableShape(editor.state, tablePos);
  if (!shape) return null;
  const menu = tableGripMenu(axis, index, shape.rows, shape.columns, shape.headerColumn);
  const handle = (id: string) => {
    const { state } = editor;
    const current = tableShape(state, tablePos);
    if (!current) return;
    const args = [state, tablePos, index] as const;
    const apply = {
      'row:insertAbove': () => insertRow(...args),
      'row:insertBelow': () => insertRow(state, tablePos, index + 1),
      'row:moveUp': () => moveRow(...args, index - 1),
      'row:moveDown': () => moveRow(...args, index + 1),
      'row:duplicate': () => duplicateRow(...args),
      'row:delete': () => deleteRow(...args),
      'column:insertLeft': () => insertColumn(...args),
      'column:insertRight': () => insertColumn(state, tablePos, index + 1),
      'column:moveLeft': () => moveColumn(...args, index - 1),
      'column:moveRight': () => moveColumn(...args, index + 1),
      'column:duplicate': () => duplicateColumn(...args),
      'column:delete': () => deleteColumn(...args),
      'column:headerColumn': () => setHeaderColumn(state, tablePos, !current.headerColumn),
    };
    const tr = apply[id as keyof typeof apply]?.();
    if (tr) {
      editor.view.dispatch(tr);
      editor.view.focus();
    }
  };
  // the caret was in the cell when the grip was pressed; as for the block menu, focus goes back through ProseMirror's own selection
  const close = () => { editor.view.focus(); onClose(); };
  return <ActionMenu menu={menu} rect={rect} select={handle} onClose={close} />;
}

export function changeCase(editor: Editor, change: (text: string) => string): void {
  const { doc, selection } = editor.state;
  const edits: { from: number; to: number; text: PMNode | null }[] = [];
  for (const { $from, $to } of selection.ranges) {
    if ($from.pos === $to.pos) continue;
    doc.nodesBetween($from.pos, $to.pos, (node, start) => {
      if (!node.text) return;
      const from = Math.max(start, $from.pos);
      const to = Math.min(start + node.nodeSize, $to.pos);
      const before = node.text.slice(from - start, to - start);
      const after = change(before);
      if (before !== after) edits.push({ from, to, text: after ? editor.schema.text(after, node.marks) : null });
    });
  }
  if (!edits.length) return;
  const tr = editor.state.tr;
  for (const { from, to, text } of edits.sort((a, b) => b.from - a.from)) {
    if (text) tr.replaceWith(from, to, text);
    else tr.delete(from, to);
  }
  if (selection instanceof TextSelection) {
    const dir = selection.anchor <= selection.head ? 1 : -1;
    tr.setSelection(TextSelection.create(tr.doc, tr.mapping.map(selection.anchor, -dir), tr.mapping.map(selection.head, dir)));
  }
  editor.view.dispatch(tr);
}

const localAddress = /^(?:file:|\/|\.{1,2}[\\/]|[a-z]:[\\/]|[^.?:#\\/]+[\\/])/i;
const externalAddress = /^(?:https?:|mailto:)/i;

export function normalizeHref(raw: string): string | null {
  const href = raw.trim();
  if (!href) return null;
  if (externalAddress.test(href) || localAddress.test(href) || pageOfHref(href)) return href;
  if (/^[a-z][\w+.-]*:/i.test(href)) return null;
  return /^[\w.-]+@[\w.-]+\.\w+$/.test(href) ? `mailto:${href}` : `https://${href}`;
}

export function openHref(href: string): void {
  const page = pageOfHref(href);
  if (page) getHost().openPage(page.id, null, page.anchor);
  else if (localAddress.test(href)) {
    const notFound = () => toast(t('editor.fileNotFound', { path: href }), { tone: 'error' });
    void openVaultLink(href, currentPagePath()).then((opened) => { if (!opened) notFound(); }, notFound);
  } else if (externalAddress.test(href)) getHost().openExternal(href);
}

function keepEditorFocus(event: MouseEvent) {
  event.preventDefault();
}

function Tool({ label, title = label, icon: Icon, pressed, run }: {
  label: string; title?: string; icon?: LucideIcon; pressed?: boolean; run: () => void;
}) {
  return <button type="button" className={`tool-button${pressed ? ' is-active' : ''}`}
    aria-label={label} title={title} aria-pressed={pressed} onMouseDown={keepEditorFocus} onClick={run}>
    {Icon && <Icon size={16} />}
  </button>;
}

function LinkForm({ editor, initial, onClose }: { editor: Editor; initial: string; onClose: () => void }) {
  const [value, setValue] = useState(initial);
  const [invalid, setInvalid] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => { input.current?.focus(); }, []);
  const close = () => { onClose(); editor.view.focus(); };
  return <form className="link-form" onSubmit={(event) => {
    event.preventDefault();
    const href = normalizeHref(value);
    if (value.trim() && href === null) { setInvalid(true); return; }
    if (href === null) editor.chain().extendMarkRange('link').unsetLink().run();
    else editor.chain().extendMarkRange('link').setLink({ href }).run();
    close();
  }} onKeyDown={(event) => {
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); close(); }
  }}>
    <input ref={input} className={`link-input${invalid ? ' is-invalid' : ''}`} value={value}
      aria-invalid={invalid || undefined} aria-label={t('editor.linkAddressAria')} placeholder={t('editor.linkPlaceholder')}
      onChange={(event) => { setValue(event.target.value); setInvalid(false); }} />
    <button className="link-apply" type="submit">{t('editor.apply')}</button>
  </form>;
}

function ColourPanel({ editor, onClose }: { editor: Editor; onClose: () => void }) {
  return <div className="color-panel">
    {(['text', 'bg'] as const).map((kind) => {
      const text = kind === 'text';
      const active = editor.getAttributes(text ? 'textColor' : 'highlight').color ?? null;
      const group = t(text ? 'editor.textColour' : 'editor.highlight');
      const clear = t(text ? 'editor.defaultTextColor' : 'editor.noHighlight');
      return <ReactFragment key={kind}>
        <span className="color-panel-label">{text ? t('slash.items.text.title') : group}</span>
        <div className="color-row" role="group" aria-label={group}>
          {[null, ...COLORS].map((color: ColorName | null) => {
            const name = color ? colorLabel(color) : undefined;
            const label = name ? t(text ? 'editor.colourText' : 'editor.colourHighlight', { colour: name }) : clear;
            const tone = color ? `${text ? 'text' : 'bg'}-${color}` : 'default';
            return <button type="button" key={tone} className={`color-dot ${tone}${active === color ? ' is-active' : ''}`}
              title={text ? name ?? clear : label} aria-label={label} onMouseDown={keepEditorFocus} onClick={() => {
                if (text) editor.commands.setTextColor(color);
                else editor.commands.setHighlightColor(color);
                if (color) setPreferences({ lastColor: { kind, color } });
                onClose();
                editor.view.focus();
              }}>{text ? 'A' : null}</button>;
          })}
        </div>
      </ReactFragment>;
    })}
  </div>;
}

const formattingVisible: BubbleMenuProps['shouldShow'] = ({ editor, state, element, view }) =>
  editor.isEditable && !nativeFormatBar() && (view.hasFocus() || element.contains(document.activeElement))
  && state.selection instanceof TextSelection && !state.selection.empty && !state.selection.$from.parent.type.spec.code;

// Opens the agent panel with the picked text beside the empty question; false when nothing is picked
export function askAboutSelection(editor: Editor): boolean {
  const { selection } = editor.state;
  if (selection.empty) return false;
  const text = editor.view.serializeForClipboard(selection.content()).text.trim();
  if (!text) return false;
  getHost().askAgent('', { selection: text });
  return true;
}

export function FormattingMenu({ editor }: { editor: Editor }) {
  const [panel, setPanel] = useState<'colour' | 'link' | null>(null);
  const delay = useRef<{ isBlocked: () => boolean } | null>(null);
  const shouldShow = useMemo<NonNullable<BubbleMenuProps['shouldShow']>>(
    () => (props) => !delay.current?.isBlocked() && !!formattingVisible?.(props), [],
  );
  useEffect(() => {
    const control = selectionToolbarDelay(editor.view.dom,
      () => editor.commands.setMeta('basa-formatting', 'hide'),
      () => {
        const { selection } = editor.state;
        if (editor.isEditable && !nativeFormatBar() && editor.view.hasFocus()
          && selection instanceof TextSelection && !selection.empty && !selection.$from.parent.type.spec.code) {
          editor.commands.setMeta('basa-formatting', 'show');
          editor.commands.setMeta('basa-formatting', 'updatePosition');
        }
      });
    delay.current = control;
    return () => { delay.current = null; control.destroy(); };
  }, [editor]);
  // Changing BubbleMenu options dispatches a transaction, which this component subscribes to.
  const options = useMemo(() => ({ placement: 'top' as const, offset: 6, onHide: () => setPanel(null) }), []);
  useEditorState({ editor, selector: ({ transactionNumber }) => transactionNumber });
  useEffect(() => {
    const dom = editor.view.dom;
    const edit = () => setPanel('link');
    dom.addEventListener('basa:edit-link', edit);
    return () => dom.removeEventListener('basa:edit-link', edit);
  }, [editor]);
  const close = () => setPanel(null);
  const mark = (name: string) => { editor.commands.toggleMark(name); editor.view.focus(); };
  const actions: Record<string, () => void> = {
    bold: () => mark('bold'), italic: () => mark('italic'), underline: () => mark('underline'),
    strike: () => mark('strike'), code: () => mark('code'), highlight: () => { editor.commands.toggleHighlight(); editor.view.focus(); },
    colour: () => setPanel('colour'), link: () => setPanel('link'),
    uppercase: () => changeCase(editor, (text) => text.toUpperCase()),
    lowercase: () => changeCase(editor, (text) => text.toLowerCase()),
  };
  const { $from } = editor.state.selection;
  return <BubbleMenu editor={editor} pluginKey="basa-formatting" shouldShow={shouldShow} updateDelay={0}
    options={options} className="toolbar popover" role="toolbar" aria-label={t('editor.formattingAria')}>
    {panel === 'link' ? <LinkForm editor={editor} initial={editor.getAttributes('link').href ?? ''} onClose={close} />
      : panel === 'colour' ? <ColourPanel editor={editor} onClose={close} />
      : inlineToolbar().map((entry, index) => {
        if ('divider' in entry) return <span className="toolbar-divider" key={`divider:${index}`} />;
        const { pressed } = entry;
        const label = labelText(entry.label);
        const title = entry.shortcut ? `${label} (${formatShortcut(entry.shortcut)})` : label;
        let active: boolean | undefined;
        let run = actions[entry.id];
        if (pressed && 'heading' in pressed) {
          active = ($from.parent.type.name === 'heading' || $from.parent.type.name === 'detailsSummary')
            && $from.parent.attrs.level === pressed.heading;
          run = () => { setHeading(editor, pressed.heading); editor.view.focus(); };
        } else if (pressed) active = editor.isActive(pressed.mark);
        return <Tool key={entry.id} label={label} title={title} icon={menuIcon(entry.icon)} pressed={active} run={run!} />;
      })}
    {panel === null && <>
      <span className="toolbar-divider" />
      <Tool label={t('editor.askAgent')} icon={Sparkles} run={() => { askAboutSelection(editor); }} />
    </>}
  </BubbleMenu>;
}

const linkVisible: BubbleMenuProps['shouldShow'] = ({ editor, state, element, view }) =>
  editor.isEditable && !pasteChoiceOpen(view) && (view.hasFocus() || element.contains(document.activeElement))
  && state.selection instanceof TextSelection && state.selection.empty && editor.isActive('link');

export function LinkMenu({ editor }: { editor: Editor }) {
  const [editing, setEditing] = useState(false);
  const options = useMemo(() => ({ placement: 'bottom' as const, offset: 6, onHide: () => setEditing(false) }), []);
  const href = useEditorState({ editor, selector: ({ editor: current }) => current.getAttributes('link').href as string | undefined });
  const close = () => setEditing(false);
  const actions = {
    open: () => { if (href) openHref(href); },
    copy: () => {
      if (!href) return;
      const failed = () => toast(t('editor.couldNotCopy'), { tone: 'error' });
      void copyText(href).then((copied) => { if (copied) toast(t('editor.linkCopied')); else failed(); }, failed);
    },
    edit: () => setEditing(true),
    remove: () => { editor.chain().extendMarkRange('link').unsetLink().run(); editor.view.focus(); },
  };
  return <BubbleMenu editor={editor} pluginKey="basa-link-preview" shouldShow={linkVisible} updateDelay={0}
    options={options} className="toolbar popover link-popover">
    {href && (editing ? <LinkForm editor={editor} initial={href} onClose={close} /> : linkMenu().map((entry) => {
      if (entry.id === 'preview') return <button key={entry.id} type="button" className="link-preview" title={href}
        onMouseDown={keepEditorFocus} onClick={actions.open}>{pageOfHref(href) ? t('editor.basaPage') : href.replace(/^https?:\/\//i, '')}</button>;
      return <Tool key={entry.id} label={labelText(entry.label)} icon={menuIcon(entry.icon)} run={actions[entry.id]} />;
    }))}
  </BubbleMenu>;
}
