// The state of one loaded page between the editor and the host (spec/EDIT-PROTOCOL.md, section 5).
//
// What the session holds: the block ids, the baseline the host has acknowledged (blocks, ids and document
// attributes), the base revision, at most one write in flight, the commit timer, and the flags of the table:
// composing (an IME session is open), awaiting the patch that follows a merged ack (gate G), a refused patch
// that owes a resync, a parked loadPage, and the conflict.
//
// The primary state is derived from them, never stored: conflicted, read-only, in-flight(+dirty), dirty,
// clean (`phase`). A page is dirty while the document differs from the baseline. Nothing is marked clean
// except an ok ack, and an ack moves the baseline only to the state its own write carried, so an
// acknowledgement of an older write never clears a newer edit.
import type { Editor, EditorEvents, JSONContent } from '@tiptap/core';
import { EditorState } from '@tiptap/pm/state';
import type { Plugin } from '@tiptap/pm/state';
import type { Node as PMNode } from '@tiptap/pm/model';
import { colwidthsToTableWidths, tableWidthsToColwidths } from '../app/editor/TableLayout';
import type { DocNode } from '../core/model';
import {
  blockIds,
  createBlockIdentityPlugin,
  diffBlocks,
  docAttrsOf,
  IdSource,
  isClean,
  resetBlockIds,
  sameAttrs,
  savedBlockCount,
  snapshotBlocks,
  withBlockIds,
} from './blockIdentity';
import type { BlockSnapshot } from './blockIdentity';
import { isCommitHeld, onCommitHoldChange } from './debug';
import type {
  AckMessage,
  ConflictStateMessage,
  FlushReply,
  PageLoad,
  PatchMessage,
  PatchReply,
  ResyncMessage,
  Revision,
  WriteMessage,
} from './protocol';

export const COMMIT_DELAY_MS = 250;
// how long the editor holds its writes after a merged ack for the patch that follows it (CP-2)
export const GATE_TIMEOUT_MS = 2000;
// set on the transaction of an applied patch: it is not an edit of the user
export const PATCH_META = 'basaPatch';

export interface SessionOutput {
  post(message: WriteMessage | ResyncMessage): void;
  // a message the host answers; conflictState is the only one
  request(message: ConflictStateMessage): Promise<unknown>;
  log(level: 'info' | 'warn' | 'error', text: string): void;
  // a load for the loaded page was applied (after any wait for a composition to end)
  loaded?(session: PageSession): void;
}

// what a host ack carries; `outcome` may be absent in an ack of an older host, ok then decides
export type AckInput = Omit<AckMessage, 'outcome'> & Partial<Pick<AckMessage, 'outcome'>>;

export type Phase = 'conflicted' | 'read-only' | 'in-flight+dirty' | 'in-flight' | 'dirty' | 'clean';

interface InFlight {
  requestId: string;
  snapshot: BlockSnapshot;
}

// the copy is owed (not sent, deferred, or its reply failed), pending (sent, no reply yet) or sent (the host
// confirmed it holds the whole doc)
interface Conflict {
  file: string | null;
  requestId: string;
  copy: 'owed' | 'pending' | 'sent';
}

type Timer = ReturnType<typeof setTimeout>;

const STALE: PatchReply = { applied: false, reason: 'stale' };

export class PageSession {
  readonly pageId: string;
  readonly ids: IdSource;
  baseRevision: Revision;
  lastError: string | null = null;
  conflictCopies: string[];
  private load: PageLoad;
  private editor: Editor | null = null;
  private forcedReadOnly = false;
  private baseline: BlockSnapshot = { ids: [], nodes: [], attrs: {} };
  private inflight: InFlight | null = null;
  private seq = 0;
  private conflictRecord: Conflict | null = null;
  private composing = false;
  private resyncOwed = false;
  private parked: PageLoad | null = null;
  private gate: Timer | null = null;
  private commitTimer: Timer | null = null;
  private closed = false;
  private unlisten: Array<() => void> = [];
  private readonly listeners = new Set<() => void>();

