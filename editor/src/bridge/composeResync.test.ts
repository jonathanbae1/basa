// @vitest-environment happy-dom
// A patch refused during composition is applied after composition ends and the editor requests resync.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DocNode } from '../core/model';
import { COMMIT_DELAY_MS } from './pageSession';
import { insideBlock, makeKit } from './testkit';
import type { Kit } from './testkit';

const THREE = 'First paragraph\n\nSecond paragraph\n\nThird paragraph\n';
const para = (text: string): DocNode => ({ type: 'paragraph', content: [{ type: 'text', text }] });

let kits: Kit[] = [];
beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  for (const k of kits) if (!k.editor.isDestroyed) k.editor.destroy();
  kits = [];
  vi.useRealTimers();
});

describe('a patch that arrives during a composition', () => {
  it('is refused as composing, waits for compositionend and its resync, and is then applied beside the composed text', async () => {
    const k = makeKit(THREE);
    kits.push(k);
    const patch = () => k.patch([{ op: 'replace', id: 'b1-2', node: para('Agent') }], 'r2');

    k.composition('start');
    k.type(0, 0, '한국어');
    expect(patch()).toEqual({ applied: false, reason: 'composing' });
    expect(k.texts()).toEqual(['한국어First paragraph', 'Second paragraph', 'Third paragraph']);
    expect(k.session.baseRevision).toBe('r1');
    expect(k.resyncs).toHaveLength(0);

    // the commit timer sends the composed text while the composition is still open; the editor stays the one writer
    await vi.advanceTimersByTimeAsync(COMMIT_DELAY_MS);
    expect(k.writes).toHaveLength(1);
    expect(k.writes[0]!.blocks.map((block) => block.id)).toEqual(['b1-0']);
    k.ackOutcome(k.writes[0]!, 'merged', { revision: 'r1b' });
    // a merged ack holds the editor's next write for the patch that follows it
    expect(patch()).toEqual({ applied: false, reason: 'composing' });

    k.composition('end');
    expect(k.resyncs).toEqual([{ type: 'resync', pageId: 'page-1' }]);

    // the host answers the resync with the patch from the revision it acknowledged last
    const reply = k.session.patch({
      type: 'patch',
      pageId: 'page-1',
      fromRevision: 'r1b',
      toRevision: 'r2',
      ops: [{ op: 'replace', id: 'b1-2', node: para('Agent') }],
    });
    expect(reply).toEqual({ applied: true });
    expect(k.texts()).toEqual(['한국어First paragraph', 'Second paragraph', 'Agent']);
    expect(k.session.baseRevision).toBe('r2');
    expect(k.session.isComposing).toBe(false);
    expect(k.resyncs).toHaveLength(1);
    expect(k.session.phase).toBe('clean');
  });

  it('keeps the separator and caret at the active paragraph end when the fifth block patch lands between compositions', () => {
    const first = 'First paragraph';
    const adjacent = 'Second paragraph';
    const agent = 'Agent fifth paragraph';
    const k = makeKit(`# Heading\n\n${first}\n\n${adjacent}\n\nFourth paragraph\n\nFifth paragraph\n`);
    kits.push(k);
    const ops = [{ op: 'replace' as const, id: 'b1-4', node: para(agent) }];
    const typeAtCaret = (text: string) => k.editor.view.dispatch(k.editor.state.tr.insertText(text));
    k.editor.commands.setTextSelection(insideBlock(k.editor, 1, first.length));

    k.composition('start');
    typeAtCaret('한국어');
    expect(k.session.isComposing).toBe(true);
    expect(k.patch(ops)).toEqual({ applied: false, reason: 'composing' });
    expect(k.texts()[4]).toBe('Fifth paragraph');
    k.composition('end');
    typeAtCaret(' ');
    expect(k.resyncs).toEqual([{ type: 'resync', pageId: 'page-1' }]);
    expect(k.session.isComposing).toBe(false);

    k.session.commit();
    const partial = k.writes[0]!;
    expect(partial.blocks.map((block) => block.id)).toEqual(['b1-1']);
    k.ackOutcome(partial, 'merged', { revision: 'retained' });
    expect(k.patch(ops, 'merged')).toEqual({ applied: true });
    expect(k.session.phase).toBe('clean');
    const { $from } = k.editor.state.selection;
    expect([$from.index(0), $from.parentOffset]).toEqual([1, `${first}한국어 `.length]);

    k.composition('start');
    typeAtCaret('입력을 시험합니다');
    k.composition('end');
    const finished = `${first}한국어 입력을 시험합니다`;
    expect(k.texts()).toEqual(['Heading', finished, adjacent, 'Fourth paragraph', agent]);
    k.session.commit();
    const completed = k.writes[1]!;
    expect(completed.baseRevision).toBe('merged');
    expect(completed.blocks).toEqual([{ id: 'b1-1', node: expect.objectContaining({ content: para(finished).content }) }]);
    expect(k.resyncs).toHaveLength(1);
  });
});
