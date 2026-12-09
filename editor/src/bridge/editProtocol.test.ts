// @vitest-environment happy-dom
// One test per row EP-ED-nn of spec/EDIT-PROTOCOL.md section 5: the editor's PageSession on a real
// Tiptap editor, with the host scripted by testkit. The names are read from the document, so a row renamed
// there fails the coverage test at the end.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DocNode } from '../core/model';
import { EditorBridge } from './bridge';
import { COMMIT_DELAY_MS, GATE_TIMEOUT_MS } from './pageSession';
import { KeystrokeMeter } from './metrics';
import { Dispatch } from './dispatch';
import { registerDebugHandlers, setDebugTestMode } from './debug';
import { insideBlock, makeEditor, makeKit } from './testkit';
import type { Kit } from './testkit';
import type { PatchOp, WriteMessage } from './protocol';
import { registerBeforeFlush } from '../app/editor/commits';

const protocol = readFileSync(path.resolve(import.meta.dirname, '../../../spec/EDIT-PROTOCOL.md'), 'utf8');
const names = new Map<number, string>();
for (const match of protocol.matchAll(/^\| (EP-ED-(\d+) [^|]*?) \|/gm)) names.set(Number(match[2]), match[1]!);
const covered = new Set<number>();

function row(number: number, expectedName: string, test: () => void | Promise<void>): void {
  const name = names.get(number);
  if (name !== expectedName) throw new Error(`EP-ED-${number} has changed in the protocol`);
  covered.add(number);
  it(name, test);
}

const THREE = 'First paragraph\n\nSecond paragraph\n\nThird paragraph\n';
const para = (text: string): DocNode => ({ type: 'paragraph', content: [{ type: 'text', text }] });
const settle = () => vi.advanceTimersByTimeAsync(0);

let kits: Kit[] = [];
function open(markdown: string | DocNode = THREE, options?: Parameters<typeof makeKit>[2]): Kit {
  const k = makeKit(markdown, 1, options);
  kits.push(k);
  return k;
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  for (const k of kits) if (!k.editor.isDestroyed) k.editor.destroy();
  kits = [];
  setDebugTestMode(false);
  vi.useRealTimers();
});

type State = 'clean' | 'dirty' | 'in-flight' | 'in-flight+dirty' | 'conflicted' | 'read-only';
const ALL: State[] = ['clean', 'dirty', 'in-flight', 'in-flight+dirty', 'conflicted', 'read-only'];

function sendWrite(k: Kit): WriteMessage {
  k.type(1, 0, 'X');
  expect(k.session.commit()).toMatch(/^w\d+$/);
  return k.writes.at(-1)!;
}

function inState(state: State): Kit {
  const k = open(THREE, state === 'read-only' ? { readOnly: true } : {});
  if (state === 'dirty') k.type(1, 0, 'X');
  if (state === 'in-flight' || state === 'in-flight+dirty') sendWrite(k);
  if (state === 'in-flight+dirty') k.type(2, 0, 'Y');
  if (state === 'conflicted') k.ackOutcome(sendWrite(k), 'conflict', { conflict: { file: 'Page.conflict.md' } });
  expect(k.session.phase).toBe(state);
  return k;
}

function rejected(k: Kit, write: WriteMessage, code = 'lock_timeout'): void {
  k.ackOutcome(write, 'rejected', { code, error: 'the vault is busy' });
}

// the page as the host would send it after the editor wrote `definitions`
function withDefinitions(definitions: unknown): DocNode {
  return { type: 'doc', attrs: { definitions }, content: [para('First'), para('Second'), para('Third')] };
}

