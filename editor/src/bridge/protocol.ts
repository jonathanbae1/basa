import type { DatabaseDef, DocNode, FileMeta, PageId, PropValue } from '../core/model';
import type { Preferences } from '../host/preferences';
import type { KeystrokeReport } from './metrics';
import type { AgentContext, Command } from '../host/EditorHost';
import type { TurnTarget } from '../app/editor/turnInto';
import type { FormatState } from '../touch/formatBar';
export type { Command } from '../host/EditorHost';

export type Revision = string;
export interface Rect { x: number; y: number; width: number; height: number }
export interface MirrorPage {
  id: string; path: string; title: string; icon: string | null; parent: string | null;
  kind: 'page' | 'journal' | 'templates' | 'database' | 'canvas'; tags: string[];
  properties: Record<string, PropValue>; extra: Record<string, unknown>; database: DatabaseDef | null;
  cover: string | null; dailyDate: string | null; createdAt: number; updatedAt: number;
  trashedAt: number | null; archivedAt: number | null; favorite: boolean; hideTasks: boolean; revision: Revision | null;
}
export type PatchOp = { op: 'replace'; id: string; node: DocNode } | { op: 'insert'; id: string; after: string | null; node: DocNode } | { op: 'delete'; id: string };
export interface WriteMessage { type: 'write'; requestId: string; pageId: string; baseRevision: Revision; blocks: Array<{id: string; node: DocNode}>; order?: string[]; docAttrs?: Record<string, unknown> }
export interface AckMessage { type: 'ack'; requestId: string; ok: boolean; revision?: Revision; error?: string; outcome: 'applied' | 'merged' | 'conflict' | 'rejected'; code?: string; conflict?: {file: string | null} }
export interface PatchMessage { type: 'patch'; pageId: string; fromRevision: Revision; toRevision: Revision; ops: PatchOp[]; docAttrs?: Record<string, unknown> }
export interface BacklinksReply { items: Array<{ pageId: string; title: string; icon: string | null; contexts: string[] }> }
// `block`, `from` and `to` locate the first mention in the source page (the `page.linkMention` command takes them back):
// the top-level block and the character range in that block's plain text; `text` is the mention as written
export interface UnlinkedMentionsReply { items: Array<{ pageId: string; title: string; icon: string | null; snippet: string; block: number; from: number; to: number; text: string }> }
export interface FlushMessage { type: 'flush'; pageId: string }
// where the reader was on a page: the scroller's offset in CSS pixels, and the selection as document positions
export interface ViewState { scrollTop: number; selection: { from: number; to: number } | null }
// the page as the host sends it (loadPage). `generation` comes from the host's vault-wide counter (CP-1): the
// ids of the page's blocks are b<generation>-<index>, and the host mints h<generation>-<n> for blocks it inserts
// `restore` is where the page was left, for a return by Back or Forward (see ViewState); without it the page opens at its top
// `fresh` marks a page the host just made and nothing was written to: the shell shows "Start with a template" on it while it is empty
export interface PageLoad { pageId: string; revision: Revision; doc: DocNode; readOnly: boolean; readOnlyReason?: string; conflictCopies?: string[]; generation: number; restore?: ViewState; fresh?: boolean; find?: string; anchor?: string }
export interface ResyncMessage { type: 'resync'; pageId: string }
export interface ConflictStateMessage { type: 'conflictState'; pageId: string; requestId: string; doc: DocNode }
export type ConflictStateReply = { ok: boolean; file?: string | null };
export type PatchReply = { applied: boolean; reason?: 'inflight' | 'dirty_target' | 'stale' | 'composing' };
// `view`: where the reader is on the loaded page, sent with every reply so the host has it when the page is left
export type FlushReply = { requestId: string | null; dirty: boolean; view?: ViewState };
export type DialogRequest =
  | {kind: 'emoji'; title: string; current: string | null}
  | {kind: 'source'; title: string; value: string; language: 'latex' | 'markdown'; displayMode?: boolean}
  | {kind: 'math'; value: string; block: boolean}
  | {kind: 'confirm'; title: string; body: string; confirmLabel: string; danger?: boolean};
