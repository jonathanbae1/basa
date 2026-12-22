import type { Node as ProseNode } from '@tiptap/pm/model';
import type { Transaction } from '@tiptap/pm/state';
import { AddMarkStep, AttrStep, RemoveMarkStep, ReplaceStep } from '@tiptap/pm/transform';
import type { Step } from '@tiptap/pm/transform';
import { DecorationSet } from '@tiptap/pm/view';
import type { Decoration } from '@tiptap/pm/view';

// The common typing path. An empty slice can also delete blocks, so check
// that both ends of the replacement belong to the same text block.
export function inlineEdit(tr: Transaction): ReplaceStep | null {
  const step = tr.steps[0];
  if (tr.steps.length !== 1 || !(step instanceof ReplaceStep) || !keepsBlocks(step)) return null;
  const start = tr.before.resolve(step.from);
  return start.parent.isTextblock && step.to <= start.end() ? step : null;
}

export function textblockAround(doc: ProseNode, pos: number): [number, number] | null {
  const $pos = doc.resolve(pos);
  return $pos.parent.isTextblock ? [$pos.start(), $pos.end()] : null;
}

// The span of the new document that a transaction changed, or null when it changed nothing. Two things are put together:
// where the two documents differ (which sees a change of attributes, that leaves no range in the steps) and where the steps
// wrote (which sees a block taken out and put back as it was, that leaves no difference between the documents). Outside
// the span the nodes are the ones the old document had, at the same place or shifted by the size of the change.
export function changedSpan(tr: Transaction, before: ProseNode, after: ProseNode): { from: number; to: number } | null {
  const edit = inlineEdit(tr);
  if (edit) return { from: edit.from, to: edit.from + edit.slice.size };
  let from = Infinity;
  let to = -Infinity;
  const start = before.content.findDiffStart(after.content);
  if (start !== null) {
    const end = before.content.findDiffEnd(after.content)!;
    // the end of the difference cannot lie before its start: the text a deletion left is the same on both sides of it
    from = start;
    to = Math.max(start, end.b);
  }
  tr.mapping.maps.forEach((map, index) => {
    const later = tr.mapping.slice(index + 1);
    map.forEach((_oldStart, _oldEnd, newStart, newEnd) => {
      from = Math.min(from, later.map(newStart, -1));
      to = Math.max(to, later.map(newEnd, 1));
    });
  });
  if (from > to) return null;
  const size = after.content.size;
  return { from: Math.min(from, size), to: Math.min(to, size) };
}

// whether a step leaves the blocks of the document as they are: it changes attributes or marks, or puts in or takes out text
// and other inline content
function keepsBlocks(step: Step): boolean {
  if (step instanceof ReplaceStep) {
    const { slice } = step;
    let inline = true;
    slice.content.forEach((node) => { if (!node.isInline) inline = false; });
    return slice.openStart === 0 && slice.openEnd === 0 && inline;
  }
  return step instanceof AttrStep || step instanceof AddMarkStep || step instanceof RemoveMarkStep;
}

// A decoration set kept through an edit: what is outside the changed span is moved along with the text, and only the
// decorations in the span are built again, by `build`. This is for decorations that belong to a unit of the document (a
// to-do, a line of text) and lie inside it. `unitAround` gives the unit a position is in, from its start to its end, or
// null when it is in none: each end of the span is moved out to the edge of its unit, so that every unit is rebuilt whole
// or not at all, and no decoration of a unit that changed is left behind.
export function remapDecorations(
  set: DecorationSet,
  tr: Transaction,
  before: ProseNode,
  after: ProseNode,
  unitAround: (doc: ProseNode, pos: number) => [number, number] | null,
  build: (from: number, to: number) => Decoration[],
): DecorationSet {
  // an edit that puts blocks in or wraps them maps a decoration across a boundary that was not there, and ProseMirror cannot
  // take such a decoration out of a set again: such an edit draws the whole document anew
  if (!tr.steps.every(keepsBlocks)) return DecorationSet.create(after, build(0, after.content.size));
  const span = changedSpan(tr, before, after);
  if (!span) return set;
  const from = Math.min(span.from, unitAround(after, span.from)?.[0] ?? span.from);
  const to = Math.max(span.to, unitAround(after, span.to)?.[1] ?? span.to);
  const mapped = set.map(tr.mapping, after);
  return mapped.remove(mapped.find(from, to)).add(after, build(from, to));
}
