import type { PageId } from '../core/model';
import type { HostContext } from './hostContext';

function htmlFromReply(reply: unknown): string | null | undefined {
  if (!reply || typeof reply !== 'object' || !('html' in reply)) return undefined;
  return reply.html === null || typeof reply.html === 'string' ? reply.html : undefined;
}

export class HostEmbeds {
  private readonly pages = new Map<PageId, Map<string | null, string | null>>();
  private readonly pending = new Map<PageId, Map<string | null, object>>();
  private readonly listeners = new Set<() => void>();

  constructor(private readonly ctx: HostContext) {
    ctx.dispatch.register('pageHtmlChanged', (message) => {
      if (!Array.isArray(message.pageIds)) return;
      for (const pageId of message.pageIds) {
        if (typeof pageId !== 'string') continue;
        this.pages.delete(pageId);
        this.pending.delete(pageId);
      }
      this.notify();
    });
  }

  private requestHtml(pageId: PageId, anchor: string | null): Promise<unknown> {
    return this.ctx.transport.request({ type: 'pageHtml', pageId, anchor });
  }

  readPageHtml(pageId: PageId, anchor: string | null): Promise<string | null> {
    return this.requestHtml(pageId, anchor).then((reply) => {
      const html = htmlFromReply(reply);
      if (html === undefined) this.ctx.log('error', 'Invalid pageHtml reply');
      return html ?? null;
    }, (error: unknown) => {
      this.ctx.log('error', `Page preview failed: ${String(error)}`);
      return null;
    });
  }

  embedHtml(pageId: PageId, anchor: string | null): string | null {
    const cached = this.pages.get(pageId);
    if (cached?.has(anchor)) return cached.get(anchor) ?? null;

    let requests = this.pending.get(pageId);
    if (!requests) {
      requests = new Map();
      this.pending.set(pageId, requests);
    }
    if (!requests.has(anchor)) {
      const token = {};
      requests.set(anchor, token);
      void this.requestHtml(pageId, anchor).then((reply) => {
        if (this.pending.get(pageId)?.get(anchor) !== token) return;
        this.pending.get(pageId)?.delete(anchor);
        const html = htmlFromReply(reply);
        if (html === undefined) {
          this.ctx.log('error', 'Invalid pageHtml reply');
          return;
        }
        let page = this.pages.get(pageId);
        if (!page) {
          page = new Map();
          this.pages.set(pageId, page);
        }
        page.set(anchor, html);
        this.notify();
      }, (error: unknown) => {
        if (this.pending.get(pageId)?.get(anchor) !== token) return;
        this.pending.get(pageId)?.delete(anchor);
        this.ctx.log('error', `pageHtml request failed: ${String(error)}`);
      });
    }
    return null;
  }

  subscribeEmbeds(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }

  private notify(): void {
    for (const listener of this.listeners) listener();
  }
}