export type HostMessage =
  | ({type: 'loadPage'} & PageLoad)
  | {type: 'unloadPage'; pageId: string}
  | {type: 'openIconPicker'; pageId: string}
  | {type: 'revealTask'; pageId: string; index: number}
  | {type: 'dropFiles'; pageId: string; x: number; y: number; files?: FileMeta[]}
  | {type: 'insertMarkdown'; pageId: string; markdown: string}
  | AckMessage | {type: 'mirror'; pages: MirrorPage[]}
  | PatchMessage
  | {type: 'pageHtmlChanged'; pageIds: string[]} | {type: 'filesChanged'; paths: string[]} | FlushMessage | {type: 'preferencesChanged'; values: Preferences}
  | {type: 'commandResult'; commandId: string; ok: boolean; failedIndex?: number; error?: string; revisions?: Record<PageId, Revision>}
  | {type: 'getMetrics'} | {type: 'debugState'} | {type: 'debugEnable'}
  | {type: 'formatBar'; enabled: boolean} | FormatMessage
  | {type: 'chrome'; top: number; bottom: number} | {type: 'scrollToTop'; pageId: string};
// a button of the iPhone's bar above the keyboard (touch/formatBar.ts); the reply is {ok: boolean}
export type FormatMessage = {type: 'format'} & (
  | {action: 'bold' | 'italic' | 'underline' | 'strike' | 'code' | 'highlight' | 'undo' | 'redo' | 'indent' | 'outdent' | 'insert' | 'pageLink' | 'blur' | 'askAgent'}
  | {action: 'link'; href: string}
  | {action: 'turnInto'; target: TurnTarget});
export type EditorMessage = WriteMessage | ResyncMessage | FormatState
  | {type: 'ready'; editableAtMs: number} | {type: 'metrics'; keystroke: KeystrokeReport['primary']; keystrokeDetail: KeystrokeReport}
  | {type: 'state'; text: string; selectionFrom: number; selectionTo: number; activeBlockType: string | null; pageId: string | null; dirty: boolean; revision?: Revision; activeBlockPath?: string[]; pendingWrites?: number; lastWriteError?: string | null; blockText?: string; caretAtBlockEnd?: boolean; selectedText?: string; viewport?: {width: number; height: number}; blockCount?: number; blocks?: Array<Rect & {index: number; type: string; text: string}>; handle?: Rect | null; toolbar?: Array<Rect & {label: string}>; editable?: boolean; conflicted?: boolean; baseRevision?: Revision | null; blockIds?: string[]; generation?: number; databases?: Record<string, string[]>; embedMessages?: unknown[]; lastToast?: string | null}
  | {type: 'openLink'; href: string} | {type: 'log'; level: 'info' | 'warn' | 'error'; text: string}
  | {type: 'titleDraft'; pageId: string; title: string}
  | {type: 'pageDrag'; pageId: string | null}
  | {type: 'blockDrag'; pageId: string; phase: 'lift' | 'drop' | 'cancel'}
  | {type: 'pageRendered'; pageId: string}
  | {type: 'scroll'; pageId: string; top: number}
  | {type: 'openRunDiffs'; pageId: string; agent: string; start: number; finish: number}
  | {type: 'askAgent'; pageId: string; prompt: string; context: AgentContext}
  | {type: 'openPage'; pageId: string; find: string | null; anchor: string | null; newTab?: boolean} | {type: 'openTag'; tag: string} | {type: 'openToday'; date: string}
  | ConflictStateMessage
  | {type: 'execute'; commandId: string; commands: Command[]; bases: Record<PageId, Revision | null>}
  | {type: 'pageHtml'; pageId: string; anchor: string | null}
  | {type: 'backlinks'; pageId: string}
  | {type: 'unlinkedMentions'; pageId: string}
  | {type: 'toast'; message: string; tone: 'info' | 'error'; actionLabel?: string} | {type: 'dialog'; dialog: DialogRequest}
  | {type: 'storeFiles'; files: Array<{name: string; type: string; data: string}>} | {type: 'getFile'; fileId: string}
  | {type: 'saveFile'; name: string; data: string; mimeType: string} | {type: 'copyImage'; fileId: string}
  | {type: 'fetchImage'; url: string} | {type: 'fetchLinkPreview'; url: string} | {type: 'openVaultLink'; href: string; pagePath: string | null}
  | {type: 'preferences'; operation: 'get'} | {type: 'preferences'; operation: 'set'; patch: Partial<Preferences>}
  | {type: 'propertyTypes'; operation: 'read'} | {type: 'propertyTypes'; operation: 'write'; types: Record<string, string>}
  | {type: 'embedContent'; embedId: string; html: string} | {type: 'embedFolder'; embedId: string; folder: string} | {type: 'openHtmlFile'; path: string} | {type: 'fileExists'; path: string} | {type: 'embedFrame'; embedId: string; kind: 'youtube'; videoId: string; rect: Rect | null; playing: boolean};