  constructor(
    load: PageLoad,
    private readonly out: SessionOutput,
  ) {
    this.pageId = load.pageId;
    this.load = load;
    this.baseRevision = load.revision;
    this.conflictCopies = load.conflictCopies ?? [];
    this.ids = new IdSource(load.generation);
  }

  // the plugin that keeps the ids, installed in the editor as one of its extensions
  plugin(): Plugin {
    return createBlockIdentityPlugin(this.ids);
  }

  // ---- what the shell and the debug surface read ----
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private notify(): void {
    for (const listener of this.listeners) listener();
  }

  // the page as the host last sent it (and the session applied it)
  get currentLoad(): PageLoad {
    return this.load;
  }

  get readOnly(): boolean {
    return this.load.readOnly || this.forcedReadOnly;
  }

  get conflicted(): boolean {
    return this.conflictRecord !== null;
  }

  get conflictFile(): string | null {
    return this.conflictRecord?.file ?? null;
  }

  get isComposing(): boolean {
    return this.composing;
  }

  get awaitingPatch(): boolean {
    return this.gate !== null;
  }

  get generation(): number {
    return this.ids.generation;
  }

  get pendingWrites(): number {
    return this.inflight ? 1 : 0;
  }

  // the top-level blocks of the page as the host last acknowledged them
  get acknowledgedBlockCount(): number {
    return this.baseline.ids.length;
  }

  // the ids of the saved top-level blocks right now
  blockIds(): string[] {
    const editor = this.editor;
    if (!editor || editor.isDestroyed) return [];
    return [...blockIds(editor.state)].slice(0, savedBlockCount(editor.state.doc));
  }

  isDirty(state: EditorState): boolean {
    return !isClean(diffBlocks(this.baseline, snapshotBlocks(state)));
  }

  // the primary state of the table, derived in the order of section 3.3
  get phase(): Phase {
    if (this.conflictRecord) return 'conflicted';
    if (this.readOnly) return 'read-only';
    const editor = this.liveEditor();
    if (this.inflight) return editor && this.differs(this.inflight.snapshot) ? 'in-flight+dirty' : 'in-flight';
    return editor && this.differs(this.baseline) ? 'dirty' : 'clean';
  }

  savedBlockCount(state: EditorState): number {
    return savedBlockCount(state.doc);
  }

  private liveEditor(): Editor | null {
    return this.editor && !this.editor.isDestroyed ? this.editor : null;
  }

  private differs(snapshot: BlockSnapshot): boolean {
    const editor = this.liveEditor();
    return !!editor && !isClean(diffBlocks(snapshot, snapshotBlocks(editor.state)));
  }

  // ---- the editor ----

  // the editor is in the window: it gets the page, and the session listens to it
  attach(editor: Editor): void {
    this.detach();
    this.closed = false;
    this.editor = editor;
    this.fill(this.load);
    if (this.forcedReadOnly) this.out.loaded?.(this);
    const update = ({ transaction, appendedTransactions }: EditorEvents['update']): void => {
      // a patch is the host's change, not an edit of the user
      if (transaction.getMeta(PATCH_META)) return;
      if (!transaction.docChanged && !appendedTransactions.some((tr) => tr.docChanged)) return;
      this.armTimer();
    };
    editor.on('update', update);
    const dom = editor.view.dom;
    const start = (): void => {
      this.composing = true;
    };
    const end = (): void => this.compositionEnd();
    dom.addEventListener('compositionstart', start);
    dom.addEventListener('compositionend', end);
    const stopHold = onCommitHoldChange((held) => {
      if (held) this.clearTimer();
      else if (this.differs(this.inflight?.snapshot ?? this.baseline)) this.armTimer();
    });
    this.unlisten = [
      () => editor.off('update', update),
      () => dom.removeEventListener('compositionstart', start),
      () => dom.removeEventListener('compositionend', end),
      stopHold,
    ];
  }

