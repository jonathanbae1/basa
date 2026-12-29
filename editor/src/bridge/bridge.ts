// The web view's side of bridge v1 (spec/BRIDGE.md).
//
//   JS -> host: window.webkit.messageHandlers.basa.postMessage(msg), or the console when there is no
//               host (a plain browser), so the bundle can be opened and tested without a native host.
//   host -> JS: await window.basaStartup before calling window.basa.receive(msg).
//               `ready` follows the first loadPage, not the page load.
import type { Editor } from '@tiptap/core';
import { commitBeforeFlush } from '../app/editor/commits';
import { setEmbedTransport } from '../app/editor/HtmlEmbed';
import { mediaNodes } from '../app/editor/Media';
import { debugState, recordDebugToast, registerDebugHandlers, setDebugTestMode } from './debug';
import { Dispatch } from './dispatch';
import type { DocNode, PageId } from '../core/model';
import { notifyFilesChanged } from '../host/attachments';
import { BridgeHost } from '../host/bridgeHost';
import { hostContext } from '../host/hostContext';
import type { Transport } from '../host/bridgeHost';
import { setHost } from '../host/EditorHost';
import { applyMirror, getMirror } from '../host/mirror';
import type { MirrorPage } from '../host/mirror';
import { afterNextRender, KeystrokeMeter } from './metrics';
import { PageSession } from './pageSession';
import type { SessionOutput } from './pageSession';
import type { AckMessage, FlushReply, PageLoad, PatchMessage, PatchReply, Revision, ViewState } from './protocol';
import { PageChrome } from './chrome';
import { cancelViewFollow, pageScroller, parseViewState, readViewState, restoreViewState, scrollToTop } from './viewState';
import { FormatBar } from '../touch/formatBar';
import { nativeFormatBar } from '../touch/keyboardBar';

export interface LoadedPage {
  pageId: PageId;
  revision: Revision;
  doc: DocNode;
  readOnly: boolean;
  readOnlyReason?: string;
  conflictCopies?: string[];
  // the host just made this page (New page) and nothing was written to it: the shell offers its templates
  fresh?: boolean;
  // an explicit locator for a first arrival; never carried on a reload of the open page or a history restore
  find?: string;
  anchor?: string;
  session: PageSession;
}

declare global {
  interface Window {
    basaStartup?: Promise<void>;
    basa?: { receive(message: unknown): unknown };
    webkit?: { messageHandlers?: { basa?: { postMessage(message: unknown): unknown } } };
  }
}

export function createTransport(): Transport {
  const handler = window.webkit?.messageHandlers?.basa;
  if (handler)
    return {
      request: (message) => Promise.resolve(handler.postMessage(message)),
      post: (message) => {
        // WKScriptMessageHandlerWithReply answers with a promise, nothing here waits for it
        Promise.resolve(handler.postMessage(message)).catch(() => {});
      },
    };
  return { post: (message) => console.info('[basa -> host]', JSON.stringify(message)), request: () => Promise.reject(new Error('No host bridge')) };
}


export class EditorBridge {
  readonly host: BridgeHost;
  private page: LoadedPage | null = null;
  readonly dispatch = new Dispatch((type) => this.host.log('warn', `unknown host message ${type}`));
  private editor: Editor | null = null;
  private readyPosted = false;
  // where the page being loaded opens, taken by `filled`; null opens it at its top
  private pendingView: ViewState | null = null;
  private pendingTask: number | null = null;
  // a `focus: "start"` load parked during composition: applied when the load is
  private pendingFocusStart = false;
  // the page the editor has been filled with: only then are scroller and selection those of the page
  private filledPageId: string | null = null;
  private readonly listeners = new Set<() => void>();
  // the iPhone's bar above the keyboard, off until the host sends `formatBar`
  private readonly formatBar: FormatBar;
  // the iPhone shell's glass over the page and the page's scroll offset for it, off until the host sends `chrome`
  private readonly chrome: PageChrome;

