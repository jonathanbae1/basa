import type { Editor } from '@tiptap/core';
import { redoDepth, undoDepth } from '@tiptap/pm/history';
import { stepProperties } from '../../host/workspace';

type Commit = () => void;
type Direction = 'undo' | 'redo';

const manual = new Set<Commit>();
const beforeFlush = new Set<Commit>();

function register(queue: Set<Commit>, callback: Commit): Commit {
  queue.add(callback);
  return () => { queue.delete(callback); };
}

export const registerCommit = (callback: Commit): Commit => register(manual, callback);
export const registerBeforeFlush = (callback: Commit): Commit => register(beforeFlush, callback);

export function commitEditors(): void {
  manual.forEach(commit => commit());
}

export function commitBeforeFlush(): void {
  beforeFlush.forEach(commit => commit());
}

let activeBody: Editor | null = null;

export const setFocusedEditor = (editor: Editor | null): void => { activeBody = editor; };
export const focusedEditor = (): Editor | null => activeBody?.isDestroyed === false ? activeBody : null;

function hasHistory(body: Editor, direction: Direction): boolean {
  const depth = direction === 'undo' ? undoDepth : redoDepth;
  return depth(body.state) > 0;
}

export function undoRedo(direction: Direction): void {
  const body = focusedEditor();
  if (body?.isEditable && hasHistory(body, direction)) body.commands[direction]();
  else stepProperties(direction);
}

export function ownsUndo(target: EventTarget | null, direction: Direction = 'undo'): boolean {
  const element = target instanceof Element ? target : target instanceof Node ? target.parentElement : null;
  if (!element) return false;
  const editing = element.closest('input, textarea, [contenteditable]');
  if (!editing) return false;
  const body = focusedEditor();
  if (body && editing === body.view.dom) return editing.getAttribute('contenteditable') !== 'false' && hasHistory(body, direction);
  return editing.getAttribute('contenteditable') !== 'false';
}
