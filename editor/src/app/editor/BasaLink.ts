import type { PageId } from '../../core/model';
import { pageIdFromHref } from '../../core/links';

// The link that opens a page in Basa: `basa://page/<id>`, with the block or view anchor after a `#`.
const basaPage = /^basa:\/\/page\/([\w-]+)(?:#(.+))?$/i;

export function basaPageLink(id: PageId, anchor: string | null): string {
  return `basa://page/${id}${anchor ? `#${encodeURIComponent(anchor)}` : ''}`;
}

export function parseBasaPageLink(href: string): { id: PageId; anchor: string | null } | null {
  const match = basaPage.exec(href.trim());
  if (!match) return null;
  let anchor: string | null = null;
  if (match[2]) {
    try { anchor = decodeURIComponent(match[2]); } catch { return null; }
  }
  return { id: match[1]!, anchor };
}

/** The page a link address opens inside the app, from either `basa://page/<id>` or the editor's own `#/page/<id>`. */
export function pageOfHref(href: string): { id: PageId; anchor: string | null } | null {
  const basa = parseBasaPageLink(href);
  if (basa) return basa;
  const id = pageIdFromHref(href);
  return id ? { id, anchor: null } : null;
}