  private detach(): void {
    this.clearTimer();
    this.releaseGate();
    for (const stop of this.unlisten) stop();
    this.unlisten = [];
    this.editor = null;
    this.composing = false;
  }

  // the editor holds the page (as the host sent it): ids start positional, the baseline is the page
  private adopt(editor: Editor): void {
    const ids = this.ids.restart(editor.state.doc.childCount);
    editor.view.dispatch(resetBlockIds(editor.state, ids));
    this.baseline = snapshotBlocks(editor.state);
  }

  // puts the page into the editor with a state of its own (so undo never reaches the page that was there
  // before) and adopts it. Content the schema does not take as it is goes through tiptap, which mends it:
  // if that changes the number of top-level blocks the host's positional ids would not match, the page is
  // forced read-only (EP-ED-53)
  private fill(load: PageLoad): void {
    const editor = this.editor!;
    const content = tableWidthsToColwidths(load.doc);
    this.forcedReadOnly = false;
    try {
      editor.view.updateState(EditorState.create({ doc: editor.schema.nodeFromJSON(content), plugins: editor.state.plugins }));
    } catch {
      editor.commands.setContent(content as JSONContent, { emitUpdate: false });
      editor.view.updateState(EditorState.create({ doc: editor.state.doc, plugins: editor.state.plugins }));
    }
    this.adopt(editor);
    const expected = savedCount(load.doc);
    if (savedBlockCount(editor.state.doc) !== expected) {
      this.forcedReadOnly = true;
      editor.setEditable(false, false);
      this.out.log('error', `page ${this.pageId} does not fit the schema: ${savedBlockCount(editor.state.doc)} blocks instead of ${expected}, it is read-only`);
    }
  }

  // ---- loading ----

  // the host sent the loaded page again. false when a composition is open: the load waits for it (CP-14)
  receiveLoad(load: PageLoad): boolean {
    if (load.pageId !== this.pageId) throw new Error('a session takes the loads of its own page');
    if (this.composing && this.liveEditor()) {
      this.parked = load;
      return false;
    }
    this.applyLoad(load);
    return true;
  }

  private applyLoad(load: PageLoad): void {
    const editor = this.liveEditor();
    if (editor && this.hasUnsent()) this.out.log('error', `loadPage for ${this.pageId} discarded unsent edits`);
    const wasConflicted = this.conflictRecord !== null;
    this.clearTimer();
    this.releaseGate();
    this.inflight = null;
    this.conflictRecord = null;
    this.resyncOwed = false;
    this.parked = null;
    this.lastError = null;
    this.load = load;
    this.baseRevision = load.revision;
    this.ids.generation = load.generation;
    this.conflictCopies = load.conflictCopies ?? [];
    if (editor) {
      this.fill(load);
      if (wasConflicted && !this.forcedReadOnly) editor.setEditable(!load.readOnly, false);
    }
    this.notify();
    this.out.loaded?.(this);
  }

  // another page replaces this one: what was not saved is dropped, and said so (EP-ED-59, EP-ED-60)
  discard(): void {
    if (!this.closed && this.liveEditor()) {
      if (this.conflictRecord) {
        if (this.conflictRecord.copy !== 'sent') this.out.log('error', `page ${this.pageId} was replaced before its conflict copy was written`);
      } else if (this.inflight || this.hasUnsent()) {
        this.out.log('error', `page ${this.pageId} was replaced with edits not yet saved`);
      }
    }
    this.close();
  }

  // the editor is leaving the window (EP-ED-66..68): one last commit, a tail behind a write in flight is lost
  unmount(): void {
    if (!this.closed && this.liveEditor()) {
      if (!this.inflight) this.commit();
      if (this.hasUnsent()) this.out.log('error', `page ${this.pageId} left with edits not yet saved`);
    }
    this.close();
  }

  private close(): void {
    this.closed = true;
    this.inflight = null;
    this.parked = null;
    this.detach();
  }