describe('the editor PageSession', () => {
  row(1, 'EP-ED-01 clean+edit becomes dirty and arms the commit timer', () => {
    const k = open();
    k.type(1, 0, 'X');
    expect(k.session.phase).toBe('dirty');
    expect(k.session.isDirty(k.editor.state)).toBe(true);
    vi.advanceTimersByTime(COMMIT_DELAY_MS - 1);
    expect(k.writes).toHaveLength(0);
    vi.advanceTimersByTime(1);
    expect(k.writes).toHaveLength(1);
    expect(k.session.baseRevision).toBe('r1');
  });

  row(2, 'EP-ED-02 dirty+edit stays dirty and restarts the timer', () => {
    const k = open();
    k.type(1, 0, 'X');
    const first = k.session.commit()!;
    rejected(k, k.writes.at(-1)!);
    expect(first).toBe('w1');
    expect(k.session.lastError).toContain('lock_timeout');
    k.type(1, 0, 'Y');
    vi.advanceTimersByTime(200);
    k.type(2, 0, 'Z');
    vi.advanceTimersByTime(200);
    // the second edit restarted the timer, and the error is kept
    expect(k.writes).toHaveLength(1);
    expect(k.session.lastError).toContain('lock_timeout');
    vi.advanceTimersByTime(50);
    expect(k.writes).toHaveLength(2);
    // an edit that restores the baseline makes the page clean, the timer fires into a no-op
    const clean = open();
    clean.type(1, 0, 'X');
    clean.editor.commands.undo();
    expect(clean.session.phase).toBe('clean');
    vi.advanceTimersByTime(COMMIT_DELAY_MS);
    expect(clean.writes).toHaveLength(0);
  });

  row(3, 'EP-ED-03 in-flight+edit becomes in-flight+dirty and sends nothing', () => {
    const k = open();
    sendWrite(k);
    expect(k.session.phase).toBe('in-flight');
    k.type(2, 0, 'Y');
    expect(k.session.phase).toBe('in-flight+dirty');
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
    expect(k.writes).toHaveLength(1);
    // an edit that restores the snapshot leaves the state in-flight
    const restored = open();
    sendWrite(restored);
    const pos = insideBlock(restored.editor, 2, 0);
    restored.editor.commands.insertContentAt(pos, 'Q');
    expect(restored.session.phase).toBe('in-flight+dirty');
    restored.editor.commands.deleteRange({ from: pos, to: pos + 1 });
    expect(restored.session.phase).toBe('in-flight');
  });

  row(4, 'EP-ED-04 in-flight+dirty+edit stays in-flight+dirty', () => {
    const k = open();
    sendWrite(k);
    k.type(2, 0, 'Y');
    k.type(2, 0, 'Z');
    expect(k.session.phase).toBe('in-flight+dirty');
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
    expect(k.writes).toHaveLength(1);
    const pos = insideBlock(k.editor, 2, 0);
    k.editor.commands.deleteRange({ from: pos, to: pos + 2 });
    expect(k.session.phase).toBe('in-flight');
  });

  row(5, 'EP-ED-05 conflicted/read-only+edit is impossible: view not editable', () => {
    for (const state of ['conflicted', 'read-only'] as const) {
      const k = inState(state);
      const writes = k.writes.length;
      if (state === 'conflicted') expect(k.editor.isEditable).toBe(false);
      // a transaction dispatched by code changes the doc, but no write leaves
      k.editor.commands.setTextSelection(insideBlock(k.editor, 0, 0));
      k.editor.commands.insertContent('A');
      vi.advanceTimersByTime(COMMIT_DELAY_MS * 4);
      expect(k.writes).toHaveLength(writes);
      expect(k.session.phase).toBe(state);
    }
  });

  row(6, 'EP-ED-06 clean+commit sends nothing', () => {
    const k = open();
    expect(k.session.commit()).toBeNull();
    expect(k.posts).toHaveLength(0);
    expect(k.session.baseRevision).toBe('r1');
  });

  row(7, 'EP-ED-07 dirty+commit sends one write and becomes in-flight', () => {
    const k = open();
    k.type(1, 0, 'X');
    expect(k.session.commit()).toBe('w1');
    expect(k.session.phase).toBe('in-flight');
    expect(k.writes[0]).toEqual(
      expect.objectContaining({ type: 'write', requestId: 'w1', pageId: 'page-1', baseRevision: 'r1' }),
    );
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    expect(k.writes[0]).not.toHaveProperty('docAttrs');
    expect(k.writes[0]).not.toHaveProperty('order');
    // lastError stays until an ok ack
    const failed = open();
    failed.type(1, 0, 'X');
    failed.session.commit();
    rejected(failed, failed.writes[0]!);
    failed.session.commit();
    expect(failed.writes).toHaveLength(2);
    expect(failed.session.lastError).toContain('lock_timeout');
    // the doc attributes travel only when they differ from the baseline (R2)
    const attrs = open(withDefinitions([{ id: 'a', text: 'one' }]));
    attrs.type(0, 0, 'X');
    attrs.session.commit();
    expect(attrs.writes[0]).not.toHaveProperty('docAttrs');
    const changed = open(withDefinitions([{ id: 'a', text: 'one' }]));
    changed.editor.view.dispatch(changed.editor.state.tr.setDocAttribute('definitions', [{ id: 'a', text: 'two' }]));
    changed.session.commit();
    expect(changed.writes[0]!.blocks).toEqual([]);
    expect(changed.writes[0]!.docAttrs).toEqual({ definitions: [{ id: 'a', text: 'two' }] });
  });

  row(8, 'EP-ED-08 dirty+awaiting-patch+commit while awaiting the patch sends nothing', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'Y');
    k.ackOutcome(w, 'merged', { revision: 'r-in' });
    expect(k.session.awaitingPatch).toBe(true);
    expect(k.session.phase).toBe('dirty');
    expect(k.session.commit()).toBeNull();
    vi.advanceTimersByTime(GATE_TIMEOUT_MS - 1);
    expect(k.writes).toHaveLength(1);
    // the gate is released by the patch, then the timer is armed and the write goes out
    expect(k.patch([], 'r-m')).toEqual({ applied: true });
    expect(k.writes).toHaveLength(1);
    vi.advanceTimersByTime(COMMIT_DELAY_MS);
    expect(k.writes).toHaveLength(2);
    expect(k.writes[1]!.baseRevision).toBe('r-m');
  });

  row(9, 'EP-ED-09 in-flight/in-flight+dirty+commit coalesces and sends nothing', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.session.commit()).toBeNull();
      vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
      expect(k.writes).toHaveLength(1);
    }
  });

  row(10, 'EP-ED-10 conflicted/read-only+commit sends nothing', () => {
    for (const state of ['conflicted', 'read-only'] as const) {
      const k = inState(state);
      const writes = k.writes.length;
      expect(k.session.commit()).toBeNull();
      expect(k.writes).toHaveLength(writes);
    }
  });

  row(11, 'EP-ED-11 clean+flush replies clean', () => {
    const k = open();
    expect(k.flush()).toEqual({ requestId: null, dirty: false });
    expect(k.posts).toHaveLength(0);
  });

  row(12, 'EP-ED-12 dirty+flush commits at once and replies dirty with the request id', async () => {
    const k = open();
    k.type(1, 0, 'X');
    expect(k.flush()).toEqual({ requestId: 'w1', dirty: true });
    expect(k.writes).toHaveLength(1);
    // with an error set this is the Retry of the status bar: everything since the baseline is resent
    rejected(k, k.writes[0]!);
    expect(k.session.phase).toBe('dirty');
    expect(k.flush()).toEqual({ requestId: 'w2', dirty: true });
    expect(k.writes[1]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    // also honoured while composing
    const composing = open();
    composing.composition('start');
    composing.type(1, 0, 'X');
    expect(composing.flush()).toEqual({ requestId: 'w1', dirty: true });
    await settle();
  });

  row(13, 'EP-ED-13 dirty+awaiting-patch+flush while awaiting the patch replies dirty without a write', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'Y');
    k.ackOutcome(w, 'merged', { revision: 'r-in' });
    expect(k.flush()).toEqual({ requestId: null, dirty: true });
    expect(k.writes).toHaveLength(1);
    const clean = open();
    clean.ackOutcome(sendWrite(clean), 'merged', { revision: 'r-in' });
    expect(clean.flush()).toEqual({ requestId: null, dirty: false });
  });

  row(14, 'EP-ED-14 in-flight/in-flight+dirty+flush replies with the in-flight id and sends no write', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.flush()).toEqual({ requestId: 'w1', dirty: true });
      expect(k.writes).toHaveLength(1);
    }
  });

  row(15, 'EP-ED-15 conflicted+flush sends the owed conflictState and replies dirty', async () => {
    // the copy is not known to be current: the reply was not ok, so a flush sends conflictState again
    const k = open();
    k.requestReply = () => Promise.resolve({ ok: false });
    k.ackOutcome(sendWrite(k), 'conflict', { conflict: { file: 'Page.conflict.md' } });
    await settle();
    expect(k.requests).toHaveLength(1);
    expect(k.flush()).toEqual({ requestId: null, dirty: true });
    expect(k.requests).toHaveLength(2);
    // and a confirmed copy is not sent again
    k.requestReply = () => Promise.resolve({ ok: true, file: 'Page.conflict.md' });
    await settle();
    expect(k.flush()).toEqual({ requestId: null, dirty: true });
    await settle();
    expect(k.requests).toHaveLength(3);
    expect(k.flush()).toEqual({ requestId: null, dirty: true });
    expect(k.requests).toHaveLength(3);
    // deferred by a composition: the flush sends it now
    const composing = open();
    composing.composition('start');
    composing.ackOutcome(sendWrite(composing), 'conflict', { conflict: { file: 'c.md' } });
    expect(composing.requests).toHaveLength(0);
    expect(composing.flush()).toEqual({ requestId: null, dirty: true });
    expect(composing.requests).toHaveLength(1);
  });

  row(16, 'EP-ED-16 read-only+flush replies clean', () => {
    const k = inState('read-only');
    expect(k.flush()).toEqual({ requestId: null, dirty: false });
    expect(k.posts).toHaveLength(0);
  });

  row(17, 'EP-ED-17 clean/dirty/conflicted/read-only+ack(applied) is impossible: no write in flight', () => {
    for (const state of ['clean', 'dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      const before = { revision: k.session.baseRevision, phase: k.session.phase, posts: k.posts.length };
      k.session.ack({ type: 'ack', requestId: 'w1-none', ok: true, outcome: 'applied', revision: 'r9' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w1-none');
      expect({ revision: k.session.baseRevision, phase: k.session.phase, posts: k.posts.length }).toEqual(before);
    }
  });

  row(18, 'EP-ED-18 in-flight+ack(applied) moves baseline and base revision', () => {
    const k = open();
    const w = sendWrite(k);
    rejected(k, w);
    k.session.commit();
    expect(k.session.lastError).not.toBeNull();
    k.ackOutcome(k.writes.at(-1)!, 'applied', { revision: 'r2' });
    expect(k.session.phase).toBe('clean');
    expect(k.session.baseRevision).toBe('r2');
    expect(k.session.lastError).toBeNull();
    // the baseline moved to what the write carried: the next write sends only what changed since
    k.type(2, 0, 'Y');
    k.session.commit();
    expect(k.writes.at(-1)!.blocks.map((b) => b.id)).toEqual(['b1-2']);
    expect(k.writes.at(-1)!.baseRevision).toBe('r2');
    // the doc attributes are part of the baseline
    const attrs = open(withDefinitions([{ id: 'a' }]));
    attrs.editor.view.dispatch(attrs.editor.state.tr.setDocAttribute('definitions', [{ id: 'b' }]));
    attrs.session.commit();
    attrs.ackOutcome(attrs.writes[0]!, 'applied', { revision: 'r2' });
    expect(attrs.session.phase).toBe('clean');
  });

  row(19, 'EP-ED-19 in-flight+dirty+ack(applied) moves baseline to the snapshot and stays dirty', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'Y');
    k.ackOutcome(w, 'applied', { revision: 'r2' });
    expect(k.session.phase).toBe('dirty');
    expect(k.session.baseRevision).toBe('r2');
    // the next write goes out after the ack, by the timer, not before
    expect(k.writes).toHaveLength(1);
    vi.advanceTimersByTime(COMMIT_DELAY_MS - 1);
    expect(k.writes).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(k.writes).toHaveLength(2);
    expect(k.writes[1]!.baseRevision).toBe('r2');
    expect(k.writes[1]!.blocks.map((b) => b.id)).toEqual(['b1-2']);
  });

  row(20, 'EP-ED-20 clean/dirty/conflicted/read-only+ack(merged) is impossible: no write in flight', () => {
    for (const state of ['clean', 'dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      k.session.ack({ type: 'ack', requestId: 'w9', ok: true, outcome: 'merged', revision: 'r9' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w9');
      expect(k.session.awaitingPatch).toBe(false);
      expect(k.session.baseRevision).toBe('r1');
    }
  });

  row(21, 'EP-ED-21 in-flight+ack(merged) moves baseline and waits for the patch', () => {
    const k = open();
    const w = sendWrite(k);
    k.ackOutcome(w, 'merged', { revision: 'r-in' });
    expect(k.session.phase).toBe('clean');
    expect(k.session.awaitingPatch).toBe(true);
    expect(k.session.baseRevision).toBe('r-in');
    // writes are held until the patch is handled
    k.type(2, 0, 'Y');
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 3);
    expect(k.writes).toHaveLength(1);
  });

  row(22, 'EP-ED-22 in-flight+dirty+ack(merged) moves baseline, stays dirty and waits for the patch', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'Y');
    k.ackOutcome(w, 'merged', { revision: 'r-in' });
    expect(k.session.phase).toBe('dirty');
    expect(k.session.awaitingPatch).toBe(true);
    // the timer was not armed: nothing goes out until the gate is released
    vi.advanceTimersByTime(GATE_TIMEOUT_MS - 1);
    expect(k.writes).toHaveLength(1);
  });

  row(23, 'EP-ED-23 clean/dirty/conflicted/read-only+ack(conflict) is impossible: no write in flight', () => {
    for (const state of ['clean', 'dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      const editable = k.editor.isEditable;
      k.ackOutcome({ requestId: 'w9' } as WriteMessage, 'conflict', { conflict: { file: 'x.md' } });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w9');
      expect(k.editor.isEditable).toBe(editable);
      expect(k.requests).toHaveLength(state === 'conflicted' ? 1 : 0);
    }
  });

  row(24, 'EP-ED-24 in-flight+ack(conflict) goes non-editable and sends the whole doc', () => {
    const k = open();
    const w = sendWrite(k);
    k.ackOutcome(w, 'conflict', { conflict: { file: 'Page.conflict.md' } });
    expect(k.session.phase).toBe('conflicted');
    expect(k.session.conflicted).toBe(true);
    expect(k.session.conflictFile).toBe('Page.conflict.md');
    expect(k.editor.isEditable).toBe(false);
    // nothing was adopted from the ack
    expect(k.session.baseRevision).toBe('r1');
    expect(k.requests).toEqual([
      { type: 'conflictState', pageId: 'page-1', requestId: 'w1', doc: expect.objectContaining({ type: 'doc' }) },
    ]);
    const doc = k.requests[0]!.doc;
    expect(doc.content!.map((b) => b.content?.[0]?.text)).toEqual(['First paragraph', 'XSecond paragraph', 'Third paragraph']);
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 4);
    expect(k.writes).toHaveLength(1);
  });

  row(25, 'EP-ED-25 in-flight+composing/in-flight+dirty+composing+ack(conflict) while composing defers conflictState', async () => {
    for (const tail of [false, true]) {
      const k = open();
      const w = sendWrite(k);
      k.composition('start');
      if (tail) k.type(2, 0, 'Y');
      k.ackOutcome(w, 'conflict', { conflict: { file: 'Page.conflict.md' } });
      expect(k.requests).toHaveLength(0);
      expect(k.editor.isEditable).toBe(false);
      // the composed text reaches the doc, then compositionend sends it
      k.editor.commands.insertContentAt(k.editor.state.doc.content.size, { type: 'paragraph', content: [{ type: 'text', text: 'composed' }] });
      k.composition('end');
      expect(k.requests).toHaveLength(1);
      expect(JSON.stringify(k.requests[0]!.doc)).toContain('composed');
      await settle();
    }
  });

  row(26, 'EP-ED-26 in-flight+dirty+ack(conflict) sends the whole current doc, with the later edits', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'LATER');
    k.ackOutcome(w, 'conflict', { conflict: { file: 'Page.conflict.md' } });
    const text = JSON.stringify(k.requests[0]!.doc);
    expect(k.requests[0]!.requestId).toBe('w1');
    expect(text).toContain('XSecond paragraph');
    expect(text).toContain('LATERThird paragraph');
  });

  row(27, 'EP-ED-27 clean/dirty/conflicted/read-only+ack(rejected) is impossible: no write in flight', () => {
    for (const state of ['clean', 'dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      const phase = k.session.phase;
      k.session.ack({ type: 'ack', requestId: 'w9', ok: false, outcome: 'rejected', code: 'io', error: 'disk' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w9');
      expect(k.session.lastError).toBeNull();
      expect(k.session.phase).toBe(phase);
    }
  });

  row(28, 'EP-ED-28 in-flight+ack(rejected) becomes dirty with the error and does not retry', () => {
    const k = open();
    const w = sendWrite(k);
    rejected(k, w);
    expect(k.session.phase).toBe('dirty');
    expect(k.session.lastError).toBe('lock_timeout: the vault is busy');
    expect(k.session.baseRevision).toBe('r1');
    // no automatic retry
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 10);
    expect(k.writes).toHaveLength(1);
    // the next commit resends everything since the baseline
    k.session.commit();
    expect(k.writes).toHaveLength(2);
    expect(k.writes[1]!.blocks).toEqual(w.blocks);
  });

  row(29, 'EP-ED-29 in-flight/in-flight+dirty+ack(rejected) ok without a string revision is rejected as bad_ack', () => {
    for (const tail of [false, true]) {
      const k = open();
      const w = sendWrite(k);
      if (tail) k.type(2, 0, 'Y');
      k.session.ack({ type: 'ack', requestId: w.requestId, ok: true, outcome: 'rejected' });
      expect(k.session.lastError).toBe('bad_ack: successful ack missing string revision');
      expect(k.session.baseRevision).toBe('r1');
      expect(k.session.phase).toBe('dirty');
    }
  });

  row(30, 'EP-ED-30 in-flight+dirty+ack(rejected) becomes dirty with the error and keeps the later edits', () => {
    const k = open();
    const w = sendWrite(k);
    k.type(2, 0, 'Y');
    rejected(k, w, 'over_limit');
    expect(k.session.phase).toBe('dirty');
    expect(k.session.lastError).toContain('over_limit');
    k.session.commit();
    expect(k.writes[1]!.blocks.map((b) => b.id)).toEqual(['b1-1', 'b1-2']);
  });

  row(31, 'EP-ED-31 clean/dirty/in-flight/in-flight+dirty/conflicted/read-only+ack(unknown) logs and changes nothing', async () => {
    for (const state of ALL) {
      const k = inState(state);
      const before = { phase: k.session.phase, rev: k.session.baseRevision, error: k.session.lastError, posts: k.posts.length };
      k.session.ack({ type: 'ack', requestId: 'w99', ok: true, outcome: 'applied', revision: 'r9' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w99');
      expect({ phase: k.session.phase, rev: k.session.baseRevision, error: k.session.lastError, posts: k.posts.length }).toEqual(before);
    }
    // a replayed ack of an earlier write
    const k = open();
    const first = sendWrite(k);
    k.ackOutcome(first, 'applied', { revision: 'r2' });
    k.type(2, 0, 'Y');
    const second = (k.session.commit(), k.writes.at(-1)!);
    k.ackOutcome(second, 'applied', { revision: 'r3' });
    k.ackOutcome(first, 'applied', { revision: 'r2' });
    expect(k.session.baseRevision).toBe('r3');
    // an ack of an earlier generation
    const g = open();
    const old = sendWrite(g);
    g.reload(THREE, 'r5', 2);
    g.ackOutcome(old, 'applied', { revision: 'r6' });
    expect(g.session.baseRevision).toBe('r5');
    expect(g.logs.at(-1)).toBe('warn: ack for unknown write w1');
    // an ack when no page is loaded
    const sent: Record<string, unknown>[] = [];
    const bridge = new EditorBridge({ post: (m) => sent.push(m), request: () => Promise.reject(new Error('none')) }, new KeystrokeMeter(new EventTarget()));
    bridge.receive({ type: 'ack', requestId: 'w1', ok: true, outcome: 'applied', revision: 'r2' });
    expect(sent.at(-1)).toMatchObject({ type: 'log', level: 'warn' });
  });

  row(32, 'EP-ED-32 clean+patch(applicable) applies the ops and moves baseline and base revision', () => {
    const k = open();
    k.editor.commands.setTextSelection(insideBlock(k.editor, 2, 3));
    const transactions: number[] = [];
    k.editor.on('transaction', ({ transaction }) => {
      if (transaction.docChanged) transactions.push(transaction.steps.length);
    });
    const reply = k.patch([
      { op: 'replace', id: 'b1-1', node: para('Second v2') },
      { op: 'insert', id: 'h1-0', after: 'b1-2', node: para('Inserted') },
      { op: 'insert', id: 'h1-1', after: 'h1-0', node: para('Chained') },
      { op: 'delete', id: 'b1-0' },
    ], 'r2');
    expect(reply).toEqual({ applied: true });
    expect(transactions).toHaveLength(1);
    expect(k.texts()).toEqual(['Second v2', 'Third paragraph', 'Inserted', 'Chained']);
    expect(k.ids()).toEqual(['b1-1', 'b1-2', 'h1-0', 'h1-1']);
    expect(k.session.baseRevision).toBe('r2');
    expect(k.session.phase).toBe('clean');
    expect(k.session.acknowledgedBlockCount).toBe(4);
    expect(k.loads).toBe(0);
    expect(k.session.generation).toBe(1);
    // the selection was mapped through the patch, and the patch is not in the undo history
    expect(k.editor.state.selection.$from.parent.textContent).toBe('Third paragraph');
    expect(k.editor.state.selection.$from.parentOffset).toBe(3);
    k.editor.commands.undo();
    expect(k.texts()).toEqual(['Second v2', 'Third paragraph', 'Inserted', 'Chained']);
    // the patch is no edit: no write follows
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
    expect(k.writes).toHaveLength(0);
    // the base moved: the next write names it
    k.type(0, 0, 'E');
    k.session.commit();
    expect(k.writes[0]!.baseRevision).toBe('r2');
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    // docAttrs replace the document attributes, and the baseline holds them (R2)
    const attrs = open(withDefinitions([{ id: 'a', text: 'old' }]));
    expect(attrs.patch([], 'r2', { docAttrs: { definitions: [{ id: 'a', text: 'new' }] } })).toEqual({ applied: true });
    expect(attrs.editor.state.doc.attrs.definitions).toEqual([{ id: 'a', text: 'new' }]);
    expect(attrs.session.phase).toBe('clean');
    attrs.type(0, 0, 'E');
    attrs.session.commit();
    expect(attrs.writes[0]).not.toHaveProperty('docAttrs');
  });

  row(33, 'EP-ED-33 clean+awaiting-patch/dirty+awaiting-patch+patch(applicable) releases the gate after a merged ack', () => {
    for (const dirty of [false, true]) {
      const k = open();
      const w = sendWrite(k);
      if (dirty) k.type(2, 0, 'Y');
      k.ackOutcome(w, 'merged', { revision: 'r-in' });
      expect(k.session.awaitingPatch).toBe(true);
      expect(k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r-m')).toEqual({ applied: true });
      expect(k.session.awaitingPatch).toBe(false);
      expect(k.session.baseRevision).toBe('r-m');
      expect(k.session.phase).toBe(dirty ? 'dirty' : 'clean');
      vi.advanceTimersByTime(COMMIT_DELAY_MS);
      expect(k.writes).toHaveLength(dirty ? 2 : 1);
      if (dirty) expect(k.writes[1]!.baseRevision).toBe('r-m');
    }
  });

  row(34, 'EP-ED-34 dirty+patch(applicable) applies around the dirty blocks and stays dirty', () => {
    const k = open();
    k.type(1, 0, 'Mine ');
    const ops: PatchOp[] = [{ op: 'replace', id: 'b1-2', node: para('Agent third') }];
    expect(k.patch(ops, 'r2')).toEqual({ applied: true });
    expect(k.texts()).toEqual(['First paragraph', 'Mine Second paragraph', 'Agent third']);
    expect(k.session.phase).toBe('dirty');
    expect(k.session.baseRevision).toBe('r2');
    // the caret stays in the user's block
    expect(k.editor.state.selection.$from.parent.textContent).toBe('Mine Second paragraph');
    // the baseline got the ops: the write carries only the user's block
    k.session.commit();
    expect(k.writes[0]!.baseRevision).toBe('r2');
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    // docAttrs with equal attributes apply around a dirty block too
    const attrs = open(withDefinitions([{ id: 'a', text: 'old' }]));
    attrs.type(0, 0, 'Mine ');
    expect(attrs.patch([], 'r2', { docAttrs: { definitions: [{ id: 'a', text: 'new' }] } })).toEqual({ applied: true });
    expect(attrs.editor.state.doc.attrs.definitions).toEqual([{ id: 'a', text: 'new' }]);
    attrs.session.commit();
    expect(attrs.writes[0]).not.toHaveProperty('docAttrs');
    expect(attrs.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-0']);
  });

  row(35, 'EP-ED-35 in-flight/in-flight+dirty/conflicted+patch(applicable) is impossible as an applicable patch: refused by precedence', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.patch([{ op: 'delete', id: 'b1-0' }], 'r2')).toEqual({ applied: false, reason: 'inflight' });
      expect(k.texts()[0]).toBe('First paragraph');
    }
    const k = inState('conflicted');
    expect(k.patch([{ op: 'delete', id: 'b1-0' }], 'r2')).toEqual({ applied: false, reason: 'stale' });
    expect(k.texts()[0]).toBe('First paragraph');
  });

  row(36, 'EP-ED-36 read-only+patch(applicable) applies and stays read-only', () => {
    const k = inState('read-only');
    expect(k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r2')).toEqual({ applied: true });
    expect(k.texts()[0]).toBe('Agent');
    expect(k.session.phase).toBe('read-only');
    expect(k.session.baseRevision).toBe('r2');
  });

  row(37, 'EP-ED-37 clean/dirty/conflicted/read-only+patch(inflight) is impossible: no write in flight', () => {
    for (const state of ['clean', 'dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      const reply = k.patch([], 'r2');
      expect(reply.reason).not.toBe('inflight');
    }
  });

  row(38, 'EP-ED-38 in-flight/in-flight+dirty+patch(inflight) refuses while a write is in flight', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      const texts = k.texts();
      expect(k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'inflight' });
      expect(k.texts()).toEqual(texts);
      expect(k.session.baseRevision).toBe('r1');
    }
  });

  row(39, 'EP-ED-39 clean+composing/dirty+composing+patch(composing) refuses while composing and owes a resync', () => {
    for (const state of ['clean', 'dirty'] as const) {
      const k = inState(state);
      k.composition('start');
      const texts = k.texts();
      expect(k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'composing' });
      expect(k.texts()).toEqual(texts);
      expect(k.resyncs).toHaveLength(0);
      k.composition('end');
      expect(k.resyncs).toEqual([{ type: 'resync', pageId: 'page-1' }]);
      k.composition('start');
      k.composition('end');
      expect(k.resyncs).toHaveLength(1);
    }
  });

  row(40, 'EP-ED-40 in-flight/in-flight+dirty+patch(composing) is impossible: inflight takes precedence', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      k.composition('start');
      expect(k.patch([], 'r2')).toEqual({ applied: false, reason: 'inflight' });
      k.composition('end');
      expect(k.resyncs).toHaveLength(0);
    }
  });

  row(41, 'EP-ED-41 conflicted/read-only+patch(composing) is impossible: no composition reaches this check', () => {
    const conflicted = inState('conflicted');
    conflicted.composition('start');
    expect(conflicted.patch([], 'r2')).toEqual({ applied: false, reason: 'stale' });
    conflicted.composition('end');
    expect(conflicted.resyncs).toHaveLength(0);
    const readOnly = inState('read-only');
    readOnly.composition('start');
    expect(readOnly.patch([], 'r2')).toEqual({ applied: false, reason: 'stale' });
    readOnly.composition('end');
    expect(readOnly.resyncs).toHaveLength(0);
  });

  row(42, 'EP-ED-42 clean/dirty/read-only+patch(stale) refuses a patch from another base', () => {
    for (const state of ['clean', 'dirty', 'read-only'] as const) {
      const k = inState(state);
      const texts = k.texts();
      // another page
      expect(k.session.patch({ type: 'patch', pageId: 'other', fromRevision: 'r1', toRevision: 'r2', ops: [{ op: 'delete', id: 'b1-0' }] })).toEqual({ applied: false, reason: 'stale' });
      // another base
      expect(k.session.patch({ type: 'patch', pageId: 'page-1', fromRevision: 'r-old', toRevision: 'r2', ops: [{ op: 'delete', id: 'b1-0' }] })).toEqual({ applied: false, reason: 'stale' });
      // a node the schema cannot build
      expect(k.patch([{ op: 'insert', id: 'h1-0', after: null, node: { type: 'noSuchBlock' } }], 'r2')).toEqual({ applied: false, reason: 'stale' });
      // a malformed patch
      expect(k.session.patch({ type: 'patch', pageId: 'page-1', fromRevision: 'r1', toRevision: 'r2' } as never)).toEqual({ applied: false, reason: 'stale' });
      expect(k.texts()).toEqual(texts);
      expect(k.session.baseRevision).toBe('r1');
    }
  });

  row(43, 'EP-ED-43 in-flight/in-flight+dirty+patch(stale) refuses a patch for another page', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.session.patch({ type: 'patch', pageId: 'other', fromRevision: 'r1', toRevision: 'r2', ops: [] })).toEqual({ applied: false, reason: 'stale' });
      expect(k.patch([], 'r2')).toEqual({ applied: false, reason: 'inflight' });
    }
  });

  row(44, 'EP-ED-44 conflicted+patch(stale) refuses every patch', () => {
    const k = inState('conflicted');
    expect(k.patch([], 'r2')).toEqual({ applied: false, reason: 'stale' });
    expect(k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'stale' });
    expect(k.session.phase).toBe('conflicted');
    expect(k.editor.isEditable).toBe(false);
  });

  row(45, 'EP-ED-45 clean/read-only+patch(dirty_target) is impossible: nothing is dirty', () => {
    for (const state of ['clean', 'read-only'] as const) {
      const k = inState(state);
      expect(k.patch([{ op: 'replace', id: 'b1-1', node: para('Agent') }], 'r2')).toEqual({ applied: true });
      expect(k.writes).toHaveLength(0);
    }
  });

  row(46, 'EP-ED-46 dirty+patch(dirty_target) refuses and commits at once', () => {
    // the user edited the target block
    const k = open();
    k.type(1, 0, 'Mine ');
    expect(k.patch([{ op: 'replace', id: 'b1-1', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'dirty_target' });
    expect(k.texts()[1]).toBe('Mine Second paragraph');
    expect(k.session.baseRevision).toBe('r1');
    // the commit is at once, with the unchanged base, and carries the user's block
    expect(k.writes).toHaveLength(1);
    expect(k.writes[0]!.baseRevision).toBe('r1');
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    // a deleted target, a missing anchor
    const gone = open();
    gone.editor.commands.setTextSelection(insideBlock(gone.editor, 1, 0));
    gone.editor.commands.selectParentNode();
    gone.editor.commands.deleteSelection();
    expect(gone.ids()).toEqual(['b1-0', 'b1-2']);
    expect(gone.patch([{ op: 'insert', id: 'h1-0', after: 'b1-1', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'dirty_target' });
    expect(gone.writes).toHaveLength(1);
    // the doc attributes differ from the baseline while docAttrs is present
    const attrs = open(withDefinitions([{ id: 'a' }]));
    attrs.editor.view.dispatch(attrs.editor.state.tr.setDocAttribute('definitions', [{ id: 'mine' }]));
    expect(attrs.patch([], 'r2', { docAttrs: { definitions: [{ id: 'agent' }] } })).toEqual({ applied: false, reason: 'dirty_target' });
    expect(attrs.editor.state.doc.attrs.definitions).toEqual([{ id: 'mine' }]);
    expect(attrs.writes[0]!.docAttrs).toEqual({ definitions: [{ id: 'mine' }] });
    // a gate is cleared and the commit is at once
    const gated = open();
    gated.ackOutcome(sendWrite(gated), 'merged', { revision: 'r-in' });
    gated.type(1, 0, 'More ');
    expect(gated.session.awaitingPatch).toBe(true);
    expect(gated.patch([{ op: 'replace', id: 'b1-1', node: para('Agent') }], 'r-m')).toEqual({ applied: false, reason: 'dirty_target' });
    expect(gated.session.awaitingPatch).toBe(false);
    expect(gated.writes).toHaveLength(2);
    expect(gated.writes[1]!.baseRevision).toBe('r-in');
  });

  row(47, 'EP-ED-47 in-flight/in-flight+dirty/conflicted+patch(dirty_target) is impossible: refused earlier by precedence', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.patch([{ op: 'replace', id: 'b1-1', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'inflight' });
      expect(k.writes).toHaveLength(1);
    }
    const k = inState('conflicted');
    expect(k.patch([{ op: 'replace', id: 'b1-1', node: para('Agent') }], 'r2')).toEqual({ applied: false, reason: 'stale' });
    expect(k.writes).toHaveLength(1);
  });

  row(48, 'EP-ED-48 clean/dirty/in-flight/in-flight+dirty/read-only+conflictState reply is impossible: not conflicted', async () => {
    // the reply arrives after the page left the conflicted state: ignored
    const k = open();
    let answer: (value: unknown) => void = () => {};
    k.requestReply = () => new Promise((resolve) => (answer = resolve));
    k.ackOutcome(sendWrite(k), 'conflict', { conflict: { file: 'c.md' } });
    k.reload(THREE, 'r5', 2);
    expect(k.session.phase).toBe('clean');
    answer({ ok: true, file: 'c.md' });
    await settle();
    expect(k.session.phase).toBe('clean');
    expect(k.editor.isEditable).toBe(true);
    expect(k.requests).toHaveLength(1);
  });

  row(49, 'EP-ED-49 conflicted+conflictState reply copy confirmed current', async () => {
    const k = open();
    k.ackOutcome(sendWrite(k), 'conflict', { conflict: { file: 'Page.conflict.md' } });
    await settle();
    expect(k.session.phase).toBe('conflicted');
    expect(k.editor.isEditable).toBe(false);
    k.flush();
    expect(k.requests).toHaveLength(1);
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 4);
    expect(k.session.phase).toBe('conflicted');
  });

  row(50, 'EP-ED-50 conflicted+conflictState reply failed reply makes the next flush resend', async () => {
    for (const reply of [() => Promise.resolve({ ok: false }), () => Promise.reject(new Error('no host')), () => Promise.resolve(undefined)]) {
      const k = open();
      k.requestReply = reply;
      k.ackOutcome(sendWrite(k), 'conflict', { conflict: { file: 'c.md' } });
      await settle();
      expect(k.session.phase).toBe('conflicted');
      expect(k.requests).toHaveLength(1);
      k.flush();
      expect(k.requests).toHaveLength(2);
      expect(k.editor.isEditable).toBe(false);
    }
  });

  row(51, 'EP-ED-51 clean+loadPage(same page) adopts the page and restarts ids', () => {
    const k = open();
    expect(k.reload('Fresh one\n\nFresh two\n', 'r7', 5)).toBe(true);
    expect(k.ids()).toEqual(['b5-0', 'b5-1']);
    expect(k.texts()).toEqual(['Fresh one', 'Fresh two']);
    expect(k.session.baseRevision).toBe('r7');
    expect(k.session.generation).toBe(5);
    expect(k.session.phase).toBe('clean');
    expect(k.loads).toBe(1);
    // the generation is the host's, the editor counts nothing
    k.reload('Again\n', 'r8', 9);
    expect(k.ids()).toEqual(['b9-0']);
    // blocks the editor makes continue the counter under that generation
    k.editor.commands.insertContentAt(k.editor.state.doc.content.size, para('New'));
    expect(k.ids()).toEqual(['b9-0', 'b9-1']);
    // Undo removes the new edit, but cannot reach a previous page.
    k.editor.commands.undo();
    expect(k.texts()).toEqual(['Again']);
    k.editor.commands.undo();
    expect(k.texts()).toEqual(['Again']);
    // a read-only load
    k.reload('Locked\n', 'r9', 10, { readOnly: true, readOnlyReason: 'restricted' });
    expect(k.session.phase).toBe('read-only');
  });

  row(52, 'EP-ED-52 clean+composing/dirty+composing/in-flight+composing/in-flight+dirty+composing+loadPage(same page) parks while composing', () => {
    for (const state of ['clean', 'dirty', 'in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      k.composition('start');
      const texts = k.texts();
      expect(k.reload('Fresh\n', 'r7', 5)).toBe(false);
      expect(k.reload('Fresher\n', 'r8', 6)).toBe(false);
      expect(k.texts()).toEqual(texts);
      expect(k.session.baseRevision).toBe('r1');
      expect(k.loads).toBe(0);
      k.composition('end');
      // the latest load wins, and no resync follows an adopted load
      expect(k.texts()).toEqual(['Fresher']);
      expect(k.ids()).toEqual(['b6-0']);
      expect(k.session.baseRevision).toBe('r8');
      expect(k.loads).toBe(1);
      expect(k.resyncs).toHaveLength(0);
    }
  });

  row(53, 'EP-ED-53 clean/dirty/in-flight/in-flight+dirty/conflicted/read-only+loadPage(same page) schema fallback that changes the block count forces read-only', () => {
    // Simulate a schema fallback that preserves the number of blocks.
    const marked: DocNode = { type: 'doc', content: [para('Mended'), para('Two')] };
    const same = open();
    const parse = vi.spyOn(same.editor.schema, 'nodeFromJSON').mockImplementationOnce(() => { throw new Error('initial parse failed'); });
    same.reload(marked, 'r2', 2);
    parse.mockRestore();
    expect(same.texts()).toEqual(['Mended', 'Two']);
    expect(same.session.readOnly).toBe(false);
    expect(same.session.phase).toBe('clean');
    same.type(1, 0, 'E');
    same.session.commit();
    expect(same.writes[0]!.blocks.map((b) => b.id)).toEqual(['b2-1']);
    // a block it cannot make at all changes the count: the host's positional ids would not match
    const broken: DocNode = { type: 'doc', content: [para('One'), { type: 'noSuchBlock' }, para('Three')] };
    for (const state of ALL) {
      const k = inState(state);
      k.reload(broken, 'r2', 2);
      expect(k.session.readOnly).toBe(true);
      expect(k.session.phase).toBe('read-only');
      expect(k.editor.isEditable).toBe(false);
      expect(k.logs.some((line) => line.startsWith('error: ') && line.includes('read-only'))).toBe(true);
      expect(k.session.commit()).toBeNull();
    }
  });

  row(54, 'EP-ED-54 dirty+loadPage(same page) adopts and logs discarded edits', () => {
    const k = inState('dirty');
    k.reload('Fresh\n', 'r7', 5);
    expect(k.logs.some((line) => line.startsWith('error: ') && line.includes('discarded unsent edits'))).toBe(true);
    expect(k.texts()).toEqual(['Fresh']);
    expect(k.session.phase).toBe('clean');
    expect(k.session.baseRevision).toBe('r7');
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
    expect(k.writes).toHaveLength(0);
  });

  row(55, 'EP-ED-55 in-flight/in-flight+dirty+loadPage(same page) adopts, forgets the in-flight write', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      const old = k.writes[0]!;
      k.reload('Fresh\n', 'r7', 5);
      expect(k.session.phase).toBe('clean');
      expect(k.session.pendingWrites).toBe(0);
      expect(k.logs.some((line) => line.includes('discarded unsent edits'))).toBe(state === 'in-flight+dirty');
      // its ack arrives as unknown
      k.ackOutcome(old, 'applied', { revision: 'r9' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w1');
      expect(k.session.baseRevision).toBe('r7');
    }
  });

  row(56, 'EP-ED-56 conflicted+loadPage(same page) leaves the conflict and adopts the file', () => {
    const k = inState('conflicted');
    expect(k.editor.isEditable).toBe(false);
    k.reload('Theirs\n', 'r7', 5, { conflictCopies: ['Page.conflict.md'] });
    expect(k.session.phase).toBe('clean');
    expect(k.session.conflicted).toBe(false);
    expect(k.editor.isEditable).toBe(true);
    expect(k.session.conflictCopies).toEqual(['Page.conflict.md']);
    expect(k.texts()).toEqual(['Theirs']);
    const ro = inState('conflicted');
    ro.reload('Theirs\n', 'r7', 5, { readOnly: true });
    expect(ro.session.phase).toBe('read-only');
    expect(ro.editor.isEditable).toBe(false);
  });

  row(57, 'EP-ED-57 read-only+loadPage(same page) adopts and may become editable', () => {
    const k = inState('read-only');
    k.reload('Open now\n', 'r7', 5);
    expect(k.session.readOnly).toBe(false);
    expect(k.session.phase).toBe('clean');
    k.type(0, 0, 'X');
    expect(k.session.commit()).toBe('w1');
    const still = inState('read-only');
    still.reload('Still locked\n', 'r7', 5, { readOnly: true });
    expect(still.session.phase).toBe('read-only');
  });

  describe('a load of another page (the bridge replaces the session)', () => {
    function bridge() {
      const sent: Record<string, unknown>[] = [];
      const b = new EditorBridge({ post: (m) => sent.push(m), request: () => Promise.resolve({ ok: true }) }, new KeystrokeMeter(new EventTarget()));
      const load = (pageId: string, generation: number, readOnly = false) =>
        b.receive({ type: 'loadPage', pageId, revision: `r-${pageId}`, doc: { type: 'doc', content: [para(`Page ${pageId}`), para('Two')] }, readOnly, generation });
      load('A', 1);
      const first = b.snapshot()!.session;
      const editor = makeEditor(first);
      first.attach(editor);
      const errors = () => sent.filter((m) => m.type === 'log' && m.level === 'error').map((m) => String(m.text));
      return { b, sent, load, first, editor, errors };
    }

    row(58, 'EP-ED-58 clean/read-only+loadPage(other page) starts the new page', () => {
      for (const readOnly of [false, true]) {
        const { b, load, first, editor, errors } = bridge();
        if (readOnly) {
          load('A', 1, true);
          expect(first.phase).toBe('read-only');
        }
        load('B', 7);
        const second = b.snapshot()!.session;
        expect(second).not.toBe(first);
        expect(b.snapshot()!.pageId).toBe('B');
        expect(second.generation).toBe(7);
        expect(second.baseRevision).toBe('r-B');
        expect(errors()).toEqual([]);
        editor.destroy();
      }
    });

    row(59, 'EP-ED-59 dirty/in-flight/in-flight+dirty+loadPage(other page) starts the new page and logs dropped edits', () => {
      const { b, load, first, editor, errors, sent } = bridge();
      editor.commands.setTextSelection(insideBlock(editor, 0, 0));
      editor.commands.insertContent('typed ');
      expect(first.phase).toBe('dirty');
      load('B', 2);
      expect(errors().some((text) => text.includes('replaced with edits not yet saved'))).toBe(true);
      expect(b.snapshot()!.session).not.toBe(first);
      // nothing was sent for the old page, not even by the unmount that follows
      first.unmount();
      expect(sent.some((m) => m.type === 'write')).toBe(false);
      // an in-flight write of the previous page: its ack is unknown
      const other = bridge();
      other.editor.commands.insertContent('typed ');
      other.first.commit();
      other.load('B', 2);
      expect(other.errors().some((text) => text.includes('replaced with edits not yet saved'))).toBe(true);
      other.b.receive({ type: 'ack', requestId: 'w1', ok: true, outcome: 'applied', revision: 'r9' });
      expect(other.sent.at(-1)).toMatchObject({ type: 'log', level: 'warn', text: 'ack for unknown write w1' });
      editor.destroy();
      other.editor.destroy();
    });

    row(60, 'EP-ED-60 conflicted+loadPage(other page) starts the new page from a conflicted one', async () => {
      const { b, load, first, editor, errors } = bridge();
      editor.commands.insertContent('typed ');
      first.commit();
      first.ack({ type: 'ack', requestId: 'w1', ok: false, outcome: 'conflict', conflict: { file: 'A.conflict.md' } });
      expect(first.phase).toBe('conflicted');
      // the conflictState request was sent; a copy not yet confirmed is an error to leave behind
      load('B', 2);
      expect(errors().some((text) => text.includes('conflict copy'))).toBe(true);
      expect(b.snapshot()!.pageId).toBe('B');
      editor.destroy();
      await settle();
    });
  });

  row(61, 'EP-ED-61 clean/dirty/in-flight/in-flight+dirty+compositionstart sets the composing flag', () => {
    for (const state of ['clean', 'dirty', 'in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      expect(k.session.isComposing).toBe(false);
      k.composition('start');
      expect(k.session.isComposing).toBe(true);
      // commits are not deferred
      k.type(0, 0, 'K');
      vi.advanceTimersByTime(COMMIT_DELAY_MS);
      expect(k.writes).toHaveLength(state === 'in-flight' || state === 'in-flight+dirty' ? 1 : 1);
      expect(k.session.phase).toBe(state === 'clean' || state === 'dirty' ? 'in-flight' : 'in-flight+dirty');
    }
  });

  row(62, 'EP-ED-62 conflicted/read-only+compositionstart is impossible: not editable', async () => {
    for (const state of ['conflicted', 'read-only'] as const) {
      const k = inState(state);
      await settle();
      const requests = k.requests.length;
      k.composition('start');
      expect(k.session.isComposing).toBe(true);
      k.composition('end');
      expect(k.session.isComposing).toBe(false);
      expect(k.resyncs).toHaveLength(0);
      expect(k.requests).toHaveLength(requests);
      expect(k.session.phase).toBe(state);
    }
  });

  row(63, 'EP-ED-63 clean/dirty/in-flight/in-flight+dirty+compositionend clears the flag and sends the owed resync', () => {
    for (const state of ['clean', 'dirty', 'in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      k.composition('start');
      const reply = k.patch([{ op: 'replace', id: 'b1-0', node: para('Agent') }], 'r2');
      k.composition('end');
      expect(k.session.isComposing).toBe(false);
      expect(k.resyncs).toEqual(reply.reason === 'composing' ? [{ type: 'resync', pageId: 'page-1' }] : []);
      // the commit is separate: the dirty page commits on its timer and is unchanged by the resync
      expect(k.session.phase).toBe(state);
    }
  });

  row(64, 'EP-ED-64 conflicted+compositionend sends the deferred conflictState', async () => {
    const k = open();
    const w = sendWrite(k);
    k.composition('start');
    k.ackOutcome(w, 'conflict', { conflict: { file: 'c.md' } });
    k.reload('Parked\n', 'r7', 5);
    expect(k.requests).toHaveLength(0);
    k.editor.commands.insertContentAt(k.editor.state.doc.content.size, para('composed'));
    k.composition('end');
    // the deferred conflictState holds the doc as the composition left it, then the parked load is adopted
    expect(k.requests).toHaveLength(1);
    expect(JSON.stringify(k.requests[0]!.doc)).toContain('composed');
    expect(k.texts()).toEqual(['Parked']);
    expect(k.session.phase).toBe('clean');
    await settle();
  });

  row(65, 'EP-ED-65 read-only+compositionend is impossible: not editable', () => {
    const k = inState('read-only');
    k.composition('start');
    k.composition('end');
    expect(k.resyncs).toHaveLength(0);
    expect(k.requests).toHaveLength(0);
    expect(k.session.phase).toBe('read-only');
  });

  row(66, 'EP-ED-66 clean/read-only/conflicted+unmount sends nothing', () => {
    for (const state of ['clean', 'read-only', 'conflicted'] as const) {
      const k = inState(state);
      const posts = k.posts.length;
      k.session.unmount();
      expect(k.posts).toHaveLength(posts);
      expect(k.logs.filter((line) => line.startsWith('error: '))).toEqual([]);
      // the session is discarded: a later ack is unknown
      k.session.ack({ type: 'ack', requestId: 'w1', ok: true, outcome: 'applied', revision: 'r9' });
      expect(k.logs.at(-1)).toBe('warn: ack for unknown write w1');
    }
  });

  row(67, 'EP-ED-67 dirty+unmount commits once and discards the session', () => {
    const k = open();
    k.type(1, 0, 'X');
    k.session.unmount();
    expect(k.writes).toHaveLength(1);
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-1']);
    k.ackOutcome(k.writes[0]!, 'applied', { revision: 'r2' });
    expect(k.logs.at(-1)).toBe('warn: ack for unknown write w1');
    // no gate may be set: then nothing is sent and the loss is logged
    const gated = open();
    const w = sendWrite(gated);
    gated.type(2, 0, 'Y');
    gated.ackOutcome(w, 'merged', { revision: 'r-in' });
    gated.session.unmount();
    expect(gated.writes).toHaveLength(1);
    expect(gated.logs.some((line) => line.startsWith('error: ') && line.includes('not yet saved'))).toBe(true);
  });

  row(68, 'EP-ED-68 in-flight/in-flight+dirty+unmount drops the tail with an error log', () => {
    for (const state of ['in-flight', 'in-flight+dirty'] as const) {
      const k = inState(state);
      k.session.unmount();
      expect(k.writes).toHaveLength(1);
      const lost = k.logs.some((line) => line.startsWith('error: ') && line.includes('not yet saved'));
      expect(lost).toBe(state === 'in-flight+dirty');
    }
  });

  row(69, 'EP-ED-69 clean+awaiting-patch/dirty+awaiting-patch+gate timeout releases the gate without a patch', () => {
    for (const dirty of [false, true]) {
      const k = open();
      const w = sendWrite(k);
      if (dirty) k.type(2, 0, 'Y');
      k.ackOutcome(w, 'merged', { revision: 'r-in' });
      vi.advanceTimersByTime(GATE_TIMEOUT_MS - 1);
      expect(k.session.awaitingPatch).toBe(true);
      vi.advanceTimersByTime(1);
      expect(k.session.awaitingPatch).toBe(false);
      expect(k.logs.at(-1)).toMatch(/^warn: no patch followed/);
      expect(k.session.baseRevision).toBe('r-in');
      expect(k.writes).toHaveLength(1);
      vi.advanceTimersByTime(COMMIT_DELAY_MS);
      // a dirty doc arms the commit timer: the core merges against the file again
      expect(k.writes).toHaveLength(dirty ? 2 : 1);
    }
  });

  row(70, 'EP-ED-70 in-flight/in-flight+dirty/conflicted/read-only+gate timeout is impossible: no gate', () => {
    for (const state of ['in-flight', 'in-flight+dirty', 'conflicted', 'read-only'] as const) {
      const k = inState(state);
      const posts = k.posts.length;
      vi.advanceTimersByTime(GATE_TIMEOUT_MS * 2);
      expect(k.session.awaitingPatch).toBe(false);
      expect(k.logs.some((line) => line.includes('no patch followed'))).toBe(false);
      expect(k.posts.length).toBe(posts);
    }
    // a load releases the gate: the late timeout is ignored
    const k = open();
    k.ackOutcome(sendWrite(k), 'merged', { revision: 'r-in' });
    k.reload('Fresh\n', 'r7', 5);
    vi.advanceTimersByTime(GATE_TIMEOUT_MS * 2);
    expect(k.logs.some((line) => line.includes('no patch followed'))).toBe(false);
  });
});

describe('the bridge and debug controls', () => {
  function bridge() {
    const sent: Record<string, unknown>[] = [];
    const b = new EditorBridge({ post: (m) => sent.push(m), request: () => Promise.resolve({ ok: true }) }, new KeystrokeMeter(new EventTarget()));
    b.receive({ type: 'loadPage', pageId: 'A', revision: 'r1', doc: { type: 'doc', content: [para('One'), para('Two')] }, readOnly: false, generation: 4 });
    const session = b.snapshot()!.session;
    const editor = makeEditor(session);
    session.attach(editor);
    return { b, sent, session, editor };
  }

  it('answers patch and flush with their replies', () => {
    const { b, editor } = bridge();
    expect(b.receive({ type: 'flush', pageId: 'A' })).toEqual({ requestId: null, dirty: false });
    expect(b.receive({ type: 'patch', pageId: 'A', fromRevision: 'r1', toRevision: 'r2', ops: [{ op: 'replace', id: 'b4-1', node: para('Agent') }] })).toEqual({ applied: true });
    expect(editor.state.doc.child(1).textContent).toBe('Agent');
    expect(b.receive({ type: 'patch', pageId: 'A', fromRevision: 'r1', toRevision: 'r3', ops: [] })).toEqual({ applied: false, reason: 'stale' });
    editor.commands.insertContent('X');
    expect(b.receive({ type: 'flush', pageId: 'A' })).toEqual({ requestId: 'w1', dirty: true });
    editor.destroy();
  });

  it('answers without a loaded page', () => {
    const b = new EditorBridge({ post: () => {}, request: () => Promise.reject(new Error('none')) }, new KeystrokeMeter(new EventTarget()));
    expect(b.receive({ type: 'flush', pageId: 'A' })).toEqual({ requestId: null, dirty: false });
    expect(b.receive({ type: 'patch', pageId: 'A', fromRevision: 'r1', toRevision: 'r2', ops: [] })).toEqual({ applied: false, reason: 'stale' });
  });

  it('runs the commits registered before a flush before it answers, so their execute reaches the host first', () => {
    const order: string[] = [];
    const b = new EditorBridge({ post: () => {}, request: () => Promise.reject(new Error('none')) }, new KeystrokeMeter(new EventTarget()));
    const unregister = registerBeforeFlush(() => order.push('title rename posted'));
    order.push(`flush answered ${JSON.stringify(b.receive({ type: 'flush', pageId: 'A' }))}`);
    unregister();
    expect(order).toEqual(['title rename posted', 'flush answered {"requestId":null,"dirty":false}']);
  });

  it('takes the generation of the host and refuses a load without one', () => {
    const { b, sent, session, editor } = bridge();
    expect(session.generation).toBe(4);
    expect(session.blockIds()).toEqual(['b4-0', 'b4-1']);
    b.receive({ type: 'loadPage', pageId: 'A', revision: 'r2', doc: { type: 'doc', content: [para('One')] }, readOnly: false });
    expect(sent.at(-1)).toMatchObject({ type: 'log', level: 'error' });
    b.receive({ type: 'loadPage', pageId: 'A', revision: 'r2', doc: { type: 'doc', content: [para('One')] }, readOnly: false, generation: 11 });
    expect(session.blockIds()).toEqual(['b11-0']);
    expect(b.snapshot()).toMatchObject({ revision: 'r2', pageId: 'A' });
    editor.destroy();
  });

  it('parks a load during a composition and applies it at compositionend, updating the snapshot then', () => {
    const { b, editor } = bridge();
    editor.view.dom.dispatchEvent(new Event('compositionstart'));
    b.receive({ type: 'loadPage', pageId: 'A', revision: 'r2', doc: { type: 'doc', content: [para('Newer')] }, readOnly: false, generation: 5 });
    expect(b.snapshot()!.revision).toBe('r1');
    editor.view.dom.dispatchEvent(new Event('compositionend'));
    expect(b.snapshot()!.revision).toBe('r2');
    expect(editor.state.doc.textContent).toBe('Newer');
    editor.destroy();
  });

  it('reports a page forced read-only by the schema fallback in the snapshot', () => {
    const { b, editor } = bridge();
    b.receive({ type: 'loadPage', pageId: 'A', revision: 'r2', doc: { type: 'doc', content: [para('One'), { type: 'noSuchBlock' }, para('Three')] }, readOnly: false, generation: 5 });
    expect(b.snapshot()!.readOnly).toBe(true);
    editor.destroy();
  });

  it('turns the debug controls on only with debugEnable, and holds only the commit timer', () => {
    const { b, session, editor } = bridge();
    editor.commands.insertContent('X');
    b.receive({ type: 'debugHold', commits: true });
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 2);
    // not enabled: the hold is ignored
    expect(session.pendingWrites).toBe(1);
    const replies: Array<Record<string, unknown>> = [];
    const second = new EditorBridge({ post: (m) => replies.push(m), request: () => Promise.resolve({ ok: true }) }, new KeystrokeMeter(new EventTarget()));
    expect(second).toBeDefined();
    b.receive({ type: 'debugEnable' });
    session.ack({ type: 'ack', requestId: 'w1', ok: true, outcome: 'applied', revision: 'r2' });
    b.receive({ type: 'debugHold', commits: true });
    editor.commands.insertContent('Y');
    vi.advanceTimersByTime(COMMIT_DELAY_MS * 4);
    expect(session.pendingWrites).toBe(0);
    // a flush still commits at once
    expect(session.flush('A')).toEqual({ requestId: 'w2', dirty: true });
    session.ack({ type: 'ack', requestId: 'w2', ok: true, outcome: 'applied', revision: 'r3' });
    // releasing the hold restarts the pending commit
    editor.commands.insertContent('Z');
    vi.advanceTimersByTime(COMMIT_DELAY_MS);
    expect(session.pendingWrites).toBe(0);
    b.receive({ type: 'debugHold', commits: false });
    expect(session.pendingWrites).toBe(0);
    vi.advanceTimersByTime(COMMIT_DELAY_MS);
    expect(session.pendingWrites).toBe(1);
    editor.destroy();
  });

  it('registers the debug handlers on a dispatch', () => {
    const dispatch = new Dispatch(() => {});
    registerDebugHandlers(dispatch);
    expect(dispatch.dispatch({ type: 'debugCommand', name: 'toggleBold', args: [] })).toEqual({ ok: false, error: 'Test mode is disabled' });
  });
});

describe('table widths at the bridge boundary', () => {
  const table = (widths: number[] | null): DocNode => ({
    type: 'table',
    attrs: widths ? { widths } : {},
    content: [{ type: 'tableRow', content: widths ? widths.map(() => ({ type: 'tableCell', content: [para('c')] })) : [] }],
  });

  it('gives the cells their widths at load and the table its widths in the write', () => {
    const doc: DocNode = { type: 'doc', content: [para('Intro'), table([120, 240])] };
    const k = open(doc);
    const cell = k.editor.state.doc.child(1).child(0).child(0);
    expect(cell.attrs.colwidth).toEqual([120]);
    k.type(0, 0, 'X');
    k.session.commit();
    // only the paragraph changed: the table is not in the write
    expect(k.writes[0]!.blocks.map((b) => b.id)).toEqual(['b1-0']);
    // a block of the write that holds a table carries widths and no colwidth
    const tableWrite = open(doc);
    tableWrite.editor.commands.setTextSelection(insideBlock(tableWrite.editor, 1, 0) + 2);
    tableWrite.editor.commands.insertContent('Z');
    tableWrite.session.commit();
    const block = tableWrite.writes[0]!.blocks.find((b) => b.id === 'b1-1')!.node;
    expect(block.attrs?.widths).toEqual([120, 240]);
    expect(JSON.stringify(block)).not.toContain('colwidth"');
    // and the conflict copy gets the same shape
    tableWrite.ackOutcome(tableWrite.writes[0]!, 'conflict', { conflict: { file: 'c.md' } });
    expect(JSON.stringify(tableWrite.requests[0]!.doc)).not.toContain('colwidth"');
  });

  it('converts the nodes of a patch', () => {
    const k = open('One\n');
    expect(k.patch([{ op: 'insert', id: 'h1-0', after: 'b1-0', node: table([90]) }], 'r2')).toEqual({ applied: true });
    expect(k.editor.state.doc.child(1).child(0).child(0).attrs.colwidth).toEqual([90]);
    expect(k.session.phase).toBe('clean');
  });
});

describe('coverage', () => {
  it('has a test for every editor row of the protocol', () => {
    expect([...names.keys()].sort((a, b) => a - b)).toHaveLength(70);
    expect([...names.keys()].filter((number) => !covered.has(number))).toEqual([]);
  });
});
