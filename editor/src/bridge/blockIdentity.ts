// Block identity prototype. Every top-level block of the page gets an id that lives only
// as long as the loaded page. A ProseMirror plugin keeps the ids in step with the document through every
// transaction, so a write can name the blocks that changed and leave the rest out.
//
// How an id follows a block (applied in this order, for each block of the old document):
//   1. the same node object appears in the new document. ProseMirror shares the objects of blocks a step
//      did not touch, and a move (delete + insert of the same node) keeps the object, so an unchanged,
//      shifted or moved block keeps its id. If one object now appears twice (a duplicate), the copy at the
//      mapped position keeps the id, the other copy is new.
//   2. otherwise the block was edited. Its first inner position is mapped through the transaction; the new
//      block it lands in takes the id. Two old blocks landing in one new block (a join) leave the id to the
//      upper one. One old block spread over two new blocks (a split) leaves it to the first half, the half
//      that holds the start of the old text (a split at the very start of a block leaves it to the lower
//      half, which holds the old text).
//   3. otherwise the node object is one an earlier state held (undo puts back the very node it removed), so
//      it gets the id it had, unless that id is in use.
//   4. otherwise the block is new and takes a fresh id.
import { Plugin, PluginKey } from '@tiptap/pm/state';
import type { EditorState, Transaction } from '@tiptap/pm/state';
import type { Node as PMNode } from '@tiptap/pm/model';

export interface BlockIds {
  // parallel to the children of the document
  readonly ids: readonly string[];
}

export const blockIdentityKey = new PluginKey<BlockIds>('blockIdentity');

// set on a transaction to replace every id, used when a page is put into the editor and when a patch from
// the host names the ids of the blocks it inserts
const RESET = 'blockIdentityReset';

// ids an earlier state gave to node objects, so undo can bring an id back with its node
const lastIdOf = new WeakMap<PMNode, string>();

export class IdSource {
  private counter = 0;
  constructor(public generation: number) {}

  next(): string {
    return `b${this.generation}-${this.counter++}`;
  }

  // the ids a freshly loaded page starts with: b<generation>-0, b<generation>-1, ... in document order.
  // the host can work them out from the order of the blocks it sent, so no id list crosses the bridge
  restart(count: number): string[] {
    this.counter = 0;
    return Array.from({ length: count }, () => this.next());
  }
}

function indexOfBlockAt(doc: PMNode, pos: number): number {
  // the top-level block holding pos; pos between two blocks belongs to the one after it
  let offset = 0;
  for (let i = 0; i < doc.childCount; i++) {
    const end = offset + doc.child(i).nodeSize;
    if (pos < end) return i;
    offset = end;
  }
  return doc.childCount - 1;
}

export function mapBlockIds(
  tr: Transaction,
  oldDoc: PMNode,
  newDoc: PMNode,
  oldIds: readonly string[],
  source: IdSource,
): string[] {
  const result: Array<string | null> = new Array<string | null>(newDoc.childCount).fill(null);
  const used = new Set<string>();

  const candidates = new Map<PMNode, number[]>();
  newDoc.forEach((node, _offset, index) => {
    const list = candidates.get(node);
    if (list) list.push(index);
    else candidates.set(node, [index]);
  });

  // where each old block lands, by its first inner position (see the header for the split rules)
  // (a block removed whole lands on a neighbour that already has an id, so it gets nothing in pass 2)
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

  // 1. the same node object
  oldDoc.forEach((node, _offset, i) => {
    const list = candidates.get(node);
    if (!list) return;
    const free = list.filter((index) => result[index] === null);
    const pick = free.includes(landing[i]!) ? landing[i]! : free[0];
    if (pick !== undefined) claim(pick, oldIds[i]!);
  });
  // 2. an edited block, by position
  oldDoc.forEach((node, _offset, i) => {
    if (used.has(oldIds[i]!)) return;
    const index = landing[i]!;
    if (result[index] === null && !candidates.has(node)) claim(index, oldIds[i]!);
  });
  // 3. a node an earlier state held, 4. a new block
  const oldIdSet = new Set(oldIds);
  newDoc.forEach((node, _offset, index) => {
    if (result[index] !== null) return;
    const earlier = lastIdOf.get(node);
    if (earlier !== undefined && !used.has(earlier) && !oldIdSet.has(earlier)) claim(index, earlier);
    else claim(index, source.next());
  });
  return result as string[];
}