  // the doc differs from what the host will have once the write in flight lands (or from the baseline)
  private hasUnsent(): boolean {
    if (this.conflictRecord || this.readOnly) return false;
    return this.differs(this.inflight?.snapshot ?? this.baseline);
  }

  // ---- commit ----

  private clearTimer(): void {
    if (this.commitTimer) clearTimeout(this.commitTimer);
    this.commitTimer = null;
  }

  // the commit timer: runs after COMMIT_DELAY_MS without an edit. The debug hold stops only this timer, a
  // flush or Mod-S still commits at once
  private armTimer(): void {
    this.clearTimer();
    if (this.closed || this.gate || this.conflictRecord || this.readOnly) return;
    this.commitTimer = setTimeout(() => {
      this.commitTimer = null;
      if (isCommitHeld()) return;
      this.commit();
    }, COMMIT_DELAY_MS);
  }

  // sends the blocks that differ from what the host acknowledged, as the one write in flight. null when
  // nothing changed, a write is in flight, a patch is awaited, the page is conflicted or read-only
  commit(): string | null {
    this.clearTimer();
    const editor = this.liveEditor();
    if (!editor || this.closed || this.readOnly || this.conflictRecord || this.gate || this.inflight) return null;
    const current = snapshotBlocks(editor.state);
    const diff = diffBlocks(this.baseline, current);
    if (isClean(diff)) return null;
    const requestId = `w${++this.seq}`;
    this.inflight = { requestId, snapshot: current };
    this.out.post({
      type: 'write',
      requestId,
      pageId: this.pageId,
      baseRevision: this.baseRevision,
      blocks: diff.changed.map(({ id, node }) => ({ id, node: colwidthsToTableWidths(node.toJSON() as DocNode) })),
      ...(diff.order ? { order: diff.order } : {}),
      ...(diff.attrs ? { docAttrs: diff.attrs } : {}),
    });
    return requestId;
  }

  // ---- the ack ----

  ack(message: AckInput): void {
    const entry = this.inflight;
    if (this.closed || !entry || entry.requestId !== message.requestId) {
      this.out.log('warn', `ack for unknown write ${message.requestId}`);
      return;
    }
    this.inflight = null;
    if (message.ok === true) {
      if (typeof message.revision !== 'string') {
        this.reject(entry, 'bad_ack', 'successful ack missing string revision');
        return;
      }
      this.baseline = entry.snapshot;
      this.baseRevision = message.revision;
      this.lastError = null;
      if (message.outcome === 'merged') {
        // a patch from the retained revision always follows: no write until it was handled (CP-2)
        this.clearTimer();
        this.gate = setTimeout(() => {
          this.gate = null;
          this.out.log('warn', `no patch followed the merged ack of ${entry.requestId}`);
          if (this.hasUnsent()) this.armTimer();
        }, GATE_TIMEOUT_MS);
      } else if (this.hasUnsent()) this.armTimer();
      return;
    }
    if (message.outcome === 'conflict') {
      this.enterConflict(entry, message.conflict?.file ?? null);
      return;
    }
    this.reject(entry, message.code, message.error);
  }

  private reject(entry: InFlight, code: string | undefined, error: string | undefined): void {
    this.lastError = code ? `${code}: ${error ?? 'the host refused the write'}` : (error ?? 'the host refused the write');
    this.out.log('error', `write ${entry.requestId} failed: ${this.lastError}`);
  }

  private releaseGate(): boolean {
    if (!this.gate) return false;
    clearTimeout(this.gate);
    this.gate = null;
    return true;
  }

  // ---- conflict ----

  // the file keeps the other version and the host holds the edits of this write in a copy: the editor stops
  // being editable and sends its whole current doc, so the copy holds what the user typed after the write
  private enterConflict(entry: InFlight, file: string | null): void {
    this.clearTimer();
    this.resyncOwed = false;
    this.conflictRecord = { file, requestId: entry.requestId, copy: 'owed' };
    this.liveEditor()?.setEditable(false, false);
    this.out.log('warn', `write ${entry.requestId} conflicted${file ? `, the copy is ${file}` : ''}`);
    this.notify();
    // during a composition the doc does not hold the composed text yet: compositionend sends it
    if (!this.composing) this.sendConflictState();
  }

