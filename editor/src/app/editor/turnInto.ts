import { Extension } from '@tiptap/core';
import type { Editor } from '@tiptap/core';
import { Fragment, Slice } from '@tiptap/pm/model';
import type { Node as PMNode, NodeType, ResolvedPos } from '@tiptap/pm/model';
import { NodeSelection, Selection, TextSelection } from '@tiptap/pm/state';
import type { EditorState, Transaction } from '@tiptap/pm/state';
import { ReplaceAroundStep } from '@tiptap/pm/transform';
import { liftListItem } from '@tiptap/pm/schema-list';
import type { TurnTarget } from '../../core/loader';

export type { TurnTarget } from '../../core/loader';

function isItem(node: PMNode | null): node is PMNode {
  return node?.type.name === 'listItem' || node?.type.name === 'taskItem';
}

// the kind of a list as Turn into names it: a taskList that is a checklist is `checklist`, a to-do list `taskList`
export function listKind(list: PMNode): string {
  return list.type.name === 'taskList' && list.attrs.checklist ? 'checklist' : list.type.name;
}

export function listItemAtCursor(editor: Editor): number | null {
  const { selection } = editor.state;
  if (selection instanceof NodeSelection && isItem(selection.node)) return selection.from;
  const { $from } = selection;
  for (let depth = $from.depth; depth > 0; depth--) {
    if (isItem($from.node(depth))) return $from.before(depth);
  }
  return null;
}

export function lineContent(type: NodeType, line: PMNode): Fragment {
  const { content } = line;
  if (type.validContent(content)) return content;
  let match = type.contentMatch;
  const accepted: PMNode[] = [];
  content.forEach((child) => {
    const next = match.matchType(child.type);
    if (!next) return;
    const marks = type.allowedMarks(child.marks);
    accepted.push(marks === child.marks ? child : child.mark(marks));
    match = next;
  });
  return Fragment.fromArray(accepted);
}

type Item = { list: PMNode; index: number; item: PMNode; listStart: number; pos: number };

function atItem($pos: ResolvedPos, item: PMNode): Item {
  return { list: $pos.parent, index: $pos.index(), item, listStart: $pos.before(), pos: $pos.pos };
}

function replaceItem(tr: Transaction, at: Item, middle: PMNode[], prefix: PMNode[] = [], suffix: PMNode[] = []): number | null {
  const { list, listStart, item, pos } = at;
  const before = list.content.cut(0, pos - listStart - 1).append(Fragment.fromArray(prefix));
  const after = Fragment.fromArray(suffix).append(list.content.cut(pos + item.nodeSize - listStart - 1));
  const left = before.size ? list.copy(before) : null;
  const right = after.size ? list.copy(after) : null;
  const result = Fragment.fromArray([...(left ? [left] : []), ...middle, ...(right ? [right] : [])]);
  const $list = tr.doc.resolve(listStart);
  if (!$list.parent.canReplace($list.index(), $list.index() + 1, result)) return null;
  tr.replaceWith(listStart, listStart + list.nodeSize, result);
  return listStart + (left?.nodeSize ?? 0);
}

export function turnListItem(editor: Editor, pos: number, target: TurnTarget): boolean {
  const { state, view } = editor;
  const { schema, tr } = state;
  const $pos = state.doc.resolve(pos);
  const item = $pos.nodeAfter;
  if (!isItem(item) || !$pos.depth) return false;
  const at = atItem($pos, item);
  const { kind } = target;
  const { nodes } = schema;
  let caret: number | null;

  if (kind === 'taskList' || kind === 'checklist' || kind === 'bulletList' || kind === 'orderedList') {
    const task = kind === 'taskList' || kind === 'checklist';
    const itemType = task ? nodes.taskItem : nodes.listItem;
    const listType = nodes[task ? 'taskList' : kind];
    if (!listType || !itemType || !itemType.validContent(item.content)) return false;
    // a to-do and a checklist item are the same node: it keeps its box, its custom state and its id
    const attrs = !task ? null : item.type === itemType ? item.attrs : { checked: item.attrs.checked === true };
    const changed = itemType.create(attrs, item.content);
    if (listKind(at.list) === kind) {
      tr.replaceWith(pos, pos + item.nodeSize, changed);
      caret = pos + 2;
    } else {
      const start = replaceItem(tr, at, [listType.create(kind === 'checklist' ? { checklist: true } : null, changed)]);
      caret = start === null ? null : start + 3;
    }
  } else {
    const line = item.firstChild!;
    const paragraph = nodes.paragraph!;
    const tail = item.content.cut(line.nodeSize);
    let changed: PMNode;
    let extraDepth = 0;
    switch (kind) {
      case 'paragraph':
        changed = paragraph.create(null, line.content);
        break;
      case 'heading':
        if (!nodes.heading) return false;
        changed = nodes.heading.create({ level: target.level }, line.content);
        break;
      case 'blockquote':
        if (!nodes.blockquote) return false;
        changed = nodes.blockquote.create(null, paragraph.create(null, line.content));
        extraDepth = 1;
        break;
      case 'codeBlock': {
        if (!nodes.codeBlock) return false;
        const text = line.textBetween(0, line.content.size, '', '');
        changed = nodes.codeBlock.create(null, text ? schema.text(text) : null);
        break;
      }
      case 'toggle': {
        const { details, detailsSummary, detailsContent } = nodes;
        if (!details || !detailsSummary || !detailsContent) return false;
        changed = details.create({ open: true }, [
          detailsSummary.create({ level: target.level ?? null }, lineContent(detailsSummary, line)),
          detailsContent.create(null, tail.size ? tail : paragraph.create()),
        ]);
        extraDepth = 1;
        break;
      }
    }
    const replacement = [changed];
    if (kind !== 'toggle') tail.forEach((child) => replacement.push(child));
    const start = replaceItem(tr, at, replacement);
    caret = start === null ? null : start + 1 + extraDepth;
  }
  if (caret === null) return false;
  view.dispatch(tr.setSelection(Selection.near(tr.doc.resolve(caret), 1)).scrollIntoView());
  return true;
}