  constructor(
    private readonly transport: Transport,
    private readonly meter: KeystrokeMeter,
    private readonly nowMs: () => number = () => performance.now(),
  ) {
    this.host = new BridgeHost(hostContext(transport, this.dispatch), () => this.page?.pageId ?? null);
    setHost(this.host);
    // The host enables the test-only debug handlers with debugEnable.
    setEmbedTransport(transport);
    this.host.ctx.toastTaps.add(recordDebugToast);
    registerDebugHandlers(this.dispatch, () => this.editor);
    this.dispatch.register('debugEnable', () => setDebugTestMode(true));
    this.formatBar = new FormatBar((state) => this.transport.post({ ...state }));
    this.dispatch.register('formatBar', (m) => this.formatBar.enable(m.enabled === true));
    this.dispatch.register('format', (m) => this.formatBar.run(m));
    this.chrome = new PageChrome((report) => this.transport.post({ ...report }));
    this.dispatch.register('chrome', (m) => this.chrome.set(m));
    this.dispatch.register('scrollToTop', (m) => this.chrome.scrollToTop(m.pageId));
    this.dispatch.register('loadPage', (m) => this.loadPage(m));
    // The host has finished the leave protocol. A warm native route must
    // detach the page, so even Back to the same ID is a new arrival.
    this.dispatch.register('unloadPage', ({ pageId }) => {
      if (!this.page || this.page.pageId !== pageId) return false;
      this.page.session.discard();
      cancelViewFollow();
      this.chrome.detach();
      this.formatBar.attach(null);
      this.page = this.editor = this.filledPageId = this.pendingView = null;
      this.pendingTask = null;
      this.pendingFocusStart = false;
      this.changed();
      return true;
    });
    this.dispatch.register('revealTask', ({ pageId, index }) => {
      if (!this.page || this.page.pageId !== pageId || typeof index !== 'number' ||
          !Number.isSafeInteger(index) || index < 0) return false;
      if (this.editor && this.filledPageId === pageId) return this.revealTask(this.editor, index);
      // Ordered host delivery follows loadPage, but React may not have mounted the editor yet.
      this.pendingTask = index;
      return true;
    });
    this.dispatch.register('openIconPicker', (m) => {
      if (typeof m.pageId !== 'string') throw new Error('openIconPicker needs pageId');
      if (this.page?.pageId === m.pageId && !this.page.readOnly)
        window.dispatchEvent(new CustomEvent('basa:openIconPicker', { detail: m.pageId }));
    });
    // A native file offer can arrive as URIs without any WebKit File objects.
    // The host checks the destination before storage, then sends only stored metadata.
    this.dispatch.register('dropFiles', ({ pageId, x, y, files }) => {
      const editor = this.editor;
      if (!editor?.isEditable || editor.isDestroyed || this.page?.readOnly || this.filledPageId !== pageId ||
          typeof x !== 'number' || typeof y !== 'number') return false;
      const target = document.elementFromPoint(x, y);
      if (!target || target.closest('iframe, input, textarea, [contenteditable=true]') && !editor.view.dom.contains(target)) return false;
      if (files === undefined) return true;
      if (!Array.isArray(files) || !files.length) return false;
      const hit = editor.view.dom.contains(target) ? editor.view.posAtCoords({ left: x, top: y }) : null;
      return editor.commands.insertContentAt(hit?.pos ?? editor.state.doc.content.size, mediaNodes(files));
    });
    this.dispatch.register('insertMarkdown', ({ pageId, markdown }) => {
      const editor = this.editor;
      return !!editor?.isEditable && !editor.isDestroyed && !this.page?.readOnly && this.filledPageId === pageId &&
        typeof markdown === 'string' && !!markdown.trim() && editor.commands.insertMarkdown(markdown);
    });
    this.dispatch.register('patch', (m) => this.patch(m as unknown as PatchMessage));
    this.dispatch.register('flush', (m) => this.flush(m.pageId));
    this.dispatch.register('filesChanged', (m) => {
      if (Array.isArray(m.paths)) notifyFilesChanged(m.paths.filter((path): path is string => typeof path === 'string'));
    });
    this.dispatch.register('mirror', (m) => applyMirror(m.pages as MirrorPage[]));
    this.dispatch.register('ack', (m) => this.ack(m as unknown as AckMessage));
    this.dispatch.register('getMetrics', () => { const report = this.meter.report(); this.transport.post({ type: 'metrics', keystroke: report.primary, keystrokeDetail: report }); });
    this.dispatch.register('debugState', () => this.transport.post(debugState(this.editor, this.page)));
  }

  // ---- what the shell renders ----
  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  snapshot = (): LoadedPage | null => this.page;

  private changed(): void {
    for (const listener of this.listeners) listener();
  }

  // ---- host -> JS ----
  receive(message: unknown): unknown {
    try {
      if (typeof message !== 'object' || message === null || typeof (message as { type?: unknown }).type !== 'string')
        throw new Error('a host message needs a string type');
      const typed = message as { type: string } & Record<string, unknown>;
      return this.dispatch.dispatch(typed);
    } catch (error) {
      this.host.log('error', `host message failed: ${error instanceof Error ? error.message : String(error)}`);
    }
  }

