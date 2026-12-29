// The editor uses `EditorHost` for host services; web content does not read or write the vault
// itself. BridgeHost implements these services over the web-view bridge.
import type { DatabaseDef, FileMeta, PageId, PropValue } from '../core/model';
import type { Preferences } from './preferences';

// what the host read from a web page: its title and description, each null when the page has none
export interface LinkPreview { title: string | null; description: string | null }

// a change to the index the database views and the properties panel make. only the commands the taken
// code issues exist here; the core defines the real set
export type Command =
  | {
      type: 'page.create';
      id: PageId;
      parentId: PageId | null;
      now: number;
      title?: string;
      kind?: 'page' | 'database';
      database?: DatabaseDef | null;
      index?: number;
      properties?: Record<string, PropValue>;
    }
  | { type: 'page.rename'; id: PageId; title: string; now: number }
  | { type: 'page.setIcon'; id: PageId; icon: string | null; now: number }
  | { type: 'page.setCover'; id: PageId; cover: string | null; now: number }
  | { type: 'page.setProperties'; id: PageId; values: Record<string, PropValue>; now: number }
  | {
      type: 'page.setFields';
      id: PageId;
      properties?: Record<string, PropValue>;
      extra?: Record<string, unknown>;
      now: number;
    }
  // makes a page, or a row when `parentId` is a database, from a template: body and subpages copied, tokens
  // filled, and the template's property values applied to a row. `tzOffsetMinutes` is minutes east of UTC
  | {
      type: 'page.createFromTemplate';
      id: PageId;
      templateId: PageId;
      parentId: PageId | null;
      now: number;
      title?: string;
      tzOffsetMinutes?: number;
    }
  // turns one occurrence of the title of `targetId` in page `pageId` into a page link; `block`, `from` and `to` are the
  // locator an `unlinkedMentions` reply gives, and the host refuses when the text there is no longer `text`
  | { type: 'page.linkMention'; pageId: PageId; targetId: PageId; block: number; from: number; to: number; text: string; now: number }
  | { type: 'page.saveAsTemplate'; pageId: PageId; id: PageId; now: number; templateFor?: PageId; tzOffsetMinutes?: number }
  // an empty template for a database, under the Templates page
  | { type: 'page.createTemplate'; id: PageId; templateFor: PageId; title?: string; now: number }
  // a folder of page files copied into the vault as one operation; `literal` keeps placeholders as written
  | {
      type: 'page.createFromFolder';
      id: PageId;
      parentId: PageId | null;
      now: number;
      files: { path: string; text: string }[];
      title?: string;
      tzOffsetMinutes?: number;
      literal?: boolean;
    }
  // fills an empty page, keeping its id and place, from a template of the vault: body, icon, cover and properties,
  // subpages as children, tokens filled. refused when the page has a body, properties or subpages
  | { type: 'page.applyTemplate'; id: PageId; templateId: PageId; now: number; tzOffsetMinutes?: number }
  // makes the page of every repeating template that is due on the local day `today` (YYYY-MM-DD), once per period. the shell
  // sends it itself (at vault open, on wake, at midnight); the editor does not, and its overlay cannot show the pages it makes
  | { type: 'templates.runDue'; today: string; now: number; tzOffsetMinutes?: number }
  | { type: 'database.set'; id: PageId; database: DatabaseDef; now: number };

export type Result<T> = { ok: true; value: T } | { ok: false; error: string };

export type Dialog =
  // an emoji for something other than a page, such as a callout
  | { kind: 'emoji'; title: string; current: string | null; onPick: (icon: string | null) => void }
  // edit a formula or markdown kept as written, with a live preview for formulas
  | {
      kind: 'source';
      title: string;
      value: string;
      language: 'latex' | 'markdown';
      displayMode?: boolean;
      onSave: (value: string) => void;
    }
  // edit a formula with a live preview
  | { kind: 'math'; value: string; block: boolean; onSave: (latex: string) => void; onCancel?: () => void }
  | {
      kind: 'confirm';
      title: string;
      body: string;
      confirmLabel: string;
      danger?: boolean;
      onConfirm: () => void;
    };

