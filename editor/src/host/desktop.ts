// Route external links, clipboard, image requests and vault links through `EditorHost`.
// Read the host platform flag for platform-specific shortcuts.
import { getHost, type LinkPreview } from './EditorHost';

export function openExternal(url: string): void {
  if (!/^(https?:|mailto:)/i.test(url)) return;
  getHost().openExternal(url);
}

export function copyText(text: string): Promise<boolean> {
  return getHost().copyText(text);
}

export function copyRich(text: string, html: string): Promise<boolean> {
  return getHost().copyRich(text, html);
}

export function fetchImage(url: string): Promise<{ type: string; data: ArrayBuffer } | null> {
  return getHost().fetchImage(url);
}

export function fetchLinkPreview(url: string): Promise<LinkPreview | null> {
  return getHost().fetchLinkPreview(url);
}

export function openVaultLink(href: string, pagePath: string | null): Promise<boolean> {
  return getHost().openVaultLink(href, pagePath);
}

export function isMac(): boolean {
  return getHost().isMac;
}
