// What the components read of the page index, how they send command batches, and the history that undoes and redoes
// changes to properties (a row's values, a page's frontmatter keys, a database's definition).
import { useSyncExternalStore } from 'react';
import type { DatabaseDef, PageId, PageMeta, WorkspaceState } from '../core/model';
import { getMirror, mirrorPath, subscribeMirror } from './mirror';
import { toast } from './ui';
import { takeCommandBatchId } from './hostCommands';
import { getHost } from './EditorHost';
import type { Command, Result } from './EditorHost';

const HISTORY_DEPTH = 100;

// what one page held of the three things a property command can change
type Snapshot = Pick<PageMeta, 'properties' | 'extra'> & { database: DatabaseDef | null };

// one page's part of a step: what it held before the batch and what it held after
interface PageChange {
  id: PageId;
  before: Snapshot;
  after: Snapshot;
}

interface Step {
  // the ids of the batches this step answers to: the one that made it, then each undo and redo replay sent for it
  batchIds: string[];
  changes: PageChange[];
}

// a refusal is shown to the user once, by whichever function met it
const reportFailure = (message: string): void => toast(message, { tone: 'error' });

const undoable: Step[] = [];
const redoable: Step[] = [];
let recordedCount = 0;

// the index as it is now, with the batches that wait for the host laid over it
export function getState(): WorkspaceState {
  return getMirror();
}

// where the page with this id is in the vault, relative to its root
export function pathOf(id: PageId): string | null {
  return mirrorPath(id);
}

export function currentPagePath(): string | null {
  const id = getHost().currentPageId();
  return id === null ? null : pathOf(id);
}

export function useWorkspace(): WorkspaceState {
  return useSyncExternalStore(subscribeMirror, getMirror);
}

function snapshotOf(id: PageId): Snapshot | null {
  const page = getMirror().pages[id];
  return page ? { database: page.database ?? null, properties: page.properties, extra: page.extra } : null;
}

// the pages a batch writes properties to, each once, in the order the batch names them
function propertyPages(commands: Command[]): PageId[] {
  const ids = new Set<PageId>();
  for (const command of commands) {
    if (command.type === 'page.setProperties' || command.type === 'page.setFields' || command.type === 'database.set') {
      ids.add(command.id);
    }
  }
  return [...ids];
}

// one command as a batch of its own
export function run(command: Command): Result<void> {
  return runAll([command]);
}

// sends the batch to the host, which answers at once whether the optimistic index took it. A batch that changed a
// property becomes a step of the history. A refusal is shown to the user once, here.
export function runAll(commands: Command[]): Result<void> {
  const known = propertyPages(commands)
    .map((id) => ({ id, before: snapshotOf(id) }))
    .filter((entry): entry is { id: PageId; before: Snapshot } => entry.before !== null);
  const result = getHost().execute(commands);
  if (!result.ok) {
    reportFailure(result.error);
    return result;
  }
  const batchId = takeCommandBatchId();
  const changes: PageChange[] = [];
  for (const { id, before } of known) {
    const after = snapshotOf(id);
    if (after) changes.push({ id, before, after });
  }
  const changed = changes.some((change) => JSON.stringify(change.before) !== JSON.stringify(change.after));
  if (changed) {
    undoable.push({ batchIds: batchId === null ? [] : [batchId], changes });
    if (undoable.length > HISTORY_DEPTH) undoable.shift();
    redoable.length = 0;
    recordedCount += 1;
  }
  return result;
}

// the number of batches that became a step since the module loaded; a caller compares it before and after a commit
export function propertyChangeCount(): number {
  return recordedCount;
}

// the host refused the batch: nothing that rests on it may be undone or redone, so the steps that carry its id go,
// and with them the steps that touched one of the same pages
export function refusePropertyBatch(batchId: string): void {
  const refusedPages = new Set<PageId>();
  for (const stack of [undoable, redoable]) {
    for (const step of stack) {
      if (step.batchIds.includes(batchId)) for (const change of step.changes) refusedPages.add(change.id);
    }
  }
  if (refusedPages.size === 0) return;
  for (const stack of [undoable, redoable]) {
    const kept = stack.filter((step) => !step.changes.some((change) => refusedPages.has(change.id)));
    stack.splice(0, stack.length, ...kept);
  }
}

// the batch that puts every page of the step back to the state `side` names, in the step's order
function replayOf(step: Step, side: 'before' | 'after'): Command[] {
  const commands: Command[] = [];
  const stamp = Date.now();
  for (const change of step.changes) {
    if (!getMirror().pages[change.id]) continue;
    const { database, properties, extra } = change[side];
    if (database !== null) commands.push({ type: 'database.set', id: change.id, database, now: stamp });
    commands.push({ type: 'page.setFields', id: change.id, properties, extra, now: stamp });
  }
  return commands;
}

// undoes or redoes the last property change. false when there is none; true when it was handled, also when the
// host refused the replay, in which case the step stays where it was
export function stepProperties(direction: 'undo' | 'redo'): boolean {
  const from = direction === 'undo' ? undoable : redoable;
  const to = direction === 'undo' ? redoable : undoable;
  const step = from.at(-1);
  if (!step) return false;
  const result = getHost().execute(replayOf(step, direction === 'undo' ? 'before' : 'after'));
  if (result.ok) {
    // a later refusal of this replay by the host takes the step out of the history, wherever it has moved to
    const replayId = takeCommandBatchId();
    if (replayId !== null) step.batchIds.push(replayId);
    from.pop();
    to.push(step);
  } else {
    reportFailure(result.error);
  }
  return true;
}