export interface ToastOptions {
  tone?: 'info' | 'error';
  action?: { label: string; run: () => void };
  durationMs?: number;
}

export interface StoredFile {
  meta: FileMeta;
  data: ArrayBuffer;
}

// named values from the page that go with a question for the agent; `selection` is highlighted text
export type AgentContext = Record<string, string | number | boolean | null | string[]>;

export interface EditorHost {
  // view preferences. the shell owns where they are kept
  getPreferences(): Preferences;
  setPreferences(patch: Partial<Preferences>): void;
  subscribePreferences(listener: () => void): () => void;

  // the page this web view shows, and where it lives in the vault (relative path), for resolving ./links
  currentPageId(): PageId | null;
  pathOf(id: PageId): string | null;

  // navigation and system actions
  openPage(id: PageId, find: string | null, anchor: string | null, newTab?: boolean): void;
  openRunDiffs(agent: string, start: number, finish: number): void;
  // opens the agent panel with the question filled in; the person sends it
  askAgent(prompt: string, context: AgentContext): void;
  openTag(tag: string): void;
  openToday(date: Date): void;
  openExternal(url: string): void;
  // a link written relative to the page, opened by the system's default app
  openVaultLink(href: string, pagePath: string | null): Promise<boolean>;
  copyText(text: string): Promise<boolean>;
  copyRich(text: string, html: string): Promise<boolean>;
  // creates a page and returns its id at once. the id is chosen here, the core creates the page after
  createPage(options: { parentId: PageId | null; title: string; kind: 'page' | 'database'; index?: number }): PageId | null;

  // the page's title as it is typed, before it is saved. the shell shows it as the page's title until the
  // index reports it, so the sidebar and the window follow the typing; the rename itself is an execute
  titleDraft(id: PageId, title: string): void;

  // writes to the index (properties, databases). the core answers with a new mirror
  execute(commands: Command[]): Result<void>;
  executeAcknowledged(commands: Command[]): Promise<Result<void>>;

  // files in the vault
  fileUrl(fileId: string): string | null;
  getFile(fileId: string): Promise<StoredFile | null>;
  storeFiles(files: File[]): Promise<Result<FileMeta[]>>;
  saveFile(name: string, data: ArrayBuffer, type: string): void;
  copyImage(fileId: string): Promise<boolean>;
  pickFiles(accept: string, multiple: boolean): Promise<File[]>;
  // ends the host picker operation that produced these files once the editor has inserted or dropped them
  settlePickedFiles(files: File[], outcome: 'inserted' | 'cancelled' | 'failed'): void;
  fetchImage(url: string): Promise<{ type: string; data: ArrayBuffer } | null>;
  // the title and description of the web page at `url`, read by the host on request; null when it cannot be read
  fetchLinkPreview(url: string): Promise<LinkPreview | null>;

  // html of another page, for page embeds (replaces core/site.ts docToHtml). null while unknown
  embedHtml(id: PageId, anchor: string | null): string | null;
  subscribeEmbeds(listener: () => void): () => void;
  // a one-shot read for previewing a destination without loading it in the editor
  readPageHtml(id: PageId, anchor: string | null): Promise<string | null>;

  // dialogs and toasts are native
  openDialog(dialog: Dialog): void;
  toast(message: string, options: ToastOptions): void;

  // reminders and the vault-wide property types are small stores the shell keeps
  readPropertyTypes(): Promise<Record<string, string>>;
  writePropertyTypes(types: Record<string, string>): Promise<void>;

  readonly isMac: boolean;
}

let current: EditorHost | null = null;

export function setHost(host: EditorHost): void {
  current = host;
}

export function getHost(): EditorHost {
  if (!current) throw new Error('No EditorHost is set. Call setHost() before the editor mounts.');
  return current;
}
