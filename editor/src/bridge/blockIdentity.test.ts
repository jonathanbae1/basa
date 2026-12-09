// @vitest-environment happy-dom
import { Fragment, Slice } from '@tiptap/pm/model';
import { NodeSelection, TextSelection } from '@tiptap/pm/state';
import { afterEach, describe, expect, it } from 'vitest';
import { moveBlock } from '../app/editor/BlockHandle';
import { moveBlockTo } from '../touch/blockTouch';
import { snapshotBlocks } from './blockIdentity';
import { insideBlock, makeKit } from './testkit';
import type { Kit } from './testkit';

let kit: Kit | null = null;
afterEach(() => {
  kit?.editor.destroy();
  kit = null;
});

const THREE = 'First paragraph\n\nSecond paragraph\n\nThird paragraph\n';

function open(markdown: string): Kit {
  kit = makeKit(markdown);
  return kit;
}

// what the next write would carry
function pending(k: Kit) {
  const current = snapshotBlocks(k.editor.state);
  const sent = k.session.commit();
  const write = sent ? k.writes[k.writes.length - 1]! : null;
  return { write, current };
}

describe('block identity', () => {
  it('starts with positional ids and an empty diff', () => {
    const k = open(THREE);
    expect(k.ids()).toEqual(['b1-0', 'b1-1', 'b1-2']);
    expect(k.session.commit()).toBeNull();
    expect(k.session.isDirty(k.editor.state)).toBe(false);
  });

  it('writes only the block that was typed in; every other block is unchanged', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 6));
    k.editor.commands.insertContent('X');
    const { write } = pending(k);
    expect(write).not.toBeNull();
    expect(write!.blocks.map((block) => block.id)).toEqual(['b1-1']);
    expect(JSON.stringify(write!.blocks[0]!.node)).toContain('SecondX paragraph');
    // no insert, delete or move: the order is not sent
    expect(write!.order).toBeUndefined();
    expect(k.ids()).toEqual(['b1-0', 'b1-1', 'b1-2']);
  });

  it('keeps the id of the first half when a block is split and gives the second half a new one', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 6));
    k.editor.commands.splitBlock();
    expect(k.texts()).toEqual(['First paragraph', 'Second', ' paragraph', 'Third paragraph']);
    const ids = k.ids();
    expect(ids[0]).toBe('b1-0');
    expect(ids[1]).toBe('b1-1');
    expect(ids[2]).not.toBe('b1-1');
    expect(ids[3]).toBe('b1-2');
    const { write } = pending(k);
    expect(write!.blocks.map((block) => block.id).sort()).toEqual([ids[1], ids[2]].sort());
    expect(write!.order).toEqual(ids);
  });

  it('keeps the id with the old text when a block is split at its very start', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 0));
    k.editor.commands.splitBlock();
    expect(k.texts()).toEqual(['First paragraph', '', 'Second paragraph', 'Third paragraph']);
    expect(k.ids()[2]).toBe('b1-1');
    expect(k.ids()[1]).not.toBe('b1-1');
  });

  it('keeps the upper id when two blocks are joined and drops the lower one', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 0));
    k.editor.commands.joinBackward();
    expect(k.texts()).toEqual(['First paragraphSecond paragraph', 'Third paragraph']);
    expect(k.ids()).toEqual(['b1-0', 'b1-2']);
    const { write } = pending(k);
    expect(write!.blocks.map((block) => block.id)).toEqual(['b1-0']);
    // b1-1 is gone: it is missing from the order
    expect(write!.order).toEqual(['b1-0', 'b1-2']);
  });

  it('gives pasted blocks new ids and splits the block they land in like a split', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 6));
    const { schema } = k.editor;
    const pasted = new Slice(
      Fragment.from([
        schema.nodes.paragraph!.create(null, schema.text('one')),
        schema.nodes.paragraph!.create(null, schema.text('two')),
      ]),
      1,
      1,
    );
    k.editor.view.dispatch(k.editor.state.tr.replaceSelection(pasted));
    expect(k.texts()).toEqual(['First paragraph', 'Secondone', 'two paragraph', 'Third paragraph']);
    expect(k.ids()[0]).toBe('b1-0');
    expect(k.ids()[1]).toBe('b1-1');
    expect(new Set(k.ids()).size).toBe(4);
    expect(k.ids()[3]).toBe('b1-2');
  });

  it('keeps ids when whole blocks are pasted between two blocks', () => {
    const k = open(THREE);
    const { schema } = k.editor;
    const at = insideBlock(k.editor, 1, 0) - 1; // before the second block
    const pasted = new Slice(Fragment.from(schema.nodes.paragraph!.create(null, schema.text('pasted'))), 0, 0);
    k.editor.view.dispatch(k.editor.state.tr.replace(at, at, pasted));
    expect(k.texts()).toEqual(['First paragraph', 'pasted', 'Second paragraph', 'Third paragraph']);
    expect(k.ids()[0]).toBe('b1-0');
    expect(k.ids()[2]).toBe('b1-1');
    expect(k.ids()[3]).toBe('b1-2');
    const { write } = pending(k);
    expect(write!.blocks).toHaveLength(1);
    expect(write!.blocks[0]!.id).toBe(k.ids()[1]);
  });

  it('moves a block with its id when it is dragged, and sends the order without the block', () => {
    const k = open(THREE);
    // a drag: the block is selected, its node deleted and inserted again at the drop point (ProseMirror's
    // own drop does the same with the slice of the selection)
    const { doc, tr } = k.editor.state;
    const first = doc.child(0);
    const selection = NodeSelection.create(doc, 0);
    const slice = selection.content();
    tr.setSelection(selection).deleteSelection();
    const end = tr.mapping.map(doc.content.size);
    tr.replaceRange(end, end, slice);
    k.editor.view.dispatch(tr);
    expect(k.texts()).toEqual(['Second paragraph', 'Third paragraph', 'First paragraph']);
    expect(k.ids()).toEqual(['b1-1', 'b1-2', 'b1-0']);
    expect(k.editor.state.doc.child(2)).toBe(first);
    const { write } = pending(k);
    // the moved block's content did not change: only the order is sent
    expect(write!.blocks).toEqual([]);
    expect(write!.order).toEqual(['b1-1', 'b1-2', 'b1-0']);
  });

  it('keeps the id of a block moved by the long-press drag (moveBlockTo), up and down', () => {
    const k = open(THREE);
    const second = k.editor.state.doc.child(1);
    // drop the second block after the third, then before the first
    const afterThird = k.editor.state.doc.content.size;
    expect(moveBlockTo(k.editor.view, insideBlock(k.editor, 1, 0) - 1, afterThird)).toBe(true);
    expect(k.texts()).toEqual(['First paragraph', 'Third paragraph', 'Second paragraph']);
    expect(k.ids()).toEqual(['b1-0', 'b1-2', 'b1-1']);
    expect(k.editor.state.doc.child(2)).toBe(second);
    expect(moveBlockTo(k.editor.view, insideBlock(k.editor, 2, 0) - 1, 0)).toBe(true);
    expect(k.ids()).toEqual(['b1-1', 'b1-0', 'b1-2']);
    // dropped where it already is: nothing happens
    expect(moveBlockTo(k.editor.view, 0, 0)).toBe(false);
    const { write } = pending(k);
    expect(write!.blocks).toEqual([]);
    expect(write!.order).toEqual(['b1-1', 'b1-0', 'b1-2']);
  });

  it('keeps the id of a block moved with Alt+Shift+arrow', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 2, 2));
    moveBlock(k.editor.state, k.editor.view.dispatch, -1);
    expect(k.texts()).toEqual(['First paragraph', 'Third paragraph', 'Second paragraph']);
    expect(k.ids()).toEqual(['b1-0', 'b1-2', 'b1-1']);
  });

  it('gives a block inserted above a new id and leaves the others alone', () => {
    const k = open(THREE);
    const { schema } = k.editor;
    k.editor.view.dispatch(k.editor.state.tr.insert(0, schema.nodes.paragraph!.create(null, schema.text('new top'))));
    expect(k.texts()[0]).toBe('new top');
    const ids = k.ids();
    expect(ids.slice(1)).toEqual(['b1-0', 'b1-1', 'b1-2']);
    expect(ids[0]).not.toMatch(/^b1-[012]$/);
    const { write } = pending(k);
    expect(write!.blocks.map((block) => block.id)).toEqual([ids[0]]);
    expect(write!.order).toEqual(ids);
  });

  it('keeps the id of a block that is deleted and brought back by undo', () => {
    const k = open(THREE);
    k.editor.view.dispatch(
      k.editor.state.tr.setSelection(NodeSelection.create(k.editor.state.doc, insideBlock(k.editor, 1, 0) - 1)).deleteSelection(),
    );
    expect(k.ids()).toEqual(['b1-0', 'b1-2']);
    k.editor.commands.undo();
    expect(k.texts()).toEqual(['First paragraph', 'Second paragraph', 'Third paragraph']);
    expect(k.ids()).toEqual(['b1-0', 'b1-1', 'b1-2']);
    expect(k.session.isDirty(k.editor.state)).toBe(false);
  });

  it('does not count the empty line the editor keeps after a trailing list or table as an edit', () => {
    const k = open('A paragraph\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n');
    expect(k.editor.state.doc.lastChild!.type.name).toBe('table');
    const { schema } = k.editor;
    k.editor.view.dispatch(k.editor.state.tr.insert(k.editor.state.doc.content.size, schema.nodes.paragraph!.create()));
    expect(k.editor.state.doc.lastChild!.type.name).toBe('paragraph');
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    expect(k.session.commit()).toBeNull();
    // once something is typed on that line it is part of the page
    k.editor.commands.insertContent('typed');
    expect(k.session.isDirty(k.editor.state)).toBe(true);
  });

  it('writes one block of the 400 in the 1,200-line fixture, then one again', () => {
    const block = [
      '## Section heading',
      '',
      'A paragraph with **bold**, a [[Link]] and some `code` in it, long enough to be a real line of text.',
      '',
      '- item one',
      '- item two',
      '  - nested',
      '',
      '| a | b | c |',
      '| --- | --- | --- |',
      '| 1 | 2 | 3 |',
      '',
    ].join('\n');
    const page = Array.from({ length: 100 }, () => block).join('\n');
    const k = open(page);
    expect(k.ids()).toHaveLength(400);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 201, 3));
    k.editor.commands.insertContent('Z');
    // the host already has the page as loaded, so one block of 400 is the whole write
    const { write } = pending(k);
    expect(write!.blocks.map((block) => block.id)).toEqual(['b1-201']);
    expect(write!.order).toBeUndefined();
    k.ack(write!);
    k.editor.commands.insertContent('Y');
    const second = pending(k).write!;
    expect(second.blocks.map((b) => b.id)).toEqual(['b1-201']);
    expect(second.order).toBeUndefined();
  });
});

