// Native tabs and routes are host state; the web view renders a single page.
import type { PageId } from '../core/model';
import { getHost } from './EditorHost';

export function openPage(id: PageId, find: string | null = null, anchor: string | null = null): void {
  getHost().openPage(id, find, anchor);
}

export function openTag(tag: string): void {
  getHost().openTag(tag);
}
