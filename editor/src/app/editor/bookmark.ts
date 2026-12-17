import type { Node as PMNode, Schema } from '@tiptap/pm/model';
import { parseRich } from '../../core/richBlocks';
import type { LinkPreview } from '../../host/EditorHost';

// The header of a `source` callout holds the address between `|` and `]`, so an address with either cannot be one.
export function bookmarkMeta(url: string): string { return `url:${url}|kind:link`; }

export function hostName(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return '';
  }
}

export function oneLine(text: string | null): string { return (text ?? '').replace(/\s+/g, ' ').trim(); }

// An address the core accepts as the source of a callout, and whose header can carry it.
export function bookmarkableUrl(url: string): boolean {
  return !!hostName(url) && !/[|\]]/.test(url) && 'block' in parseRich('source', '', bookmarkMeta(url), hostName(url));
}

export function bookmarkCallout(schema: Schema, url: string, preview: LinkPreview | null): PMNode {
  const quote = oneLine(preview?.description ?? null);
  return schema.nodes.callout!.create(
    { kind: 'source', meta: bookmarkMeta(url), title: oneLine(preview?.title ?? null) || hostName(url) },
    schema.nodes.paragraph!.create(null, quote ? schema.text(quote) : null),
  );
}
