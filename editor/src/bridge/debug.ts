import type { Editor } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import type { LoadedPage } from './bridge';
import { getState, runAll } from '../host/workspace';
import type { Command } from '../host/EditorHost';
import type { Dispatch } from './dispatch';

let testMode = false;
let commitsHeld = false;
let lastToast: string | null = null;
const embedMessages: Array<{ origin: string; data: unknown }> = [];
const holdListeners = new Set<(held: boolean) => void>();

function onEmbedMessage(event: MessageEvent): void {
  if (!testMode || !event.source || event.source === window) return;
  embedMessages.push({ origin: event.origin, data: event.data });
  if (embedMessages.length > 50) embedMessages.shift();
}

// Called only when the host has explicitly enabled the control probe.
export function setDebugTestMode(enabled: boolean): void {
  if (enabled === testMode) return;
  testMode = enabled;
  if (enabled) window.addEventListener('message', onEmbedMessage);
  else {
    window.removeEventListener('message', onEmbedMessage);
    embedMessages.length = 0;
    lastToast = null;
    setCommitHeld(false);
  }
}

function setCommitHeld(held: boolean): void {
  if (commitsHeld === held) return;
  commitsHeld = held;
  for (const listener of holdListeners) listener(held);
}

export function isCommitHeld(): boolean {
  return testMode && commitsHeld;
}

export function onCommitHoldChange(listener: (held: boolean) => void): () => void {
  holdListeners.add(listener);
  return () => holdListeners.delete(listener);
}

export function recordDebugToast(message: string): void {
  if (testMode) lastToast = message;
}

export function registerDebugHandlers(dispatch: Dispatch, getEditor: () => Editor | null = () => null): void {
  dispatch.register('debugHold', (message) => {
    if (testMode && typeof message.commits === 'boolean') setCommitHeld(message.commits);
  });
  dispatch.register('debugExecute', (message) => {
    if (testMode && Array.isArray(message.commands)) runAll(message.commands as Command[]);
  });
  dispatch.register('debugCommand', (message) => {
    if (!testMode) return { ok: false, error: 'Test mode is disabled' };
    const allowed = ['focusBlock', 'setImageAlign', 'addCaption', 'toggleBold', 'insertContent', 'setColumnWidths', 'setTableWidths'];
    if (typeof message.name !== 'string' || !allowed.includes(message.name) || !Array.isArray(message.args))
      return { ok: false, error: 'Invalid debug command or arguments' };
    const editor = getEditor();
    if (!editor || editor.isDestroyed) return { ok: false, error: 'No active editor' };
    if (message.name === 'focusBlock') {
      const path = message.args[0];
      if (!Array.isArray(path) || !path.every((index) => Number.isInteger(index) && index >= 0))
        return { ok: false, error: 'Invalid block path' };
      let node = editor.state.doc;
      let position = 0;
      for (const index of path) {
        if (index >= node.childCount) return { ok: false, error: 'Block path is out of range' };
        for (let i = 0; i < index; i++) position += node.child(i).nodeSize;
        if (node !== editor.state.doc) position++;
        node = node.child(index);
      }
      if (!node.isTextblock) return { ok: false, error: 'Block is not a text block' };
      return editor.chain().focus().setTextSelection(position + node.nodeSize - 1).run()
        ? { ok: true } : { ok: false, error: 'Could not focus block' };
    }
    const command = (editor.commands as unknown as Record<string, ((...args: unknown[]) => boolean) | undefined>)[message.name];
    if (typeof command !== 'function') return { ok: false, error: `Unavailable command: ${message.name}` };
    try {
      return command(...message.args) ? { ok: true } : { ok: false, error: 'Command returned false' };
    } catch (error) {
      return { ok: false, error: error instanceof Error ? error.message : String(error) };
    }
  });
}

interface DebugSession {
  conflicted?: boolean;
  generation?: number;
  blockIds?: () => string[];
}

function databases(): Record<string, string[]> {
  const result: Record<string, string[]> = {};
  const hooks = document.querySelectorAll<HTMLElement>('[data-database-view]');
  const views = hooks.length ? hooks : document.querySelectorAll<HTMLElement>('section.database');
  views.forEach((view, index) => {
    const key = view.dataset.databaseView || view.querySelector('[role="tab"][aria-selected="true"]')?.textContent?.trim() || String(index);
    const titles = view.querySelectorAll<HTMLElement>(
      '[data-database-row-title], .db-title-input, .db-card-title, .db-event, .db-list .link-row-title',
    );
    result[key] = Array.from(titles, (title) =>
      title instanceof HTMLInputElement ? title.value : (title.textContent ?? '').trim(),
    );
  });
  return result;
}

