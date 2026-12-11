import { Extension } from '@tiptap/core';
import type { Editor } from '@tiptap/core';
import { Fragment, Slice } from '@tiptap/pm/model';
import type { Node as PMNode, NodeType, ResolvedPos } from '@tiptap/pm/model';
import { NodeSelection, Selection, TextSelection } from '@tiptap/pm/state';
import type { EditorState, Transaction } from '@tiptap/pm/state';
import { ReplaceAroundStep } from '@tiptap/pm/transform';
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

// ProseMirror's sinkListItem wraps the indented items in a new list of the parent's node type and drops its attributes, so
// an indented checklist item would become a to-do. Tab on a checklist item that gets a new list under the item above it
// makes that list a checklist too, in the one step sinkListItem takes. An item that joins the list already under the item
// above it takes that list's kind, as before: there this does nothing and Tab falls through to sinkListItem.
function sinkChecklistItem(state: EditorState, tr: Transaction): boolean {
  const { $from, $to } = tr.selection;
  const item = state.schema.nodes.taskItem;
  const range = item && $from.blockRange($to, (node) => node.childCount > 0 && node.firstChild!.type === item);
  if (!range || range.startIndex === 0) return false;
  const { parent } = range;
  if (parent.type.name !== 'taskList' || !parent.attrs.checklist) return false;
  const above = parent.child(range.startIndex - 1);
  if (above.type !== item || above.lastChild?.type === parent.type) return false;
  const nested = Fragment.from(item.create(null, Fragment.from(parent.type.create({ checklist: true }))));
  tr.step(new ReplaceAroundStep(range.start - 1, range.end, range.start, range.end, new Slice(nested, 1, 0), 1, true));
  tr.scrollIntoView();
  return true;
}

export const IndentChecklist = Extension.create({
  name: 'indentChecklist',
  priority: 200,
  addKeyboardShortcuts() {
    return {
      Tab: () => this.editor.isEditable && !this.editor.view.composing
        && this.editor.commands.command(({ state, tr }) => sinkChecklistItem(state, tr)),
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