  private loadPage(message: Record<string, unknown>): void {
    const { pageId, revision, doc, readOnly, readOnlyReason, conflictCopies, generation, restore, fresh, focus, find, anchor } = message;
    if (typeof pageId !== 'string' || typeof revision !== 'string' ||
        typeof doc !== 'object' || doc === null || Array.isArray(doc) ||
        !('type' in doc) || doc.type !== 'doc' || typeof readOnly !== 'boolean' ||
        (readOnlyReason !== undefined && typeof readOnlyReason !== 'string'))
      throw new Error('loadPage needs pageId, revision, doc and readOnly');
    // the generation comes from the host's vault-wide counter, the editor does not count loads (CP-1)
    if (typeof generation !== 'number' || !Number.isInteger(generation) || generation < 0)
      throw new Error('loadPage needs the generation of the host');
    if (conflictCopies !== undefined && (!Array.isArray(conflictCopies) || conflictCopies.some((copy) => typeof copy !== 'string')))
      throw new Error('loadPage conflictCopies is a list of file names');
    if (fresh !== undefined && typeof fresh !== 'boolean') throw new Error('loadPage fresh is a boolean');
    if (focus !== undefined && focus !== 'start') throw new Error('loadPage focus is "start"');
    if (find !== undefined && typeof find !== 'string') throw new Error('loadPage find is a string');
    if (anchor !== undefined && typeof anchor !== 'string') throw new Error('loadPage anchor is a string');
    const view = restore === undefined ? null : parseViewState(restore);
    if (restore !== undefined && !view) throw new Error('loadPage restore is a scrollTop and an optional selection');
    const locator = this.page?.pageId !== pageId && restore === undefined
      ? { ...(find === undefined ? {} : { find }), ...(anchor === undefined ? {} : { anchor }) }
      : {};
    const load: PageLoad = {
      pageId, revision, doc: doc as DocNode, readOnly, generation,
      ...(readOnlyReason === undefined ? {} : { readOnlyReason }),
      ...(conflictCopies === undefined ? {} : { conflictCopies: conflictCopies as string[] }),
      ...(fresh === true ? { fresh: true } : {}),
      ...locator,
    };
    if (this.page?.pageId === pageId) {
      // a reload is not a first arrival: the locator of the arrival has served and a new one is not replayed
      if (this.page.find !== undefined || this.page.anchor !== undefined) {
        const { find: _find, anchor: _anchor, ...rest } = this.page;
        this.page = rest;
        this.changed();
      }
      // applied now, or when the composition in progress ends: SessionOutput.loaded then updates the snapshot
      const applied = this.page.session.receiveLoad(load);
      // a reload of the open page is not the host's new page any more: what filled it (a template) or changed it leaves
      // nothing for "Start with a template" to offer
      if (this.page.fresh && fresh !== true) {
        const { fresh: _mark, ...rest } = this.page;
        this.page = rest;
        this.changed();
      }
      // the host asks for the caret at the start of the body (a template filled the page behind the editor); while a
      // load is parked for a composition, wait until it is applied so the IME session is not disturbed
      if (focus === 'start') {
        if (applied) this.editor?.commands.focus('start');
        else this.pendingFocusStart = true;
      } else if (!applied) {
        this.pendingFocusStart = false;
      }
      return;
    }
    // another page: what the previous one had not saved is dropped (the host flushes before it switches). Only this
    // load restores; a reload of the open page (above) keeps the reader where they are
    this.page?.session.discard();
    // the restore of the page being left must not pull the scroller back while the next one loads, and its scrolling
    // is not the next page's
    cancelViewFollow();
    this.chrome.detach();
    this.page = { ...pageOf(load), session: new PageSession(load, this.sessionOutput()) };
    this.pendingView = view;
    this.pendingTask = null;
    this.pendingFocusStart = false;
    this.changed();
  }

  private sessionOutput(): SessionOutput {
    return {
      post: (message) => this.transport.post({ ...message }),
      request: (message) => this.transport.request({ ...message }),
      log: (level, text) => this.host.log(level, text),
      loaded: (session) => {
        const page = this.page;
        if (!page || page.session !== session) return;
        // the session decides whether the page is read-only: a doc the schema could not take as it was is forced to it
        this.page = { ...page, ...pageOf(session.currentLoad), readOnly: session.readOnly, session };
        if (this.pendingFocusStart) {
          this.pendingFocusStart = false;
          this.editor?.commands.focus('start');
        }
        this.changed();
      },
    };
  }