describe('the write protocol', () => {
  it('stays dirty until an ok ack, and a write is not repeated while it is in flight', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    const first = pending(k).write!;
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    expect(k.session.commit()).toBeNull();
    expect(k.writes).toHaveLength(1);
    k.ack(first, true, 'r2');
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    expect(k.session.baseRevision).toBe('r2');
  });

  it('never lets an older ack clear a newer edit', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    const first = pending(k).write!;
    // one write is in flight per page: B and C wait behind it, a commit sends nothing
    k.editor.commands.insertContent('B');
    expect(pending(k).write).toBeNull();
    // w1 acknowledged: the document still differs (B), so the page is still dirty
    k.ack(first);
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    const second = pending(k).write!;
    k.editor.commands.insertContent('C');
    // w2 acknowledged: still dirty because of C
    k.ack(second);
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    const third = pending(k).write!;
    expect(JSON.stringify(third.blocks[0]!.node)).toContain('ABCFirst paragraph');
    k.ack(third);
    expect(k.session.isDirty(k.editor.state)).toBe(false);
  });

  it('ignores a replayed ack of an earlier write', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    const first = pending(k).write!;
    k.ack(first, true, 'r2');
    k.editor.commands.insertContent('B');
    const second = pending(k).write!;
    k.ack(second, true, 'r3');
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    // the replayed ack of w1 neither dirties the page nor moves the revision back
    k.ack(first, true, 'r2');
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    expect(k.session.baseRevision).toBe('r3');
    k.editor.commands.insertContent('C');
    expect(k.session.isDirty(k.editor.state)).toBe(true);
  });

  it('keeps the page dirty when a write is refused and sends everything since the last ack on the next write', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    const first = pending(k).write!;
    k.ack(first, false);
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    expect(k.session.lastError).toBe('refused');
    k.editor.commands.setTextSelection(insideBlock(k.editor, 2, 0));
    k.editor.commands.insertContent('Z');
    const second = pending(k).write!;
    expect(second.blocks.map((block) => block.id)).toEqual(['b1-0', 'b1-2']);
    k.ack(second);
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    expect(k.session.lastError).toBeNull();
  });

  it('retries a refused write when the same content is committed again', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    k.ack(pending(k).write!, false);
    const again = pending(k).write;
    expect(again).not.toBeNull();
    expect(again!.blocks.map((block) => block.id)).toEqual(['b1-0']);
  });

  it('logs an ack for a write it does not know', () => {
    const k = open(THREE);
    k.session.ack({ type: 'ack', requestId: 'w99', ok: true });
    expect(k.logs).toEqual(['warn: ack for unknown write w99']);
  });

  it('starts over from the page the host sends again', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
    k.editor.commands.insertContent('A');
    pending(k);
    k.reload({ type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'new' }] }] }, 'r2', 2);
    expect(k.ids()).toEqual(['b2-0']);
    expect(k.session.isDirty(k.editor.state)).toBe(false);
    expect(k.session.pendingWrites).toBe(0);
  });
});

describe('selection helpers used by the tests', () => {
  it('places a text selection inside a block', () => {
    const k = open(THREE);
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, 3));
    expect(k.editor.state.selection).toBeInstanceOf(TextSelection);
    expect(k.editor.state.selection.$from.parent.textContent).toBe('Second paragraph');
  });
});