function databaseCells(): Record<string, Record<string, unknown>> {
  const pages = getState().pages;
  const cells: Record<string, Record<string, unknown>> = {};
  document.querySelectorAll<HTMLElement>('[data-database-row-id]').forEach((element) => {
    const id = element.dataset.databaseRowId;
    if (id && pages[id]) cells[id] = pages[id].properties;
  });
  return cells;
}

// the text of a document as a person reads it, for debugState
function plainText(doc: PMNode, from = 0, to = doc.content.size): string {
  return doc.textBetween(from, to, '\n', (leaf) =>
    leaf.type.name === 'pageLink' ? `[[${String(leaf.attrs.label ?? '')}]]` : leaf.type.name === 'hardBreak' ? '\n' : '',
  );
}

interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

function rectOf(element: Element): Rect {
  const { x, y, width, height } = element.getBoundingClientRect();
  return { x, y, width, height };
}

// the top-level blocks that intersect the viewport, in document order, at most 24
function visibleBlocks(editor: Editor): Array<Rect & { index: number; type: string; text: string }> {
  const out: Array<Rect & { index: number; type: string; text: string }> = [];
  const { doc } = editor.state;
  let offset = 0;
  for (let index = 0; index < doc.childCount && out.length < 24; index++) {
    const node = doc.child(index);
    const dom = editor.view.nodeDOM(offset);
    offset += node.nodeSize;
    if (!(dom instanceof HTMLElement)) continue;
    const rect = rectOf(dom);
    if (rect.y + rect.height < 0 || rect.y > window.innerHeight) continue;
    out.push({ index, type: node.type.name, text: node.textContent.slice(0, 40), ...rect });
  }
  return out;
}

// the block handle when it is on screen, else null
function handleRect(): Rect | null {
  const handle = document.querySelector('.block-handle');
  if (!(handle instanceof HTMLElement) || !handle.classList.contains('is-visible')) return null;
  if (getComputedStyle(handle).display === 'none') return null;
  const rect = rectOf(handle);
  return rect.width > 0 ? rect : null;
}

// the buttons of the formatting toolbar when it is open, by accessible name
function toolbarButtons(): Array<Rect & { label: string }> {
  return Array.from(document.querySelectorAll<HTMLElement>('.toolbar .tool-button')).map((button) => ({
    label: button.getAttribute('aria-label') ?? '',
    ...rectOf(button),
  }));
}

function ancestorPath(editor: Editor): string[] {
  const { $from } = editor.state.selection;
  const names: string[] = [];
  for (let depth = 0; depth <= $from.depth; depth++) names.push($from.node(depth).type.name);
  return names;
}

export function debugState(editor: Editor | null, page: LoadedPage | null): Record<string, unknown> {
    const debugSession = page?.session as (LoadedPage['session'] & DebugSession) | undefined;
    const probe = testMode ? {
      doc: editor && !editor.isDestroyed ? editor.getJSON() : null,
      editable: !!editor && !editor.isDestroyed && editor.isEditable,
      conflicted: debugSession?.conflicted ?? false,
      baseRevision: debugSession?.baseRevision ?? null,
      blockIds: debugSession?.blockIds?.() ?? [],
      generation: debugSession?.generation ?? 0,
      databases: databases(),
      databaseCells: databaseCells(),
      embedMessages: embedMessages.slice(),
      lastToast,
    } : {};
    if (!editor || editor.isDestroyed || !page)
      return { type: 'state', text: '', selectionFrom: 0, selectionTo: 0, activeBlockType: null, pageId: null, dirty: false, ...probe };
    const { from, to, $from } = editor.state.selection;
    const session = page.session;
    return {
      type: 'state',
      ...probe,
      text: plainText(editor.state.doc),
      selectionFrom: from,
      selectionTo: to,
      // the innermost block holding the cursor, with the nodes around it, outermost first
      activeBlockType: $from.parent.type.name,
      activeBlockPath: ancestorPath(editor),
      pageId: page.pageId,
      revision: session.baseRevision,
      dirty: session.isDirty(editor.state),
      pendingWrites: session.pendingWrites,
      lastWriteError: session.lastError,
      // the block holding the caret, for tests that type into a fresh block and read back what arrived
      blockText: plainText(editor.state.doc, $from.start(), $from.end()),
      caretAtBlockEnd: from === to && $from.parentOffset === $from.parent.content.size,
      selectedText: plainText(editor.state.doc, from, to),
      // what is on screen, in viewport coordinates (a touch test taps these)
      viewport: { width: window.innerWidth, height: window.innerHeight },
      blockCount: editor.state.doc.childCount,
      blocks: visibleBlocks(editor),
      handle: handleRect(),
      toolbar: toolbarButtons(),
    };
  }
