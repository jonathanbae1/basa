// The ids of the blocks are worked out for every transaction, so a long page makes that work the cost of each key. It is
// done only for the blocks that need it; the ids it gives must still be those of the plain rule, which is kept here.
import { Schema } from '@tiptap/pm/model';
import type { Node as PMNode } from '@tiptap/pm/model';
import { EditorState, Plugin, PluginKey } from '@tiptap/pm/state';
import type { Transaction } from '@tiptap/pm/state';
import { describe, expect, it } from 'vitest';
import { IdSource, blockIds, createBlockIdentityPlugin } from './blockIdentity';

const schema = new Schema({
  nodes: {
    doc: { content: 'block+' },
    paragraph: { group: 'block', content: 'text*', toDOM: () => ['p', 0] },
    text: { group: 'inline' },
  },
});

// the rule as it was written first: where every old block lands is worked out for all of them
function plainMapBlockIds(tr: Transaction, oldDoc: PMNode, newDoc: PMNode, oldIds: readonly string[], source: IdSource, lastIdOf: WeakMap<PMNode, string>): string[] {
  const indexOfBlockAt = (doc: PMNode, pos: number): number => {
    let offset = 0;
    for (let i = 0; i < doc.childCount; i++) {
      const end = offset + doc.child(i).nodeSize;
      if (pos < end) return i;
      offset = end;
    }
    return doc.childCount - 1;
  };
  const result: Array<string | null> = new Array<string | null>(newDoc.childCount).fill(null);
  const used = new Set<string>();
  const candidates = new Map<PMNode, number[]>();
  newDoc.forEach((node, _offset, index) => {
    const list = candidates.get(node);
    if (list) list.push(index);
    else candidates.set(node, [index]);
  });
  const landing: number[] = [];
  let offset = 0;
  oldDoc.forEach((node) => {
    landing.push(indexOfBlockAt(newDoc, tr.mapping.map(offset + 1, node.content.size === 0 ? -1 : 1)));
    offset += node.nodeSize;
  });
  const claim = (index: number, id: string): void => {
    result[index] = id;
    used.add(id);
  };
  oldDoc.forEach((node, _offset, i) => {
    const list = candidates.get(node);
    if (!list) return;
    const free = list.filter((index) => result[index] === null);
    const pick = free.includes(landing[i]!) ? landing[i]! : free[0];
    if (pick !== undefined) claim(pick, oldIds[i]!);
  });
  oldDoc.forEach((node, _offset, i) => {
    if (used.has(oldIds[i]!)) return;
    const index = landing[i]!;
    if (result[index] === null && !candidates.has(node)) claim(index, oldIds[i]!);
  });
  const oldIdSet = new Set(oldIds);
  newDoc.forEach((node, _offset, index) => {
    if (result[index] !== null) return;
    const earlier = lastIdOf.get(node);
    if (earlier !== undefined && !used.has(earlier) && !oldIdSet.has(earlier)) claim(index, earlier);
    else claim(index, source.next());
  });
  return result as string[];
}

const plainKey = new PluginKey<string[]>('plainIds');

function plainPlugin(source: IdSource): Plugin<string[]> {
  const lastIdOf = new WeakMap<PMNode, string>();
  const remember = (doc: PMNode, ids: readonly string[]) => doc.forEach((node, _offset, index) => lastIdOf.set(node, ids[index]!));
  return new Plugin<string[]>({
    key: plainKey,
    state: {
      init(_config, state) {
        const ids = source.restart(state.doc.childCount);
        remember(state.doc, ids);
        return ids;
      },
      apply(tr, ids, oldState, newState) {
        if (!tr.docChanged) return ids;
        const next = plainMapBlockIds(tr, oldState.doc, newState.doc, ids, source, lastIdOf);
        remember(newState.doc, next);
        return next;
      },
    },
  });
}

const paragraph = (text: string) => schema.node('paragraph', null, text ? [schema.text(text)] : []);

function start(blocks: number): EditorState {
  const doc = schema.node('doc', null, Array.from({ length: blocks }, (_, i) => paragraph(i % 7 === 3 ? '' : `block ${i}`)));
  return EditorState.create({ doc, plugins: [createBlockIdentityPlugin(new IdSource(1)), plainPlugin(new IdSource(1))] });
}

function random(seed: number): () => number {
  let value = seed;
  return () => {
    value = (value * 1664525 + 1013904223) % 4294967296;
    return value / 4294967296;
  };
}

// an edit of any kind the page sees: typing, a split or a join, a block taken out and put elsewhere or copied, whole
// blocks deleted, and a replacement of several blocks by the same ones
function edit(state: EditorState, next: () => number, taken: PMNode[]): Transaction {
  const { doc } = state;
  const index = () => Math.floor(next() * doc.childCount);
  const startOf = (i: number) => {
    let pos = 0;
    for (let k = 0; k < i; k++) pos += doc.child(k).nodeSize;
    return pos;
  };
  const inside = (i: number) => startOf(i) + 1 + Math.floor(next() * (doc.child(i).content.size + 1));
  const tr = state.tr;
  const kind = Math.floor(next() * 9);
  const i = index();
  if (kind === 0) return tr.insertText('x', inside(i));
  if (kind === 1) return tr.split(inside(i));
  if (kind === 2 && i + 1 < doc.childCount) return tr.join(startOf(i + 1));
  if (kind === 3 && doc.childCount > 1) {
    taken.push(doc.child(i));
    return tr.delete(startOf(i), startOf(i) + doc.child(i).nodeSize);
  }
  if (kind === 4) return tr.insert(startOf(index()), taken.length ? taken[Math.floor(next() * taken.length)]! : paragraph('new'));
  if (kind === 5 && doc.childCount > 1) {
    const node = doc.child(i);
    const target = startOf(index());
    const from = startOf(i);
    return tr.delete(from, from + node.nodeSize).insert(tr.mapping.map(target), node);
  }
  if (kind === 6) return tr.insert(startOf(i), doc.child(i));
  if (kind === 7) {
    const j = index();
    const [from, to] = [startOf(Math.min(i, j)), startOf(Math.max(i, j)) + doc.child(Math.max(i, j)).nodeSize];
    return tr.replace(from, to, doc.slice(from, to));
  }
  const j = index();
  return tr.delete(inside(Math.min(i, j)), inside(Math.max(i, j)));
}

describe('the ids of the blocks through a long run of edits', () => {
  it.each([1, 2, 3, 4, 5, 6, 7, 8])('are those of the plain rule (seed %i)', (seed) => {
    const next = random(seed);
    let state = start(40);
    const taken: PMNode[] = [];
    for (let step = 0; step < 300; step++) {
      let tr: Transaction;
      try {
        tr = edit(state, next, taken);
      } catch {
        continue;
      }
      if (!tr.docChanged) continue;
      state = state.apply(tr);
      expect(blockIds(state), `seed ${seed}, step ${step}`).toEqual(plainKey.getState(state));
      expect(new Set(blockIds(state)).size).toBe(state.doc.childCount);
    }
  });
});