function editLine(editor: Editor, key: 'Enter' | 'Backspace' | 'Delete'): boolean {
  if (!editor.isEditable || editor.view.composing) return false;
  const { doc, selection, tr, schema } = editor.state;
  if (!(selection instanceof TextSelection) || !selection.empty) return false;
  const { $from } = selection;
  if ($from.depth < 3 || $from.parent.type !== schema.nodes.paragraph) return false;
  const depth = $from.depth - 1;
  const item = $from.node(depth);
  if (!isItem(item)) return false;
  const at = atItem(doc.resolve($from.before(depth)), item);
  const index = $from.index(depth);
  const line = $from.parent;
  const lastLine = index === item.childCount - 1;
  const next = at.list.maybeChild(at.index + 1);
  const pos = $from.pos;
  const lineStart = $from.before();
  let caret = pos;

  if (key === 'Delete') {
    if (!lastLine || $from.parentOffset !== line.content.size || !next?.firstChild?.isTextblock) return false;
    const joined = line.content.append(next.firstChild.content);
    if (!line.type.validContent(joined)) return false;
    const contents = item.content.cut(0, lineStart - at.pos - 1)
      .append(Fragment.from(line.copy(joined))).append(next.content.cut(next.firstChild.nodeSize));
    if (!item.type.validContent(contents)) return false;
    tr.replaceWith(at.pos, at.pos + item.nodeSize + next.nodeSize, item.copy(contents));
  } else {
    if (index === 0 || (key === 'Backspace' && $from.parentOffset !== 0)) return false;
    if (key === 'Enter' && (line.content.size > 0 || !lastLine || next)) {
      tr.split(pos);
      caret += 2;
    } else {
      const offset = lineStart - at.pos - 1;
      const before = item.copy(item.content.cut(0, offset));
      const tail = item.content.cut(offset + line.nodeSize);
      const after = tail.size ? [item.copy(tail.firstChild?.type === schema.nodes.paragraph
        ? tail : Fragment.from(schema.nodes.paragraph!.create()).append(tail))] : [];
      const start = replaceItem(tr, at, [line], [before], after);
      if (start === null) return false;
      caret = start + 1;
    }
  }
  editor.view.dispatch(tr.setSelection(TextSelection.create(tr.doc, caret)).scrollIntoView());
  return true;
}

export const IndentedLines = Extension.create({
  name: 'indentedLines',
  priority: 200,
  addKeyboardShortcuts() {
    return {
      Enter: () => editLine(this.editor, 'Enter'),
      Backspace: () => editLine(this.editor, 'Backspace'),
      Delete: () => editLine(this.editor, 'Delete'),
    };
  },
});

