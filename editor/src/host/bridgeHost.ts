import { HostEmbeds } from './hostEmbeds';
import { HostDialogs } from './hostDialogs';
import { HostCommands } from './hostCommands';
import { HostFiles } from './hostFiles';
import { HostPrefs } from './hostPrefs';
// EditorHost over the web view bridge v1; each area is served by its host module.
import type { FileMeta, PageId } from '../core/model';
import { mirrorPath } from './mirror';
import type { Preferences } from './preferences';
import type { AgentContext, Command, Dialog, EditorHost, LinkPreview, Result, StoredFile, ToastOptions } from './EditorHost';

import type { HostContext } from './hostContext';
export type { Transport } from './hostContext';

export class BridgeHost implements EditorHost {
  private readonly hostPrefs: HostPrefs;
  private readonly hostFiles: HostFiles;
  private readonly hostCommands: HostCommands;
  private readonly hostDialogs: HostDialogs;
  private readonly hostEmbeds: HostEmbeds;
  private readonly transport: HostContext['transport'];
  readonly isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

  constructor(
    readonly ctx: HostContext,
    private readonly currentPage: () => PageId | null,
  ) {
    this.transport = ctx.transport;
    this.hostPrefs = new HostPrefs(ctx);
    this.hostFiles = new HostFiles(ctx);
    this.hostCommands = new HostCommands(ctx);
    this.hostDialogs = new HostDialogs(ctx);
    this.hostEmbeds = new HostEmbeds(ctx);
  }

  log(level: 'info' | 'warn' | 'error', text: string): void {
    this.ctx.log(level, text);
  }

  // ---- preferences: loaded from and saved to the shell ----
  getPreferences(): Preferences {
    return this.hostPrefs.getPreferences();
  }

  setPreferences(patch: Partial<Preferences>): void {
    return this.hostPrefs.setPreferences(patch);
  }

  subscribePreferences(listener: () => void): () => void {
    return this.hostPrefs.subscribePreferences(listener);
  }

  // ---- what the contract carries ----
  currentPageId(): PageId | null {
    return this.currentPage();
  }

  pathOf(id: PageId): string | null {
    return mirrorPath(id);
  }

  openExternal(url: string): void {
    this.transport.post({ type: 'openLink', href: url });
  }

  fileUrl(fileId: string): string | null {
    return this.hostFiles.fileUrl(fileId);
  }

  toast(message: string, options: ToastOptions): void {
    return this.hostDialogs.toast(message, options);
  }

  copyText(text: string): Promise<boolean> {
    return this.hostFiles.copyText(text);
  }

  // false makes the caller fall back to navigator.clipboard.write
  copyRich(text: string, html: string): Promise<boolean> {
    return this.hostFiles.copyRich(text, html);
  }

  pickFiles(accept: string, multiple: boolean): Promise<File[]> {
    return this.hostFiles.pickFiles(accept, multiple);
  }

  settlePickedFiles(files: File[], outcome: 'inserted' | 'cancelled' | 'failed'): void {
    this.hostFiles.settlePickedFiles(files, outcome);
  }

  readPropertyTypes(): Promise<Record<string, string>> {
    return this.hostPrefs.readPropertyTypes();
  }

  writePropertyTypes(types: Record<string, string>): Promise<void> {
    return this.hostPrefs.writePropertyTypes(types);
  }

  openPage(pageId: PageId, find: string | null, anchor: string | null, newTab = false): void {
    this.transport.post({ type: 'openPage', pageId, find, anchor, ...(newTab && { newTab }) });
  }

  openRunDiffs(agent: string, start: number, finish: number): void {
    const pageId = this.currentPage();
    if (pageId !== null) this.transport.post({ type: 'openRunDiffs', pageId, agent, start, finish });
  }

  askAgent(prompt: string, context: AgentContext): void {
    const pageId = this.currentPage();
    if (pageId !== null) this.transport.post({ type: 'askAgent', pageId, prompt, context });
  }

  openTag(tag: string): void {
    this.transport.post({ type: 'openTag', tag });
  }

  openToday(date: Date): void {
    const year = String(date.getFullYear()).padStart(4, '0');
    const month = String(date.getMonth() + 1).padStart(2, '0');
    const day = String(date.getDate()).padStart(2, '0');
    this.transport.post({ type: 'openToday', date: `${year}-${month}-${day}` });
  }

  // ---- calls served by the host modules ----

  openVaultLink(href: string, pagePath: string | null): Promise<boolean> {
    return this.hostFiles.openVaultLink(href, pagePath);
  }

  createPage(options: Parameters<EditorHost['createPage']>[0]): PageId | null {
    return this.hostCommands.createPage(options);
  }

  titleDraft(id: PageId, title: string): void {
    this.transport.post({ type: 'titleDraft', pageId: id, title });
  }

  execute(commands: Command[]): Result<void> {
    return this.hostCommands.execute(commands);
  }

  executeAcknowledged(commands: Command[]): Promise<Result<void>> {
    return this.hostCommands.executeAcknowledged(commands);
  }

  getFile(fileId: string): Promise<StoredFile | null> {
    return this.hostFiles.getFile(fileId);
  }

  storeFiles(files: File[]): Promise<Result<FileMeta[]>> {
    return this.hostFiles.storeFiles(files);
  }

  saveFile(name: string, data: ArrayBuffer, type: string): void {
    return this.hostFiles.saveFile(name, data, type);
  }

  copyImage(fileId: string): Promise<boolean> {
    return this.hostFiles.copyImage(fileId);
  }

  fetchImage(url: string): Promise<{ type: string; data: ArrayBuffer } | null> {
    return this.hostFiles.fetchImage(url);
  }

  fetchLinkPreview(url: string): Promise<LinkPreview | null> {
    return this.hostFiles.fetchLinkPreview(url);
  }

  // page embeds: the core renders the html (docToHtml is not in the bundle)
  embedHtml(id: PageId, anchor: string | null): string | null {
    return this.hostEmbeds.embedHtml(id, anchor);
  }

  subscribeEmbeds(listener: () => void): () => void {
    return this.hostEmbeds.subscribeEmbeds(listener);
  }

  readPageHtml(id: PageId, anchor: string | null): Promise<string | null> {
    return this.hostEmbeds.readPageHtml(id, anchor);
  }

  openDialog(dialog: Dialog): void {
    return this.hostDialogs.openDialog(dialog);
  }
}
