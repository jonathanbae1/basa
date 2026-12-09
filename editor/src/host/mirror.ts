// The host's page index and the optimistic command batches layered over it.
import { emptyWorkspace, newPageMeta } from '../core/model';
import type { PageId, PageMeta, WorkspaceState } from '../core/model';
import { applyCommands, CoreError, setMirror } from '../core/loader';
import type { MirrorPage } from '../core/loader';
import type { Command, Result } from './EditorHost';

export type { MirrorPage };

type MirrorV2 = MirrorPage;
type Reducer = typeof applyCommands;
type Batch = { id: string; commands: Command[]; confirmed: boolean };

let base: WorkspaceState = emptyWorkspace();
let state: WorkspaceState = base;
let revisions: Readonly<Record<PageId, string | null>> = {};
let pending: Batch[] = [];
let reducer: Reducer = applyCommands;
const listeners = new Set<() => void>();

function apply(state: WorkspaceState, commands: Command[]): WorkspaceState {
  const changes = reducer(state, commands);
  const pages = { ...state.pages };
  for (const [id, page] of Object.entries(changes)) {
    if (page === null) delete pages[id];
    else pages[id] = page;
  }
  return { ...state, pages };
}

function publish(next: WorkspaceState): void {
  state = next;
  for (const listener of listeners) listener();
}

function replay(): WorkspaceState {
  return pending.reduce((current, batch) => apply(current, batch.commands), base);
}

export function applyMirror(pages: readonly MirrorV2[]): void {
  const next: Record<PageId, PageMeta> = {};
  const nextRevisions: Record<PageId, string | null> = {};
  const counts = new Map<PageId | null, number>();
  for (const entry of pages) {
    const page: MirrorV2 = entry;
    const order = counts.get(page.parent) ?? 0;
    counts.set(page.parent, order + 1);
    const { path, parent, revision, ...fields } = page;
    next[page.id] = newPageMeta({ ...fields, path, parentId: parent, order });
    nextRevisions[page.id] = revision ?? null;
  }
  base = { pages: next, docs: {} };
  revisions = nextRevisions;
  setMirror(pages, base);
  pending = pending.filter((batch) => !batch.confirmed);
  publish(replay());
}

export function beginBatch(id: string, commands: Command[]): Result<void> {
  let next: WorkspaceState;
  try {
    next = apply(state, commands);
  } catch (error) {
    if (error instanceof CoreError) return { ok: false, error: error.message };
    throw error;
  }
  pending.push({ id, commands, confirmed: false });
  publish(next);
  return { ok: true, value: undefined };
}

export function settleBatch(id: string, ok: boolean): void {
  const batch = pending.find((item) => item.id === id);
  if (!batch) return;
  if (ok) batch.confirmed = true;
  else {
    pending = pending.filter((item) => item !== batch);
    publish(replay());
  }
}

/** Replaces the command reducer in tests; pass no argument to restore the core reducer. */
export function setCommandReducer(testReducer: Reducer = applyCommands): void {
  reducer = testReducer;
}

/** Takes the revisions a command result reports as the bases of later commands; the mirror that follows replaces them. */
export function noteRevisions(reported: Readonly<Record<PageId, string>>): void {
  revisions = { ...revisions, ...reported };
}

export function revisionOf(pageId: PageId): string | null {
  return revisions[pageId] ?? null;
}

export function getMirror(): WorkspaceState {
  return state;
}

export function mirrorPath(id: PageId): string | null {
  return base.pages[id]?.path ?? null;
}

/** The database a template page belongs to: its `templateFor` frontmatter key, a database id; null for any other page. */
export function templateForOf(page: PageMeta): string | null {
  const value = page.extra.templateFor;
  return typeof value === 'string' && value !== '' ? value : null;
}

export function subscribeMirror(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