// ProseMirror's sinkListItem wraps the indented items in a new list of the parent's node type and drops its attributes, and
// joins them to a list already under the item above whatever that list's kind: a checklist item would become a to-do, or
// a to-do a checklist item. Tab on a to-do or checklist item therefore makes the new list itself, of the items' own kind,
// as the last child of the item above, beside a nested list of the other kind if there is one (in Markdown a change of
// bullet starts a new list). Only when the item above already ends in a list of the same kind does Tab fall through to
// sinkListItem, which joins that list.
function sinkTaskItem(state: EditorState, tr: Transaction): boolean {
  const { $from, $to } = tr.selection;
  const item = state.schema.nodes.taskItem;
  const range = item && $from.blockRange($to, (node) => node.childCount > 0 && node.firstChild!.type === item);
  if (!range || range.startIndex === 0) return false;
  const { parent } = range;
  if (parent.type.name !== 'taskList') return false;
  const above = parent.child(range.startIndex - 1);
  if (above.type !== item) return false;
  const checklist = Boolean(parent.attrs.checklist);
  const last = above.lastChild;
  if (last?.type === parent.type && Boolean(last.attrs.checklist) === checklist) return false;
  const list = parent.type.create(checklist ? { checklist: true } : null);
  const nested = Fragment.from(item.create(null, Fragment.from(list)));
  tr.step(new ReplaceAroundStep(range.start - 1, range.end, range.start, range.end, new Slice(nested, 1, 0), 1, true));
  tr.scrollIntoView();
  return true;
}

// Shift-Tab lifts items into the list around their own (ProseMirror's liftListItem), where they take that list's kind. When
// that list is of the other kind, the lifted items are split off into a list of their own kind between its two halves, so an
// outdented checklist item stays a checklist item and an outdented to-do a to-do.
function liftTaskItem(editor: Editor): boolean {
  const { state } = editor;
  const item = state.schema.nodes.taskItem;
  if (!item) return false;
  const { $from, $to } = state.selection;
  const range = $from.blockRange($to, (node) => node.childCount > 0 && node.firstChild!.type === item);
  if (!range || range.depth < 2) return false;
  const inner = range.parent;
  const outer = $from.node(range.depth - 2);
  if (inner.type.name !== 'taskList' || $from.node(range.depth - 1).type !== item || outer.type !== inner.type) return false;
  const checklist = Boolean(inner.attrs.checklist);
  if (Boolean(outer.attrs.checklist) === checklist) return false;
  const count = range.endIndex - range.startIndex;
  let tr: Transaction | undefined;
  if (!liftListItem(item)(state, (lifted) => { tr = lifted; }) || !tr) return false;
  const done: Transaction = tr;
  // the selection is in the first lifted item, now a child of the outer list
  const $at = done.selection.$from;
  let depth = $at.depth;
  while (depth > 0 && $at.node(depth).type !== item) depth -= 1;
  const listDepth = depth - 1;
  const list = $at.node(listDepth);
  const first = $at.index(listDepth);
  const last = first + count;
  let before = 0;
  let after = 0;
  list.forEach((_child, offset, index) => {
    if (index === first) before = $at.start(listDepth) + offset;
    if (index === last) after = $at.start(listDepth) + offset;
  });
  if (last < list.childCount) done.split(after, 1);
  let lifted = $at.before(listDepth);
  if (first > 0) {
    done.split(before, 1);
    lifted = before + 1;
  }
  done.setNodeMarkup(lifted, undefined, { ...list.attrs, checklist: checklist ? true : null });
  editor.view.dispatch(done.scrollIntoView());
  return true;
}

// the list item the caret is in, the innermost when lists are nested
function itemAtCaret(editor: Editor): string | null {
  const { $from } = editor.state.selection;
  for (let depth = $from.depth; depth > 0; depth -= 1) {
    if (isItem($from.node(depth))) return $from.node(depth).type.name;
  }
  return null;
}

// Tab and Shift-Tab on a list item, for the phone's Indent and Outdent buttons. They run here rather than through Tiptap's
// keyboardShortcut command, which replays only the steps of what it captured: it drops the selection the outdent sets and
// maps each later step through the earlier ones again.
export function indentListItem(editor: Editor): boolean {
  if (editor.commands.command(({ state, tr }) => sinkTaskItem(state, tr))) return true;
  const name = itemAtCaret(editor);
  return name !== null && editor.commands.sinkListItem(name);
}

export function outdentListItem(editor: Editor): boolean {
  if (liftTaskItem(editor)) return true;
  const name = itemAtCaret(editor);
  return name !== null && editor.commands.liftListItem(name);
}

export const IndentTaskItem = Extension.create({
  name: 'indentTaskItem',
  priority: 200,
  addKeyboardShortcuts() {
    return {
      Tab: () => this.editor.isEditable && !this.editor.view.composing
        && this.editor.commands.command(({ state, tr }) => sinkTaskItem(state, tr)),
      'Shift-Tab': () => this.editor.isEditable && !this.editor.view.composing && liftTaskItem(this.editor),
    };
  },
});

export const KeepTab = Extension.create({
  name: 'keepTab',
  priority: 10,
  addKeyboardShortcuts() {
    const editable = () => this.editor.isEditable;
    return { Tab: editable, 'Shift-Tab': editable };
  },
});