  private sendConflictState(): void {
    const conflict = this.conflictRecord;
    const editor = this.liveEditor();
    if (!conflict || !editor || conflict.copy === 'pending') return;
    conflict.copy = 'pending';
    const failed = (why: string): void => {
      if (this.conflictRecord !== conflict) return;
      conflict.copy = 'owed';
      this.out.log('warn', `the conflict copy was not updated: ${why}`);
    };
    let reply: Promise<unknown>;
    try {
      reply = this.out.request({ type: 'conflictState', pageId: this.pageId, requestId: conflict.requestId, doc: this.wholeDoc(editor) });
    } catch (error) {
      failed(error instanceof Error ? error.message : String(error));
      return;
    }
    reply.then(
      (value) => {
        if (this.conflictRecord !== conflict) return;
        if (typeof value === 'object' && value !== null && 'ok' in value && value.ok === true) conflict.copy = 'sent';
        else failed('the host answered not ok');
      },
      (error: unknown) => failed(error instanceof Error ? error.message : String(error)),
    );
  }

  // the whole current doc as the host stores it: no editor-only trailing empty lines, the document attributes
  private wholeDoc(editor: Editor): DocNode {
    const doc = editor.state.doc;
    const content: DocNode[] = [];
    for (let i = 0, count = savedBlockCount(doc); i < count; i++) content.push(doc.child(i).toJSON() as DocNode);
    const attrs = docAttrsOf(doc);
    return colwidthsToTableWidths({ type: 'doc', ...(Object.keys(attrs).length ? { attrs } : {}), content });
  }

  // ---- composition ----

  private compositionEnd(): void {
    this.composing = false;
    if (this.closed) return;
    if (this.conflictRecord) {
      if (this.conflictRecord.copy === 'owed') this.sendConflictState();
    }
    if (this.parked) {
      const load = this.parked;
      this.applyLoad(load);
      return;
    }
    if (this.resyncOwed) {
      this.resyncOwed = false;
      this.out.post({ type: 'resync', pageId: this.pageId });
    }
  }

  // ---- flush ----

  flush(pageId: string): FlushReply {
    if (pageId !== this.pageId || this.closed) {
      this.out.log('warn', `flush for ${pageId}, which is not the loaded page`);
      return { requestId: null, dirty: false };
    }
    if (this.conflictRecord) {
      if (this.conflictRecord.copy === 'owed') this.sendConflictState();
      return { requestId: null, dirty: true };
    }
    if (this.readOnly) return { requestId: null, dirty: false };
    if (this.inflight) return { requestId: this.inflight.requestId, dirty: true };
    if (this.gate) return { requestId: null, dirty: this.differs(this.baseline) };
    const requestId = this.commit();
    if (requestId) return { requestId, dirty: true };
    return { requestId: null, dirty: this.differs(this.baseline) };
  }

  // ---- patch ----

  patch(message: PatchMessage): PatchReply {
    const hadGate = message.pageId === this.pageId && this.releaseGate();
    let reply: PatchReply;
    try {
      reply = this.decide(message);
    } catch (error) {
      this.out.log('error', `patch failed: ${error instanceof Error ? error.message : String(error)}`);
      reply = STALE;
    }
    if (reply.reason === 'dirty_target') this.commit();
    else if (hadGate && this.hasUnsent()) this.armTimer();
    return reply;
  }

