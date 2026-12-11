// Ask the native shell to create a page or open a daily note (BRIDGE).
import type { PageId } from '../core/model';
import { getHost } from './EditorHost';
import { newPageId } from './files';

export function createPage(
  options: { parentId?: PageId | null; title?: string; index?: number; open?: boolean; kind?: 'page' | 'database' } = {},
): PageId | null {
  return getHost().createPage({
    parentId: options.parentId ?? null,
    title: options.title ?? '',
    kind: options.kind ?? 'page',
    ...(options.index !== undefined ? { index: options.index } : {}),
  });
}

// a page the caller links to at once: the id is usable immediately (the overlay has the page), and `done` says whether
// the host made it, so a link to a page that was refused can be taken out again
export function createLinkedPage(options: { parentId: PageId; kind: 'page' | 'database'; title?: string }): { id: PageId; done: Promise<boolean> } {
  const id = newPageId();
  const done = getHost()
    .executeAcknowledged([{ type: 'page.create', id, parentId: options.parentId, title: options.title ?? '', kind: options.kind, now: Date.now() }])
    .then((result) => result.ok);
  return { id, done };
}

export function openToday(date = new Date()): void {
  getHost().openToday(date);
}