  private ack(message: AckMessage): void {
    if (this.page) this.page.session.ack(message);
    else this.host.log('warn', `ack for unknown write ${String(message.requestId)}, no page is loaded`);
  }

  private patch(message: PatchMessage): PatchReply {
    return this.page ? this.page.session.patch(message) : { applied: false, reason: 'stale' };
  }

  private flush(pageId: unknown): FlushReply {
    // what is typed but not yet committed elsewhere (the page title's rename) is posted first, so the host's
    // leave sees its `execute` before this reply and waits for the batch
    commitBeforeFlush();
    if (this.page && typeof pageId === 'string') {
      const reply = this.page.session.flush(pageId);
      // EP-ED-12 still commits edits already in the document. On iPhone a clean
      // reply alone cannot authorize navigation while WebKit owns marked text.
      if (!reply.dirty && nativeFormatBar() && this.page.pageId === pageId && this.page.session.isComposing) {
        return { requestId: null, dirty: true };
      }
      const view = this.filledPageId === pageId ? readViewState(this.editor) : null;
      return view ? { ...reply, view } : reply;
    }
    return { requestId: null, dirty: false };
  }

  private revealTask(editor: Editor, index: number): boolean {
    if (editor.isDestroyed || editor.view.composing) return false;
    let target = -1;
    // Match tasks_in_doc: skipped checklists and nested items still advance the index.
    editor.state.doc.descendants((node, pos, parent) => {
      if (target >= 0) return false;
      if (node.type.name === 'taskItem' && index-- === 0 && !parent?.attrs.checklist) target = pos;
      return true;
    });
    if (target < 0) return false;
    cancelViewFollow();
    const row = editor.view.nodeDOM(target);
    if (row instanceof HTMLElement) {
      for (let p = row.parentElement; p && p !== editor.view.dom; p = p.parentElement)
        if (p instanceof HTMLDetailsElement) p.open = true;
      row.scrollIntoView({ block: 'center' });
    }
    // Position inside the first paragraph, not on the task or its checkbox.
    editor.commands.setTextSelection(target + 2);
    if (!nativeFormatBar()) editor.commands.focus(null, { scrollIntoView: false });
    return true;
  }

  // the editor holds the loaded page and is in the document: put the reader where the page opens, tell the host the
  // page is drawn, and post `ready` once, after the first frame has rendered
  filled = (editor: Editor): void => {
    this.editor = editor;
    this.formatBar.attach(editor);
    const pageId = this.page?.pageId;
    this.filledPageId = pageId ?? null;
    const restore = this.pendingView;
    this.pendingView = null;
    if (restore) {
      // Back or Forward: the page comes back where it was left, selection and scroll before the first paint of it
      restoreViewState(editor, restore);
    } else {
      scrollToTop();
      // the page stays at its top, where the title and properties are; only the caret goes to the first block. a
      // database page keeps it out of the body: that is one line above the views, and a caret there would show its
      // placeholder over a table that is the page's point
      // On a phone, opening an existing note is a read action. A software
      // keyboard should appear only for a blank page or a deliberate edit.
      if (!this.page?.readOnly && (!nativeFormatBar() || editor.isEmpty) &&
          getMirror().pages[pageId ?? '']?.kind !== 'database')
        editor.commands.focus('start', { scrollIntoView: false });
    }
    // after the page is placed: the host hears the offset it opened at, then each change of it
    this.chrome.attach(pageScroller(), pageId ?? null);
    if (this.pendingTask !== null) {
      this.revealTask(editor, this.pendingTask);
      this.pendingTask = null;
    }
    // a slide of the host that covers the page switch ends once the page is drawn where the reader will see it
    if (pageId !== undefined) afterNextRender(() => {
      if (this.editor === editor) this.transport.post({ type: 'pageRendered', pageId });
    });
    if (this.readyPosted) return;
    this.readyPosted = true;
    afterNextRender(() => this.transport.post({ type: 'ready', editableAtMs: this.nowMs() }));
  };

  // Return in the page title moves on to the start of the body
  focusStart = (): void => {
    this.editor?.commands.focus('start');
  };


}

function pageOf(load: PageLoad): Omit<LoadedPage, 'session'> {
  return {
    pageId: load.pageId,
    revision: load.revision,
    doc: load.doc,
    readOnly: load.readOnly,
    readOnlyReason: load.readOnlyReason,
    ...(load.conflictCopies ? { conflictCopies: load.conflictCopies } : {}),
    ...(load.fresh ? { fresh: true } : {}),
    ...(load.find === undefined ? {} : { find: load.find }),
    ...(load.anchor === undefined ? {} : { anchor: load.anchor }),
  };
}