function remember(doc: PMNode, ids: readonly string[]): void {
  doc.forEach((node, _offset, index) => lastIdOf.set(node, ids[index]!));
}

export function createBlockIdentityPlugin(source: IdSource): Plugin<BlockIds> {
  return new Plugin<BlockIds>({
    key: blockIdentityKey,
    state: {
      init(_config, state) {
        const ids = source.restart(state.doc.childCount);
        remember(state.doc, ids);
        return { ids };
      },
      apply(tr, value, oldState, newState) {
        const reset = tr.getMeta(RESET) as string[] | undefined;
        if (reset) {
          if (reset.length !== newState.doc.childCount) throw new Error('block identity reset has the wrong length');
          remember(newState.doc, reset);
          return { ids: reset };
        }
        if (!tr.docChanged) return value;
        const ids = mapBlockIds(tr, oldState.doc, newState.doc, value.ids, source);
        remember(newState.doc, ids);
        return { ids };
      },
    },
  });
}

export function blockIds(state: EditorState): readonly string[] {
  const value = blockIdentityKey.getState(state);
  if (!value) throw new Error('the block identity plugin is not installed');
  return value.ids;
}

// a transaction that gives every top-level block the id in `ids`, without touching the document
export function resetBlockIds(state: EditorState, ids: string[]): Transaction {
  return withBlockIds(state.tr, ids);
}

// makes `tr` leave the blocks of its resulting document with exactly these ids (one per top-level block)
export function withBlockIds(tr: Transaction, ids: string[]): Transaction {
  return tr.setMeta(RESET, ids);
}

// the empty line the editor keeps after a list or table that ends a page is not part of the page
export function savedBlockCount(doc: PMNode): number {
  let count = doc.childCount;
  while (count > 0 && doc.child(count - 1).type.name === 'paragraph' && doc.child(count - 1).content.size === 0)
    count--;
  return count;
}

// the attributes of the document node (`definitions` of footnotes and references) as a write carries them:
// the ones that are set
export type DocAttrs = Record<string, unknown>;

export function docAttrsOf(doc: PMNode): DocAttrs {
  const attrs: DocAttrs = {};
  for (const [name, value] of Object.entries(doc.attrs)) if (value !== null && value !== undefined) attrs[name] = value;
  return attrs;
}

export function sameAttrs(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const keysA = Object.keys(a);
  const keysB = Object.keys(b);
  if (keysA.length !== keysB.length) return false;
  return keysA.every((key) => key in b && sameAttrs((a as Record<string, unknown>)[key], (b as Record<string, unknown>)[key]));
}

// the top-level blocks as a write sees them: ids and nodes, trailing empty lines left out, and the document
// attributes (review R2)
export interface BlockSnapshot {
  ids: string[];
  nodes: PMNode[];
  attrs: DocAttrs;
}

export function snapshotBlocks(state: EditorState): BlockSnapshot {
  const ids = blockIds(state);
  const count = savedBlockCount(state.doc);
  const nodes: PMNode[] = [];
  for (let i = 0; i < count; i++) nodes.push(state.doc.child(i));
  return { ids: ids.slice(0, count), nodes, attrs: docAttrsOf(state.doc) };
}

export interface BlockDiff {
  // blocks to send: new ids and blocks whose content differs from the baseline
  changed: Array<{ id: string; node: PMNode }>;
  // present when the sequence of ids differs from the baseline (insert, delete, move)
  order: string[] | null;
  // the complete document attributes, present when they differ from the baseline
  attrs: DocAttrs | null;
}

export function diffBlocks(base: BlockSnapshot, current: BlockSnapshot): BlockDiff {
  const baseNodes = new Map<string, PMNode>();
  base.ids.forEach((id, i) => baseNodes.set(id, base.nodes[i]!));
  const changed: BlockDiff['changed'] = [];
  current.ids.forEach((id, i) => {
    const node = current.nodes[i]!;
    const before = baseNodes.get(id);
    if (before === undefined || (before !== node && !before.eq(node))) changed.push({ id, node });
  });
  const sameOrder = base.ids.length === current.ids.length && base.ids.every((id, i) => id === current.ids[i]);
  return { changed, order: sameOrder ? null : [...current.ids], attrs: sameAttrs(base.attrs, current.attrs) ? null : current.attrs };
}

export function isClean(diff: BlockDiff): boolean {
  return diff.changed.length === 0 && diff.order === null && diff.attrs === null;
}