  private decide(message: PatchMessage): PatchReply {
    const editor = this.liveEditor();
    // 1. the page and the schema
    if (message.pageId !== this.pageId || !editor || this.closed || this.conflictRecord) return STALE;
    if (typeof message.fromRevision !== 'string' || typeof message.toRevision !== 'string' || !Array.isArray(message.ops)) return STALE;
    if (message.docAttrs !== undefined && (typeof message.docAttrs !== 'object' || message.docAttrs === null || Array.isArray(message.docAttrs))) return STALE;
    const built = new Map<number, PMNode>();
    message.ops.forEach((op, index) => {
      if (typeof op !== 'object' || op === null || typeof op.id !== 'string') throw new Error('a patch operation needs an id');
      if (op.op === 'replace' || op.op === 'insert') built.set(index, editor.schema.nodeFromJSON(tableWidthsToColwidths(op.node)));
      else if (op.op !== 'delete') throw new Error('unknown patch operation');
    });
    // 2. 3. 4.
    if (this.inflight) return { applied: false, reason: 'inflight' };
    if (this.composing) {
      // a read-only page has no IME input: if the flag is set anyway the patch is refused as stale (EP-ED-41)
      if (this.readOnly) return STALE;
      this.resyncOwed = true;
      return { applied: false, reason: 'composing' };
    }
    if (message.fromRevision !== this.baseRevision) return STALE;
    // 5. the targets are the baseline's, the anchors are there, the document attributes are the baseline's
    const dirty: PatchReply = { applied: false, reason: 'dirty_target' };
    const state = editor.state;
    if (message.docAttrs !== undefined && !sameAttrs(docAttrsOf(state.doc), this.baseline.attrs)) return dirty;
    const tr = state.tr;
    const docIds = [...blockIds(state)];
    const base = { ids: [...this.baseline.ids], nodes: [...this.baseline.nodes] };
    const offsetOf = (index: number): number => {
      let offset = 0;
      for (let i = 0; i < index; i++) offset += tr.doc.child(i).nodeSize;
      return offset;
    };
    for (const [index, op] of message.ops.entries()) {
      if (op.op === 'insert') {
        const afterDoc = op.after === null ? -1 : docIds.indexOf(op.after);
        const afterBase = op.after === null ? -1 : base.ids.indexOf(op.after);
        if ((op.after !== null && (afterDoc < 0 || afterBase < 0)) || docIds.includes(op.id) || base.ids.includes(op.id)) return dirty;
        const node = built.get(index)!;
        tr.insert(offsetOf(afterDoc + 1), node);
        docIds.splice(afterDoc + 1, 0, op.id);
        base.ids.splice(afterBase + 1, 0, op.id);
        base.nodes.splice(afterBase + 1, 0, node);
        continue;
      }
      const inDoc = docIds.indexOf(op.id);
      const inBase = base.ids.indexOf(op.id);
      if (inDoc < 0 || inBase < 0 || !tr.doc.child(inDoc).eq(base.nodes[inBase]!)) return dirty;
      const from = offsetOf(inDoc);
      const old = tr.doc.child(inDoc);
      if (op.op === 'replace') {
        const node = built.get(index)!;
        tr.replaceWith(from, from + old.nodeSize, node);
        base.nodes[inBase] = node;
      } else {
        tr.delete(from, from + old.nodeSize);
        docIds.splice(inDoc, 1);
        base.ids.splice(inBase, 1);
        base.nodes.splice(inBase, 1);
      }
    }
    if (message.docAttrs !== undefined)
      for (const name of Object.keys(state.doc.attrs)) tr.setDocAttribute(name, message.docAttrs[name] ?? null);
    withBlockIds(tr, docIds);
    tr.setMeta('addToHistory', false).setMeta(PATCH_META, true);
    editor.view.dispatch(tr);
    this.baseline = {
      ids: base.ids,
      nodes: base.nodes,
      attrs: message.docAttrs !== undefined ? docAttrsOf(editor.state.doc) : this.baseline.attrs,
    };
    this.baseRevision = message.toRevision;
    return { applied: true };
  }
}

// the number of top-level blocks of a host doc that count as the page: its trailing empty lines do not
function savedCount(doc: DocNode): number {
  const blocks = doc.content ?? [];
  let count = blocks.length;
  while (count > 0 && blocks[count - 1]!.type === 'paragraph' && !(blocks[count - 1]!.content?.length)) count--;
  return count;
}
