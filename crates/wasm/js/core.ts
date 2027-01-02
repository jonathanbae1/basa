// The editor's core, on top of the WebAssembly module of `crates/wasm`.
//
// This facade exposes the Basa core to the editor. The per-module editor facades re-export
// these typed WebAssembly bindings; keep the signatures and the JSON boundary in sync
// with the core and BRIDGE.
//
// Boundary: JSON text through a plain C ABI (see `crates/wasm/src/lib.rs`).
// - `await initCore(wasmUrl)` once, before anything below is called. The constants (`COLORS`,
//   `TITLE_PROP`, ...) are live bindings that `initCore` fills from the module, so import
//   modules that read them at load time only after it resolved.
// - `setMirror(pages, state?)` hands the module the index mirror once (`spec/BRIDGE.md`
//   `MirrorPage[]`). A lookup whose `state` (or `pages`) argument is the object registered
//   with `setMirror` reads the module's copy and sends nothing; any other state is sent along
//   and read instead.
// - Functions that return pages return the caller's own objects, looked up by the ids the module
//   answers with.
// - `markdownToDoc` and `docToMarkdown` resolve links and titles through the mirror. A callback
//   passed in the options is called instead, for the lookup it names.

import type { TranslationKey } from '../../../editor/src/app/i18n/types';

// ---------------------------------------------------------------------------------------------
// Basa core model and lookup types as used by the editor

export type PageId = string;
export type FileId = string;
export type PageKind = 'page' | 'journal' | 'templates' | 'database' | 'canvas';
export type PropType =
  'text' | 'number' | 'select' | 'multiSelect' | 'date' | 'checkbox' | 'url' | 'relation' | 'formula' | 'created' | 'edited'
  | 'rollup' | 'button' | 'id';
export type ColorName = 'gray' | 'brown' | 'orange' | 'yellow' | 'green' | 'blue' | 'purple' | 'pink' | 'red';
export type CalloutTone = 'note' | 'tip' | 'warning' | 'danger';
export type ViewType = 'table' | 'board' | 'calendar' | 'list' | 'gallery' | 'chart' | 'timeline';
// Calculation names; `aggregateFunctions(type)` lists those a type offers
export type AggregateFunction =
  'showOriginal' | 'countAll' | 'countValues' | 'countUnique' | 'countEmpty' | 'countNotEmpty' | 'percentEmpty'
  | 'percentNotEmpty' | 'sum' | 'average' | 'median' | 'min' | 'max' | 'range' | 'earliest' | 'latest' | 'dateRange'
  | 'checked' | 'unchecked' | 'percentChecked' | 'percentUnchecked';
export type NumberFormat = 'number' | 'commas' | 'percent' | 'currency';
export type FilterOp =
  'contains' | 'notContains' | 'is' | 'isNot' | 'empty' | 'notEmpty' | 'gt' | 'lt' | 'lte' | 'gte' | 'checked' | 'unchecked';
// a date relative to the local day a view is shown
export type RelativeDate = 'today' | 'tomorrow' | 'yesterday' | 'weekAgo' | 'weekAhead' | 'monthAgo' | 'monthAhead';

export interface SelectOption {
  id: string;
  name: string;
  color: ColorName;
}

export interface PropDef {
  id: string;
  name: string;
  type: PropType;
  options: SelectOption[];
  formula?: string;
  display?: 'bar';
  max?: number;
  // tooltip on the column header
  description?: string;
  // what an `id` property writes before each row's number (`BUG` gives `BUG-1`)
  prefix?: string;
  // Moment tokens (YYYY MM DD M D MMM MMMM ddd dddd HH mm ss), and a lone d for the day of the month
  dateFormat?: string;
  // what a formula gives
  result?: 'checkbox' | 'number' | 'text' | 'date';
  // a relation: the database its links point to; with `reverseOf` (a property id of that database) it is the
  // other side of that relation, computed and never stored; `limit` is the most links a row may hold
  relation?: RelationDef;
  // a rollup: `function` over `property` (a property id or 'title') of the rows `relation` leads to
  rollup?: RollupDef;
  // number display only, the stored number never changes: `percent` shows the value times 100, `currency` takes
  // an ISO 4217 code, `decimals` is 0 to 6
  numberFormat?: NumberFormat;
  currency?: string;
  decimals?: number;
  // a button's `{label, actions}` and its closed action schema
  button?: Record<string, unknown>;
}

export interface RelationDef {
  database?: PageId;
  reverseOf?: string;
  limit?: number;
}

export interface RollupDef {
  relation: string;
  property: string;
  function: AggregateFunction;
}

export type ChartKind = 'bar' | 'column' | 'line' | 'donut' | 'area' | 'pie' | 'radar' | 'polar' | 'scatter' | 'bubble' | 'heatmap' | 'calendar' | 'cloud';
export type ChartScheme = 'green' | 'blue' | 'purple' | 'orange' | 'red';

export interface ChartDef {
  kind: ChartKind;
  // the property the rows are grouped by; for a scatter or bubble chart a number property
  x: string;
  y: { function: AggregateFunction; property?: string };
  sort?: 'x' | 'value';
  hideEmpty?: boolean;
  // a second grouping: one series per group, the rows of a heatmap
  by?: string;
  // how the days of a date `x` are grouped; month when absent, day for a calendar
  xGroup?: 'day' | 'week' | 'month' | 'year';
  // the number property that sizes a bubble
  size?: string;
  stacked?: boolean;
  scheme?: ChartScheme;
  // duration in milliseconds (0 to 5000, 600 when absent); play adds a button that builds the chart point by point
  animate?: { duration?: number; play?: boolean };
}

// option ids for selects, yyyy mm dd for dates
export type PropValue = string | number | boolean | string[] | null;

export interface FilterRule {
  id: string;
  prop: string;
  op: FilterOp;
  // null when `relative` is set
  value: PropValue;
  relative?: RelativeDate;
}

export interface SortRule {
  prop: string;
  dir: 'asc' | 'desc';
}

export interface ViewDef {
  id: string;
  name: string;
  type: ViewType;
  filters: FilterRule[];
  sorts: SortRule[];
  groupBy: string | null;
  dateProp: string | null;
  hidden: string[];
  widths?: Record<string, number>;
  // how `filters` combine; absent is 'and'
  filterMode?: 'and' | 'or';
  // the shown property ids in their order, without the title; replaces `hidden` when present
  properties?: string[];
  wrap?: boolean;
  // rows show a page icon even without one of their own; off, a row shows only the icon set on it
  pageIcons?: boolean;
  // the first n columns stay in place while the table scrolls sideways
  frozen?: number;
  // board column order as option ids; '' is the column of rows without a value
  groupOrder?: string[];
  // board columns that are not shown, as option ids; '' is the no-value column
  groupHidden?: string[];
  // the footer under a table: property id (or 'title') to a calculation
  calcs?: Record<string, AggregateFunction>;
  chart?: ChartDef;
  // a timeline's end date property; the start is `dateProp`
  endProp?: string;
  zoom?: 'day' | 'week' | 'month' | 'quarter' | 'year';
  subItems?: 'nested' | 'flat';
  // a board's sub-group property
  subGroupBy?: string;
}

export interface DatabaseDef {
  properties: PropDef[];
  views: ViewDef[];
  // text shown under the database title
  description?: string;
  // the id of the template page that "New" uses by default
  defaultTemplate?: string;
  // the self-relation that holds a row's parent item, and the one that holds the rows it is blocked by
  subItems?: string;
  dependencies?: string;
}

export interface PageMeta {
  path?: string;
  id: PageId;
  parentId: PageId | null;
  title: string;
  icon: string | null;
  kind: PageKind;
  order: number;
  createdAt: number;
  updatedAt: number;
  trashedAt: number | null;
  archivedAt: number | null;
  hideTasks: boolean;
  favorite: boolean;
  dailyDate: string | null;
  lastOpenedAt: number | null;
  tags: string[];
  properties: Record<string, PropValue>;
  extra: Record<string, unknown>;
  database: DatabaseDef | null;
  cover: string | null;
  encrypted: boolean;
}

export interface FileMeta {
  id: FileId;
  name: string;
  type: string;
  size: number;
  createdAt: number;
}

export interface DocMark {
  type: string;
  attrs?: Record<string, unknown>;
}

export interface DocNode {
  type: string;
  attrs?: Record<string, unknown>;
  content?: DocNode[];
  marks?: DocMark[];
  text?: string;
}

export interface WorkspaceState {
  pages: Readonly<Record<PageId, PageMeta>>;
  docs: Readonly<Record<PageId, DocNode>>;
}

export type Pages = WorkspaceState['pages'];

export interface WikiLink {
  target: string;
  anchor: string | null;
  alias: string | null;
  embed: boolean;
}

export interface ParseOptions {
  resolvePage?: (target: string) => PageId | null;
  resolveLink?: (href: string) => PageId | null;
  resolveFile?: (href: string) => { fileId: string; name: string; image: boolean } | null;
  keepUnresolved?: boolean;
}

export interface SerializeOptions {
  titleOf?: (id: PageId) => string | null;
  linkTarget?: (id: PageId) => string | null;
  filePath?: (fileId: string) => string | null;
}

export interface RowGroup {
  key: string | null;
  label: string;
  color: ColorName;
  rows: PageMeta[];
  count: number;
  hidden: boolean;
}

// a formula cell: its value (a date is text `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM`, or `start/end`; empty is
// null) or the error to show
export type FormulaValue = PropValue | { error: string };

export type FormulaCheck = { ok: true } | { ok?: false; error: string; at: number };

// the value of a computed cell: as a formula's (a rollup's `showOriginal` and a reverse relation give a list of
// texts; a created or edited property gives milliseconds), or the error to show
export type ComputedValue = FormulaValue;
export type CellValue = ComputedValue;
export type ComputedValues = Record<PageId, Record<string, ComputedValue>>;

export type Zoom = 'day' | 'week' | 'month' | 'quarter' | 'year';
export interface Span { start: number; end: number }
export type DragMode = 'move' | 'start' | 'end';
export interface Tick { day: number; days: number; label: string }
export interface Axis { ticks: Tick[]; groups: Tick[]; truncated: boolean }
export interface Edge { from: PageId; to: PageId }
export type ShownAnchor = { id: string; side: 'before' | 'after' };
export type SelfRelation = 'subItems' | 'dependencies';
export type Plan = { commands: unknown[]; id?: PageId } | { refused: 'subItemCycle' } | null;

// the result of a calculation of `view.calcs`; `text` is how the footer shows it, `error` is set (and `value` null)
// when it cannot run
export interface CalcCell {
  function: AggregateFunction;
  value: PropValue;
  text: string;
  error?: string;
}

export interface ChartPoint {
  // an option id, 'true' or 'false' of a checkbox, 'YYYY-MM' of a date, the shown text of any other value;
  // null for the rows without a value
  key: string | null;
  label: string;
  color: ColorName;
  // `y` over the rows of the group: a number, or null when it is empty
  value: PropValue;
  text: string;
  count: number;
  rows: PageId[];
  // a scatter or bubble point is one row: the numbers it plots
  x?: number;
  y?: number;
  size?: number;
}

// the points of one group of `by`, one for each point of `ChartSeries.points` in the same order
export interface ChartGroup {
  key: string | null;
  label: string;
  color: ColorName;
  points: ChartPoint[];
}

export interface ChartSeries {
  kind: ChartKind;
  x: string;
  function: AggregateFunction;
  points: ChartPoint[];
  // present for the kinds that draw series and a heatmap, when the chart has `by`
  series?: ChartGroup[];
  stacked?: boolean;
  scheme?: ChartScheme;
  animate?: { duration?: number; play?: boolean };
}

// what a link of a relation cell resolves to (`relation.rs`)
export type RelationResolution = { status: 'page'; id: PageId } | { status: 'ambiguous' } | { status: 'missing' };

// a row in the nested order of a view; `parent` is null at the top level
export interface SubItemNode {
  id: PageId;
  parent: PageId | null;
  depth: number;
  children: number;
  cyclic: boolean;
}

export interface RowFields {
  id: PageId;
  properties: Record<string, PropValue>;
  extra: Record<string, unknown>;
}

export interface Adoption {
  database: DatabaseDef;
  rows: RowFields[];
}

// one entry of the bridge's `mirror` message
// v1 fields are required; the v2 fields default when absent, as the Rust mirror does
export interface MirrorPage {
  id: PageId;
  path: string;
  title: string;
  icon: string | null;
  parent: PageId | null;
  kind?: PageKind;
  tags?: string[];
  properties?: Record<string, PropValue>;
  extra?: Record<string, unknown>;
  database?: DatabaseDef | null;
  cover?: string | null;
  dailyDate?: string | null;
  createdAt?: number;
  updatedAt?: number;
  trashedAt?: number | null;
  archivedAt?: number | null;
  favorite?: boolean;
  hideTasks?: boolean;
  revision?: string | null;
}

// ---------------------------------------------------------------------------------------------
// The module

interface CoreExports {
  memory: WebAssembly.Memory;
  basa_alloc(len: number): number;
  basa_free(ptr: number, len: number): void;
  basa_call(namePtr: number, nameLen: number, argsPtr: number, argsLen: number): number;
  basa_result_len(): number;
}

/** A failed call; `report` is the core's own finding where it has one (for example an input over its limit). */
export class CoreError extends Error {
  report: unknown;
  constructor(message: string, report?: unknown) {
    super(message);
    this.name = 'CoreError';
    this.report = report;
  }
}

// the numbers of `Kind` in crates/wasm/src/host.rs
const NEW_ID = 0;
const RESOLVE_PAGE = 1;
const RESOLVE_LINK = 2;
const RESOLVE_FILE = 3;
const TITLE_OF = 4;
const LINK_TARGET = 5;
const FILE_PATH = 6;
const UTC_OFFSET = 7;

type Callbacks = Partial<Record<number, (input: string) => string | null | undefined>>;

const encoder = new TextEncoder();
const decoder = new TextDecoder();
let wasm: CoreExports | null = null;
let starting: Promise<void> | null = null;
// The calls in progress, innermost last: a callback may call the core again. An exception must
// not unwind through the module's frames (they would not release what they hold), so a callback
// that throws answers null and the call throws the first such exception after it returns.
interface Frame {
  callbacks: Callbacks;
  failed?: { error: unknown };
}
const frames: Frame[] = [];
let reply: Uint8Array = new Uint8Array(0);

const hostImports = {
  basa_host: {
    call(kind: number, ptr: number, len: number): number {
      const input = decoder.decode(new Uint8Array(wasm!.memory.buffer, ptr, len));
      const frame = frames[frames.length - 1]!;
      try {
        const answer = frame.callbacks[kind]?.(input);
        if (answer === null || answer === undefined) return -1;
        reply = encoder.encode(answer);
        return reply.length;
      } catch (error) {
        frame.failed ??= { error };
        return -1;
      }
    },
    take(dst: number): void {
      new Uint8Array(wasm!.memory.buffer, dst, reply.length).set(reply);
      reply = new Uint8Array(0);
    },
  },
};

export type WasmSource = string | URL | BufferSource | WebAssembly.Module | Response | Promise<Response>;

async function instantiate(source: WasmSource): Promise<WebAssembly.Instance> {
  if (source instanceof WebAssembly.Module) return WebAssembly.instantiate(source, hostImports);
  if (source instanceof ArrayBuffer || ArrayBuffer.isView(source)) {
    return (await WebAssembly.instantiate(source as BufferSource, hostImports)).instance;
  }
  if (typeof source === 'string' || source instanceof URL) {
    try {
      return (await WebAssembly.instantiateStreaming(fetch(source), hostImports)).instance;
    } catch (error) {
      // a server that does not send application/wasm: read the bytes instead
      if (!(error instanceof TypeError)) throw error;
      const bytes = await (await fetch(source)).arrayBuffer();
      return (await WebAssembly.instantiate(bytes, hostImports)).instance;
    }
  }
  return (await WebAssembly.instantiateStreaming(source, hostImports)).instance;
}

/** Loads the module and reads the constants from it. Safe to call again: later calls wait for the first. */
export function initCore(wasmUrl: WasmSource): Promise<void> {
  starting ??= (async () => {
    const instance = await instantiate(wasmUrl);
    wasm = instance.exports as unknown as CoreExports;
    loadConstants(call('constants', []) as Record<string, unknown>);
  })();
  starting.catch(() => {
    starting = null;
    wasm = null;
  });
  return starting;
}

function put(text: string): [number, number] {
  const bytes = encoder.encode(text);
  const ptr = wasm!.basa_alloc(bytes.length);
  new Uint8Array(wasm!.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
}

function callText(name: string, args: string, callbacks: Callbacks): unknown {
  if (!wasm) throw new CoreError('the core is not loaded: await initCore(wasmUrl) first');
  const [namePtr, nameLen] = put(name);
  const [argsPtr, argsLen] = put(args);
  const frame: Frame = { callbacks };
  frames.push(frame);
  let text: string;
  try {
    const ptr = wasm.basa_call(namePtr, nameLen, argsPtr, argsLen);
    text = decoder.decode(new Uint8Array(wasm.memory.buffer, ptr, wasm.basa_result_len()));
  } finally {
    frames.pop();
    wasm.basa_free(namePtr, nameLen);
    wasm.basa_free(argsPtr, argsLen);
  }
  if (frame.failed) throw frame.failed.error;
  const result = JSON.parse(text) as { ok?: unknown; error?: { message: string; report?: unknown } };
  if (result.error) throw new CoreError(result.error.message, result.error.report);
  return result.ok;
}

function call(name: string, args: unknown[], callbacks: Callbacks = {}): unknown {
  return callText(name, JSON.stringify(args), callbacks);
}

/** The names of the functions and constants the module provides, for the tests. */
export function provided(): string[] {
  const names = call('exports', []) as { functions: string[]; constants: string[] };
  return [...names.functions, ...names.constants];
}

// ---------------------------------------------------------------------------------------------
// The mirror

let mirrorState: WorkspaceState | undefined;

/**
 * Hands the module the index mirror: `MirrorPage[]` or its JSON text (the `pages` of the bridge's
 * `mirror` message). `state` is the editor's own `WorkspaceState` built from the same pages;
 * lookups given that object, or its `pages`, read the module's copy without sending anything.
 * Returns the number of pages.
 */
export function setMirror(pages: readonly MirrorPage[] | string, state?: WorkspaceState): number {
  const json = typeof pages === 'string' ? pages : JSON.stringify(pages);
  const count = callText('setMirror', `[${json}]`, {}) as number;
  mirrorState = state;
  return count;
}

const mirrorPages = (pages: Pages): Pages | null =>
  mirrorState !== undefined && (pages === mirrorState.pages) ? null : pages;
const mirrorOf = (state: WorkspaceState): Pages | null => mirrorPages(state.pages);

function pagesById(ids: unknown, pages: Pages): PageMeta[] {
  return (ids as PageId[]).map((id) => pages[id]!);
}

function rowsById(ids: unknown, rows: PageMeta[]): PageMeta[] {
  const byId = new Map(rows.map((row) => [row.id, row]));
  return (ids as PageId[]).map((id) => byId.get(id)!);
}

// ---------------------------------------------------------------------------------------------
// Constants: live bindings, filled by initCore from the module

export let TITLE_PROP: string = '';
export let VIEW_LABELS: Record<ViewType, string> = {} as Record<ViewType, string>;
export let VIEW_TYPES: readonly ViewType[] = [];
export let PROP_TYPES: readonly PropType[] = [];
export let PICKER_TYPES: readonly PropType[] = [];
export let ZOOMS: readonly Zoom[] = [];
export let DEFAULT_ZOOM: Zoom;
export let DAY_WIDTH: Record<Zoom, number>;
export let MAX_TICKS: number;
export let COLORS: readonly ColorName[] = [];
export let CALLOUT_TONES: readonly CalloutTone[] = [];
export let MIN_COLUMN_WIDTH: number = 0;
export let MAX_COLUMN_WIDTH: number = 0;
export let RECURRENCE_KEYS: readonly string[] = [];
export let MANAGED_KEYS: ReadonlySet<string> = new Set();
/** LIM-2: the mapping refuses Markdown over this many bytes; paste checks it first. */
export let MAX_INPUT_BYTES: number = 0;
/** The prefix the editor's storage keys had before they became `basa.` (`legacy_layout` in the core). */
export let LEGACY_STORAGE_PREFIX: string = '';

function loadConstants(constants: Record<string, unknown>): void {
  TITLE_PROP = constants.TITLE_PROP as string;
  VIEW_LABELS = constants.VIEW_LABELS as Record<ViewType, string>;
  VIEW_TYPES = constants.VIEW_TYPES as ViewType[];
  PROP_TYPES = constants.PROP_TYPES as PropType[];
  PICKER_TYPES = constants.PICKER_TYPES as PropType[];
  ZOOMS = constants.ZOOMS as Zoom[];
  DEFAULT_ZOOM = constants.DEFAULT_ZOOM as Zoom;
  DAY_WIDTH = constants.DAY_WIDTH as Record<Zoom, number>;
  MAX_TICKS = constants.MAX_TICKS as number;
  COLORS = constants.COLORS as ColorName[];
  CALLOUT_TONES = constants.CALLOUT_TONES as CalloutTone[];
  MIN_COLUMN_WIDTH = constants.MIN_COLUMN_WIDTH as number;
  MAX_COLUMN_WIDTH = constants.MAX_COLUMN_WIDTH as number;
  RECURRENCE_KEYS = constants.RECURRENCE_KEYS as string[];
  MANAGED_KEYS = new Set(constants.MANAGED_KEYS as string[]);
  MAX_INPUT_BYTES = constants.MAX_INPUT_BYTES as number;
  LEGACY_STORAGE_PREFIX = constants.LEGACY_STORAGE_PREFIX as string;
}

// ---------------------------------------------------------------------------------------------
// core/anchors, core/daily, core/links

export function isBlockAnchor(anchor: string): boolean {
  return call('isBlockAnchor', [anchor]) as boolean;
}

// A task paragraph's text read for its due marker: the text without the marker, its date and its time
export function splitDue(text: string): { text: string; due: string | null; remindAt: string | null } {
  return call('splitDue', [text]) as { text: string; due: string | null; remindAt: string | null };
}

type QuickDue = { text: string; due: string; remindAt: string | null };

export function quickDue(input: string, today: string): QuickDue | null {
  return call('quickDue', [input, today]) as QuickDue | null;
}

// The dates (`YYYY-MM-DD`, best reading first) that words such as `next fri` or `다음 주 금요일` mean on the day `today`
export function whenSuggestions(text: string, today: string): string[] {
  return call('whenSuggestions', [text, today]) as string[];
}

type Figure = { label: string; value: number };
type Scheme = 'green' | 'blue' | 'purple' | 'orange' | 'red';
type StatItem = {
  label: string; value?: number | string; unit?: string; delta?: number; good?: 'up' | 'down'; note?: string;
  from?: { database: PageId; view: string; calc: string; property?: string };
};
type TimelineItem = {
  date: string; label: string; detail?: string; state?: 'done' | 'planned' | 'at risk' | 'blocked'; link?: string;
};
// One data row of a chart: the shape follows the chart type (and `series`)
export type ChartRow =
  | (Figure & { link?: string })
  | { label: string; values: number[]; link?: string }
  | { x: number; y: number; size?: number; label?: string; link?: string }
  | { x: string; y: string; value: number }
  | { date: string; value: number };
export type ChartBlock = {
  kind: 'chart'; title?: string;
  type: 'bar' | 'column' | 'line' | 'area' | 'pie' | 'donut' | 'radar' | 'polar' | 'cloud'
    | 'scatter' | 'bubble' | 'heatmap' | 'calendar';
  series?: string[]; stacked?: boolean; unit?: string; scheme?: Scheme;
  animate?: { duration?: number; play?: boolean };
  data?: ChartRow[];
  from?: ({ table: string } | { database: PageId; view: string }) & { label: string; value: string | string[] };
};
export type AgentRun = {
  kind: 'agent-run'; title?: string; agent: string; result: string; start?: string; finish?: string;
  summary?: string; steps?: string[]; changes?: string[];
};
export type CompareBlock = {
  kind: 'compare'; title?: string; pick: string; why?: string;
  options: { name: string; summary?: string; pros?: string[]; cons?: string[]; facts?: Record<string, string | number> }[];
};
export type WidgetValue = string | number | boolean | null | string[];
// A property of a widget component: a literal, a JSON Pointer into the block's `data`, or arithmetic over those. The
// core resolves each one into `WidgetBlock.values`; nothing outside the core evaluates them.
type WidgetDynamic = string | number | { '@path': string } | { '@call': string; args: Record<string, unknown> };
type WidgetBinding = { '@path': string };
export type WidgetIcon =
  | 'accountCircle' | 'add' | 'arrowBack' | 'arrowForward' | 'attachFile' | 'calendarToday' | 'call' | 'camera' | 'check'
  | 'close' | 'delete' | 'download' | 'edit' | 'error' | 'event' | 'favorite' | 'favoriteOff' | 'folder' | 'help' | 'home'
  | 'info' | 'locationOn' | 'lock' | 'lockOpen' | 'mail' | 'menu' | 'moreHoriz' | 'moreVert' | 'notifications'
  | 'notificationsOff' | 'payment' | 'person' | 'phone' | 'photo' | 'print' | 'refresh' | 'search' | 'send' | 'settings'
  | 'share' | 'shoppingCart' | 'star' | 'starHalf' | 'starOff' | 'upload' | 'visibility' | 'visibilityOff' | 'warning';
type WidgetAlign = 'start' | 'center' | 'end' | 'stretch';
type WidgetJustify = WidgetAlign | 'spaceBetween' | 'spaceAround' | 'spaceEvenly';
// An action as the core resolved it, with literals only. `setData` keys are JSON Pointers.
export type WidgetAction =
  | { do: 'setData'; values: Record<string, WidgetValue> }
  | { do: 'agent'; prompt: string; context?: Record<string, WidgetValue> }
  | { do: 'add'; into: string; template?: string; values?: Record<string, WidgetValue>; open?: boolean }
  | { do: 'set'; values: Record<string, WidgetValue> }
  | { do: 'insert'; markdown: string }
  | { do: 'open'; page: string };
export type WidgetComponent = { id: string; weight?: number } & (
  | { component: 'Text'; text: WidgetDynamic; variant?: 'caption' | 'body' }
  | { component: 'Icon'; name: WidgetIcon }
  | { component: 'Divider'; axis?: 'horizontal' | 'vertical' }
  | { component: 'Row' | 'Column'; children: string[]; justify?: WidgetJustify; align?: WidgetAlign }
  | { component: 'List'; children: string[]; direction?: 'vertical' | 'horizontal'; align?: WidgetAlign }
  | { component: 'Card'; child: string }
  | { component: 'Tabs'; tabs: { title: string; child: string }[] }
  | { component: 'Button'; child: string; variant?: 'default' | 'primary' | 'borderless'; actions: unknown[] }
  | { component: 'Stat'; label: WidgetDynamic; value: WidgetDynamic; unit?: string; delta?: WidgetDynamic; good?: 'up' | 'down'; note?: WidgetDynamic }
  | { component: 'Link'; page: string; text?: WidgetDynamic }
  | { component: 'Chart' }
  | { component: 'TextField'; label: WidgetDynamic; value: WidgetBinding; placeholder?: WidgetDynamic; variant?: 'shortText' | 'longText' | 'number' }
  | { component: 'CheckBox'; label: WidgetDynamic; value: WidgetBinding }
  | { component: 'ChoicePicker'; label?: WidgetDynamic; options: { label: string; value: string }[]; value: WidgetBinding; variant?: 'mutuallyExclusive' | 'multipleSelection' }
  | { component: 'Slider'; label?: WidgetDynamic; min?: number; max: number; steps?: number; value: WidgetBinding }
  | { component: 'DateTimeInput'; label?: WidgetDynamic; value: WidgetBinding; enableDate?: boolean; enableTime?: boolean; min?: string; max?: string }
);
// Every property of one component that can be bound, resolved against `data`. Null is an empty value, or a calculation
// that has no result. `step` is a slider's increment and `chart` a complete chart, or null when it has nothing to draw.
// `actions` is null for a button that cannot be pressed now, because what it writes would leave a block that is not
// valid; `unavailable` is then the reason, in English.
export type WidgetValues = {
  [property in 'label' | 'text' | 'value' | 'delta' | 'note' | 'placeholder']?: WidgetValue;
} & { step?: number; chart?: ChartBlock | null; actions?: WidgetAction[] | null; unavailable?: string };
export type WidgetBlock = {
  kind: 'ui'; title: string; summary?: string; catalog: string; components: WidgetComponent[];
  data: Record<string, unknown>; values: Record<string, WidgetValues>;
};
export type RichBlock = ChartBlock | AgentRun | CompareBlock | WidgetBlock
  | {
    kind: 'status'; title: string; state: 'on track' | 'at risk' | 'blocked' | 'paused' | 'done';
    owner?: string; due?: string; updated?: string; fields: { label: string; value: string }[]; needs?: string[];
  }
  | {
    kind: 'source'; title: string; sourceKind: string; url: string; quote?: string; read?: string;
    confidence?: 'low' | 'medium' | 'high';
  }
  | { kind: 'stats'; title?: string; items: StatItem[] }
  | {
    kind: 'timeline'; title?: string; items?: TimelineItem[];
    from?: { database: PageId; view: string; date: string; label: string };
  };

// A fence name or callout kind (`basa-chart` reads as `chart`) and its text give the block, or the reason it is not one
export function parseRich(kind: string, body: string, meta = '', title = ''): { block: RichBlock } | { warning: string } {
  return call('parseRich', [kind, body, meta, title]) as { block: RichBlock } | { warning: string };
}

// The normal text of a fence block `parseRich` returned (keys in schema order; YAML, or JSON for a `ui` block, whose
// `summary` is written again from its data and whose `values` are left out); null for a callout block and for data the
// block does not allow. Only an explicit user action may write it over the source.
export function canonicalRich(block: RichBlock): string | null {
  return call('canonicalRich', [block]) as string | null;
}

// local calendar date as yyyy mm dd joined by hyphens
export function dateKey(date: Date): string {
  return call('dateKey', [date.getFullYear(), date.getMonth() + 1, date.getDate()]) as string;
}

export function parseDateKey(key: string): Date | null {
  const parts = call('parseDateKey', [key]) as [number, number, number] | null;
  if (!parts) return null;
  const date = new Date(parts[0], parts[1] - 1, parts[2]);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function pageIdFromHref(href: unknown): PageId | null {
  if (typeof href !== 'string') return null;
  return call('pageIdFromHref', [href]) as PageId | null;
}

// ---------------------------------------------------------------------------------------------
// core/search, core/tags, core/templates, core/tree

export function foldText(text: string): string {
  return call('foldText', [text]) as string;
}

export function findPagesByTitle(state: WorkspaceState, query: string, limit = 8): PageMeta[] {
  return pagesById(call('findPagesByTitle', [mirrorOf(state), query, limit]), state.pages);
}

export function pageIdByTitle(state: WorkspaceState, title: string): PageId | null {
  return call('pageIdByTitle', [mirrorOf(state), title]) as PageId | null;
}

export function resolveLinkTarget(state: WorkspaceState, target: string): PageId | null {
  return call('resolveLinkTarget', [mirrorOf(state), target]) as PageId | null;
}

export function tagColor(tag: string): ColorName {
  return call('tagColor', [tag]) as ColorName;
}

export function findTemplatesPage(state: WorkspaceState): PageMeta | null {
  const id = call('findTemplatesPage', [mirrorOf(state)]) as PageId | null;
  return id === null ? null : state.pages[id]!;
}

// nearest parent first
export function ancestorsOf(pages: Pages, id: PageId): PageMeta[] {
  return pagesById(call('ancestorsOf', [mirrorPages(pages), id]), pages);
}

export function isEffectivelyTrashed(pages: Pages, id: PageId): boolean {
  return call('isEffectivelyTrashed', [mirrorPages(pages), id]) as boolean;
}

// ---------------------------------------------------------------------------------------------
// core/markdown

const named = <T extends object>(options: T, names: Array<keyof T & string>): string[] =>
  names.filter((name) => typeof options[name] === 'function');

export function markdownToDoc(source: string, options: ParseOptions = {}): DocNode {
  const callbacks: Callbacks = {};
  if (options.resolvePage) callbacks[RESOLVE_PAGE] = (target) => options.resolvePage!(target);
  if (options.resolveLink) callbacks[RESOLVE_LINK] = (href) => options.resolveLink!(href);
  if (options.resolveFile) {
    callbacks[RESOLVE_FILE] = (href) => {
      const file = options.resolveFile!(href);
      return file ? JSON.stringify(file) : null;
    };
  }
  const host = named(options, ['resolvePage', 'resolveLink', 'resolveFile']);
  return call('markdownToDoc', [source, { keepUnresolved: options.keepUnresolved, host }], callbacks) as DocNode;
}

export function docToMarkdown(doc: DocNode, options: SerializeOptions = {}): string {
  const callbacks: Callbacks = {};
  if (options.titleOf) callbacks[TITLE_OF] = (id) => options.titleOf!(id);
  if (options.linkTarget) callbacks[LINK_TARGET] = (id) => options.linkTarget!(id);
  if (options.filePath) callbacks[FILE_PATH] = (fileId) => options.filePath!(fileId);
  const host = named(options, ['titleOf', 'linkTarget', 'filePath']);
  return call('docToMarkdown', [doc, { host }], callbacks) as string;
}

export function parseWikiLink(inner: string, embed: boolean): WikiLink {
  return call('parseWikiLink', [inner, embed]) as WikiLink;
}

// a callout's own icon: an emoji, 'none' for no icon, or null for the one its type comes with
export function calloutIcon(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  return call('calloutIcon', [value]) as string | null;
}

// ---------------------------------------------------------------------------------------------
// core/model

export function calloutTone(kind: string): CalloutTone {
  return call('calloutTone', [kind]) as CalloutTone;
}

export function displayTitle(page: Pick<PageMeta, 'title'> | undefined): string {
  return call('displayTitle', [page ? page.title : null]) as string;
}

export function emptyWorkspace(): WorkspaceState {
  return call('emptyWorkspace', []) as WorkspaceState;
}

export function newPageMeta(fields: Pick<PageMeta, 'id' | 'parentId'> & Partial<PageMeta>): PageMeta {
  return call('newPageMeta', [fields]) as PageMeta;
}

// ---------------------------------------------------------------------------------------------
// core/database

// every object a call makes takes its id from `newId`
function ids(newId: () => string): Callbacks {
  if (typeof newId !== 'function') throw new TypeError('newId must be a function');
  return {
    [NEW_ID]: () => {
      const id = newId();
      if (typeof id !== 'string' || id === '') throw new TypeError('newId must return a non-empty string');
      return id;
    },
  };
}

export function convertValue(from: PropDef, to: PropDef, value: PropValue): PropValue {
  return call('convertValue', [from, to, value ?? null]) as PropValue;
}

// for a formula or a rollup pass `resultType(prop)`; a button has no operators
export function filterOpsFor(type: PropType | 'title'): FilterOp[] {
  return call('filterOpsFor', [type]) as FilterOp[];
}

export function formatValue(prop: PropDef | undefined, value: PropValue): string {
  return call('formatValue', [prop ?? null, value ?? null]) as string;
}

// The workspace a database's computed cells are read in: its pages (the registered mirror sends nothing) and the
// id of the database page. Without it a rollup or a reverse relation is empty.
export interface Scope {
  state: WorkspaceState;
  databaseId: PageId;
}

// `today` is the local day as `YYYY-MM-DD`. With a `view`, its groupOrder orders the groups and its groupHidden
// sets `hidden`; hidden groups are returned, not dropped. With a `scope`, rollups and reverse relations group by
// their values.
export function groupRows(
  rows: PageMeta[],
  propId: string | null,
  database: DatabaseDef,
  today: string,
  view?: ViewDef,
  scope?: Scope,
): RowGroup[] {
  const groups = call('groupRows', [
    rows,
    propId,
    database,
    today,
    view ?? null,
    scope ? mirrorOf(scope.state) : null,
    scope?.databaseId ?? null,
  ]) as Array<Omit<RowGroup, 'rows'> & { rows: PageId[] }>;
  return groups.map((group) => ({ ...group, rows: rowsById(group.rows, rows) }));
}

export function newOption(name: string, index: number, newId: () => string): SelectOption {
  return call('newOption', [name, index], ids(newId)) as SelectOption;
}

export function newView(type: ViewType, database: DatabaseDef, newId: () => string): ViewDef {
  return call('newView', [type, database], ids(newId)) as ViewDef;
}

export function optionsFromValues(from: PropDef, values: PropValue[], newId: () => string): SelectOption[] {
  return call('optionsFromValues', [from, values.map((value) => value ?? null)], ids(newId)) as SelectOption[];
}

export function propType(database: DatabaseDef, propId: string): PropType | 'title' | null {
  return call('propType', [database, propId]) as PropType | 'title' | null;
}

export function rowsOf(state: WorkspaceState, databaseId: PageId): PageMeta[] {
  return pagesById(call('rowsOf', [mirrorOf(state), databaseId]), state.pages);
}

export function valueOf(page: PageMeta, propId: string, database?: DatabaseDef): PropValue {
  return call('valueOf', [page, propId, database ?? null]) as PropValue;
}

// With a `scope`, a filter or a sort on a rollup or a reverse relation reads its value
export function visibleRows(
  rows: PageMeta[],
  view: ViewDef,
  database: DatabaseDef,
  today: string,
  scope?: Scope,
): PageMeta[] {
  const ids = call('visibleRows', [
    rows,
    view,
    database,
    today,
    scope ? mirrorOf(scope.state) : null,
    scope?.databaseId ?? null,
  ]);
  return rowsById(ids, rows);
}

// Every formula property of every row: `{rowId: {propId: value | {error}}}`. `today` is the local day,
// optionally with `THH:MM` for now().
export function formulaValues(
  database: DatabaseDef,
  rows: PageMeta[],
  today: string,
): Record<PageId, Record<string, FormulaValue>> {
  return call('formulaValues', [database, rows, today]) as Record<PageId, Record<string, FormulaValue>>;
}

// `at` is the position in `expr` in UTF-16 code units, an index into the JavaScript string
export function checkFormula(expr: string, database: DatabaseDef): FormulaCheck {
  return call('checkFormula', [expr, database]) as FormulaCheck;
}

// Every formula, rollup, reverse relation, created and edited property of the rows: `{rowId: {propId: value |
// {error}}}`, computed in one context over the pages of the scope. A date is text, a list is the texts of a
// rollup's `showOriginal` or the link texts of a reverse relation (resolve them with `resolveRelation`), created and
// edited are milliseconds. `rows` are the rows of `scope.databaseId` as the editor holds them.
export function computedValues(
  scope: Scope,
  database: DatabaseDef,
  rows: PageMeta[],
  today: string,
): Record<PageId, Record<string, ComputedValue>> {
  return call('computedValues', [mirrorOf(scope.state), scope.databaseId, database, rows, today]) as Record<
    PageId,
    Record<string, ComputedValue>
  >;
}

// The footer of a table: `view.calcs` over the rows the view's filters keep. `rows` are all the rows of the database.
export function calcValues(
  scope: Scope,
  database: DatabaseDef,
  view: ViewDef,
  rows: PageMeta[],
  today: string,
): Record<string, CalcCell> {
  return call('calcValues', [mirrorOf(scope.state), scope.databaseId, database, view, rows, today]) as Record<
    string,
    CalcCell
  >;
}

// The series of a chart view over the rows its filters keep; `{error}` when the chart cannot be drawn.
export function chartSeries(
  scope: Scope,
  database: DatabaseDef,
  view: ViewDef,
  rows: PageMeta[],
  today: string,
): ChartSeries | { error: string } {
  return call('chartSeries', [mirrorOf(scope.state), scope.databaseId, database, view, rows, today]) as
    | ChartSeries
    | { error: string };
}

// A link of a cell of the relation property `prop` (the text inside `[[ ]]`) by the one rule of the core.
export function resolveRelation(state: WorkspaceState, prop: PropDef, link: string): RelationResolution {
  return call('resolveRelation', [mirrorOf(state), prop, link]) as RelationResolution;
}

// The text the picker stores for `rowId` in a cell of `prop`: its title when that is unique among the candidates,
// else its vault path without `.md`; null when the row is not in the state.
export function relationLinkTarget(state: WorkspaceState, prop: PropDef, rowId: PageId): string | null {
  return call('relationLinkTarget', [mirrorOf(state), prop, rowId]) as string | null;
}

// The live rows of `sourceDatabaseId` whose forward relation `forwardProp` resolves to the row `targetId`.
export function reverseRows(
  state: WorkspaceState,
  sourceDatabaseId: PageId,
  forwardProp: PropDef,
  targetId: PageId,
): PageMeta[] {
  return pagesById(call('reverseRows', [mirrorOf(state), sourceDatabaseId, forwardProp, targetId]), state.pages);
}

// The rows in nested order by the database's `subItems` property. `visibleIds` is what a view shows, in its order
// (all the rows when absent); a row whose parent is not among them, and every row of a cycle, is at the top level.
export function subItemTree(
  state: WorkspaceState,
  databaseId: PageId,
  database: DatabaseDef,
  visibleIds?: PageId[],
): SubItemNode[] {
  return call('subItemTree', [mirrorOf(state), databaseId, database, visibleIds ?? null]) as SubItemNode[];
}

// Whether making `newParent` the parent of `rowId` would make a cycle: the row itself or one of its sub-items.
export function wouldCycle(
  state: WorkspaceState,
  databaseId: PageId,
  database: DatabaseDef,
  rowId: PageId,
  newParent: PageId,
): boolean {
  return call('wouldCycle', [mirrorOf(state), databaseId, database, rowId, newParent]) as boolean;
}

// The calculations offered for a type: a property type, 'title', or `resultType(prop)` of a formula or a rollup.
export function aggregateFunctions(type: PropType | 'title'): AggregateFunction[] {
  return call('aggregateFunctions', [type]) as AggregateFunction[];
}

// What a property's values are: its type, except a formula gives its `result` ('text' without one) and a rollup
// gives 'number', 'date' or 'text' by its function. The type `filterOpsFor` and `aggregateFunctions` take.
export function resultType(prop: PropDef): PropType | 'title' {
  return call('resultType', [prop]) as PropType | 'title';
}

// ---------------------------------------------------------------------------------------------
// core/properties, core/migrations, core/recurring, core/vault

export function adoptRows(
  database: DatabaseDef,
  rows: Array<Pick<PageMeta, 'id' | 'properties' | 'extra'>>,
  newId: () => string,
  addKeys: string[] = [],
): Adoption {
  return call('adoptRows', [database, rows, addKeys], ids(newId)) as Adoption;
}

export function inferFrontmatterType(values: unknown[]): PropType | null {
  return call('inferFrontmatterType', [values.map((value) => value ?? null)]) as PropType | null;
}

export function unclaimedKeys(database: DatabaseDef, rows: Array<Pick<PageMeta, 'extra'>>): string[] {
  return call('unclaimedKeys', [database, rows]) as string[];
}

export function findKey(data: Record<string, unknown>, name: string): string | undefined {
  return (call('findKey', [data, name]) as string | null) ?? undefined;
}

export function reservedPropertyName(name: string): boolean {
  return call('reservedPropertyName', [name]) as boolean;
}

// ---------------------------------------------------------------------------------------------
// core/commands

/**
 * Applies `commands`, in order, to the pages of `state` and returns only the pages they change
 * (`null` = removed): the editor's optimistic overlay. The reducer is the core's (`core::commands::reduce`);
 * it throws a `CoreError` when the core refuses a command.
 */
export function applyCommands(state: WorkspaceState, commands: readonly unknown[]): Record<PageId, PageMeta | null> {
  return call('applyCommands', [mirrorOf(state), commands]) as Record<PageId, PageMeta | null>;
}

// ---------------------------------------------------------------------------------------------
// Database view logic and command plans

export function dayNumber(key: string): number | null {
  return call('dayNumber', [key]) as number | null;
}

export function dayKey(day: number): string {
  return call('dayKey', [day]) as string;
}

export function timelineBars(scope: Scope, database: DatabaseDef, view: ViewDef, rows: PageMeta[], today: string): {
  start: PropDef | null;
  end: PropDef | null;
  bars: Array<{ row: PageMeta; span: Span }>;
  undated: PageMeta[];
} {
  const { start, end, bars, undated } = call('timelineBars', [mirrorOf(scope.state), scope.databaseId, database, view, rows, today], {
    [UTC_OFFSET]: (ms) => String(-new Date(Number(ms)).getTimezoneOffset()),
  }) as { start: PropDef | null; end: PropDef | null; bars: Array<Span & { id: PageId }>; undated: PageId[] };
  const byId = new Map(rows.map((row) => [row.id, row]));
  return {
    start, end,
    bars: bars.map(({ id, start, end }) => ({ row: byId.get(id)!, span: { start, end } })),
    undated: undated.map((id) => byId.get(id)!),
  };
}

export function canDrag(start: PropDef | null, end: PropDef | null): boolean {
  return call('canDrag', [start, end]) as boolean;
}

export function dragSpan(span: Span, mode: DragMode, days: number): Span {
  return call('dragSpan', [span, mode, days]) as Span;
}

export function daysFor(dx: number, zoom: Zoom): number {
  return call('daysFor', [Number.isNaN(dx) ? 0 : dx, zoom]) as number;
}

export function dropCommand(rowId: PageId, span: Span, start: PropDef, end: PropDef | null, now: number): unknown {
  return call('dropCommand', [rowId, span, start, end, now]);
}

export function axisRange(spans: readonly Span[], today: number, zoom: Zoom): { first: number; last: number; clamped: boolean } {
  return call('axisRange', [spans, today, zoom]) as { first: number; last: number; clamped: boolean };
}

type RawTick = Omit<Tick, 'label'> & {
  style: 'plain' | 'month' | 'monthDay' | 'monthYear';
  label: string | null;
  date: { year: number; month: number; day: number };
};

export function axisOf(first: number, last: number, zoom: Zoom, locale?: string): Axis {
  const raw = call('axisOf', [first, last, zoom]) as { ticks: RawTick[]; groups: RawTick[]; truncated: boolean };
  if (raw.truncated) return { ticks: [], groups: [], truncated: true };
  const formatters = {
    monthDay: zoom === 'week' ? new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric', timeZone: 'UTC' }) : null,
    month: zoom === 'month' ? new Intl.DateTimeFormat(locale, { month: 'short', timeZone: 'UTC' }) : null,
    monthYear: zoom === 'day' || zoom === 'week' ? new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric', timeZone: 'UTC' }) : null,
  };
  const instant = new Date(0);
  const tick = ({ day, days, style, label, date }: RawTick): Tick => {
    if (style === 'plain') return { day, days, label: label! };
    instant.setUTCFullYear(date.year, date.month - 1, date.day);
    return { day, days, label: formatters[style]!.format(instant) };
  };
  return { ticks: raw.ticks.map(tick), groups: raw.groups.map(tick), truncated: false };
}

export function openingScroll(spans: readonly Span[], today: number, first: number, zoom: Zoom, visible: number): number {
  return call('openingScroll', [spans, today, first, zoom, visible]) as number;
}

export function clampSpan(span: Span, first: number, last: number): Span {
  return call('clampSpan', [span, first, last]) as Span;
}

export function dependencyEdges(state: WorkspaceState, database: DatabaseDef, rows: readonly PageMeta[]): Edge[] {
  const entries = rows.map((row) => state.pages[row.id] === row ? row.id : row);
  return call('dependencyEdges', [mirrorOf(state), database, entries]) as Edge[];
}

export function arrowPath(fromX: number, fromY: number, toX: number, toY: number, rowHeight: number): string {
  return call('arrowPath', [fromX, fromY, toX, toY, rowHeight]) as string;
}

export function shownIds(database: DatabaseDef, view: ViewDef): string[] {
  return (call('shownIndexes', [database, view]) as number[]).map((i) => database.properties[i]!.id);
}

export function shownProps(database: DatabaseDef, view: ViewDef): PropDef[] {
  return (call('shownIndexes', [database, view]) as number[]).map((i) => database.properties[i]!);
}

export function hiddenProps(database: DatabaseDef, view: ViewDef): PropDef[] {
  return (call('hiddenIndexes', [database, view]) as number[]).map((i) => database.properties[i]!);
}

export function toggleShown(database: DatabaseDef, view: ViewDef, propId: string): ViewDef {
  return call('toggleShown', [database, view, propId]) as ViewDef;
}

export function moveShown(database: DatabaseDef, view: ViewDef, propId: string, anchor: ShownAnchor): ViewDef | null {
  return call('moveShown', [database, view, propId, anchor]) as ViewDef | null;
}

export function frozenCount(view: ViewDef, shown: number): number {
  return call('frozenCount', [view.frozen ?? null, shown]) as number;
}

export function groupKeyOf(key: string | null): string {
  return call('groupKeyOf', [key]) as string;
}

export function reorderGroups(keys: string[], key: string, anchor: ShownAnchor): string[] | null {
  return call('reorderGroups', [keys, key, anchor]) as string[] | null;
}

export function toggleGroupHidden(view: ViewDef, key: string): ViewDef {
  return call('toggleGroupHidden', [view, key]) as ViewDef;
}

export function withCalc(view: ViewDef, key: string, fn: AggregateFunction | null): ViewDef {
  return call('withCalc', [view, key, fn]) as ViewDef;
}

export function isNested(database: DatabaseDef, view: ViewDef): boolean {
  return call('isNested', [database, view]) as boolean;
}

export function shownNodes(nodes: readonly SubItemNode[], collapsed: ReadonlySet<PageId>): SubItemNode[] {
  return (call('shownNodes', [nodes, [...collapsed]]) as number[]).map((i) => nodes[i]!);
}

interface TemplateValues {
  database: DatabaseDef;
  properties: Record<string, PropValue>;
  extra: Record<string, unknown>;
}

export function readTemplateValues(database: DatabaseDef, extra: Record<string, unknown>): TemplateValues {
  return call('readTemplateValues', [database, extra]) as TemplateValues;
}

export function isTemplateComputed(prop: PropDef): boolean {
  return call('isTemplateComputed', [prop]) as boolean;
}

export function cellValue(prop: PropDef, row: PageMeta, computed: ComputedValues | null): CellValue {
  return call('cellValue', [prop, row, computed]) as CellValue;
}

export function cellValues(database: DatabaseDef, rows: PageMeta[], computed: ComputedValues | null): ComputedValues {
  return call('cellValues', [database, rows, computed]) as ComputedValues;
}

export function hasComputed(database: DatabaseDef): boolean {
  return call('hasComputed', [database]) as boolean;
}

export function templatesOf(state: WorkspaceState, dbId: PageId): PageMeta[] {
  return pagesById(call('templatesOf', [mirrorOf(state), dbId]), state.pages);
}

export function templateTitle(page: Pick<PageMeta, 'title'>): string | null {
  return call('templateTitle', [page.title]) as string | null;
}

export function templateTarget(state: WorkspaceState, page: PageMeta): { id: PageId; database: DatabaseDef } | null {
  return call('templateTarget', [mirrorOf(state), page.id]) as { id: PageId; database: DatabaseDef } | null;
}

export function freeName(database: DatabaseDef, base: string): string {
  return call('freeName', [database, base]) as string;
}

export function linksOf(value: PropValue | undefined): string[] {
  return call('linksOf', [value]) as string[];
}

export function isReverseRelation(prop: PropDef): boolean {
  return call('isReverseRelation', [prop]) as boolean;
}

export function isComputedProp(prop: PropDef): boolean {
  return call('isComputedProp', [prop]) as boolean;
}

export function reverseOfProp(state: WorkspaceState, sourceDbId: PageId, forwardId: string): { dbId: PageId; prop: PropDef } | null {
  return call('reverseOfProp', [mirrorOf(state), sourceDbId, forwardId]) as { dbId: PageId; prop: PropDef } | null;
}

export function planTurnOn(state: WorkspaceState, dbId: PageId, key: SelfRelation, newId: () => string, now: number): Plan {
  return call('planTurnOn', [mirrorOf(state), dbId, key, now], ids(newId)) as Plan;
}

export function planDatabaseSet(state: WorkspaceState, dbId: PageId, database: DatabaseDef, addKeys: string[], newId: () => string, now: number): Plan {
  return call('planDatabaseSet', [mirrorOf(state), dbId, database, addKeys, now], ids(newId)) as Plan;
}

export function planMoveViewProperty(state: WorkspaceState, dbId: PageId, viewId: string, propId: string, anchor: ShownAnchor, newId: () => string, now: number): Plan {
  return call('planMoveViewProperty', [mirrorOf(state), dbId, viewId, propId, anchor, now], ids(newId)) as Plan;
}

export function planInsertProperty(state: WorkspaceState, dbId: PageId, prop: PropDef, anchor: ShownAnchor, viewId: string | undefined, newId: () => string, now: number): Plan {
  return call('planInsertProperty', [mirrorOf(state), dbId, prop, anchor, viewId, now], ids(newId)) as Plan;
}

export function planSetDescription(state: WorkspaceState, dbId: PageId, text: string, newId: () => string, now: number): Plan {
  return call('planSetDescription', [mirrorOf(state), dbId, text, now], ids(newId)) as Plan;
}

export function planSetDefaultTemplate(state: WorkspaceState, dbId: PageId, templateId: PageId | null, newId: () => string, now: number): Plan {
  return call('planSetDefaultTemplate', [mirrorOf(state), dbId, templateId, now], ids(newId)) as Plan;
}

export function planSetValue(state: WorkspaceState, rowId: PageId, propId: string, value: PropValue, now: number): Plan {
  return call('planSetValue', [mirrorOf(state), rowId, propId, value, now]) as Plan;
}

export function planSetOptionValue(state: WorkspaceState, dbId: PageId, rowId: PageId, propId: string, name: string, selected: string[], multi: boolean, newId: () => string, now: number): Plan {
  return call('planSetOptionValue', [mirrorOf(state), dbId, rowId, propId, name, selected, multi, now], ids(newId)) as Plan;
}

export function planCreateRow(state: WorkspaceState, dbId: PageId, values: Record<string, PropValue>, title: string, newId: () => string, now: number): Plan {
  return call('planCreateRow', [mirrorOf(state), dbId, values, title, now], ids(newId)) as Plan;
}

export function planCreateRowFromTemplate(state: WorkspaceState, dbId: PageId, templateId: PageId, values: Record<string, PropValue>, newId: () => string, now: number, tz: number): Plan {
  return call('planCreateRowFromTemplate', [mirrorOf(state), dbId, templateId, values, now, tz], ids(newId)) as Plan;
}

export function planCreateDefaultRow(state: WorkspaceState, dbId: PageId, values: Record<string, PropValue>, newId: () => string, now: number, tz: number): Plan {
  return call('planCreateDefaultRow', [mirrorOf(state), dbId, values, now, tz], ids(newId)) as Plan;
}

export function planCreateTemplate(state: WorkspaceState, dbId: PageId, newId: () => string, now: number): Plan {
  return call('planCreateTemplate', [mirrorOf(state), dbId, now], ids(newId)) as Plan;
}

export function planRemoveProperty(state: WorkspaceState, dbId: PageId, propId: string, newId: () => string, now: number): Plan {
  return call('planRemoveProperty', [mirrorOf(state), dbId, propId, now], ids(newId)) as Plan;
}

export function planSetReverseShown(state: WorkspaceState, dbId: PageId, prop: PropDef, shown: boolean, relatedLabel: string, newId: () => string, now: number): Plan {
  return call('planSetReverseShown', [mirrorOf(state), dbId, prop, shown, relatedLabel, now], ids(newId)) as Plan;
}

export function planSetRelationLink(state: WorkspaceState, dbId: PageId, rowId: PageId, prop: PropDef, targetId: PageId, on: boolean, now: number): Plan {
  return call('planSetRelationLink', [mirrorOf(state), dbId, rowId, prop, targetId, on, now]) as Plan;
}

export function planSetReverseLink(state: WorkspaceState, rowId: PageId, reverse: PropDef, sourceRowId: PageId, on: boolean, now: number): Plan {
  return call('planSetReverseLink', [mirrorOf(state), rowId, reverse, sourceRowId, on, now]) as Plan;
}

// Editor tables: the core supplies data and decisions, not ProseMirror transactions.

export type SlashSection = 'basic' | 'media' | 'layout' | 'pagesAndData' | 'mathsAndDiagrams' | 'visual';
export type HeadingLevel = 1 | 2 | 3 | 4 | 5 | 6;
export type TurnTarget =
  | { kind: 'paragraph' | 'bulletList' | 'orderedList' | 'taskList' | 'checklist' | 'blockquote' | 'codeBlock' }
  | { kind: 'heading'; level: HeadingLevel }
  | { kind: 'toggle'; level?: HeadingLevel };
export type InsertNode =
  | { type: 'horizontalRule' | 'tableOfContents' }
  | { type: 'button'; attrs: { json: string; valid: boolean } }
  | { type: 'htmlEmbed'; attrs: { html: string } }
  | { type: 'table'; rows: number; columns: number; headerRow: boolean }
  | { type: 'columns'; columns: number }
  | { type: 'codeBlock'; attrs: { language: string }; text: string }
  | { type: 'callout'; attrs: { kind: string; meta: string; title: string }; text: string };
export type SlashAction =
  | { kind: 'turn'; target: TurnTarget | { kind: 'callout'; tone: 'note' } }
  | { kind: 'insertBlock'; node: InsertNode; select: 'node' | 'after' | 'firstCell' | 'firstColumn' | 'endOfText' }
  | { kind: 'pickFiles'; accept: string; multiple: boolean }
  | { kind: 'sourceDialog'; titleKey: TranslationKey; language: string; onSave: 'imageIfYoutubeId' | 'bookmark' }
  | { kind: 'mathDialog'; block: boolean }
  | { kind: 'toggleMark'; mark: 'highlight' }
  | { kind: 'createChild'; embed: boolean }
  | { kind: 'linkedViewPicker' }
  | { kind: 'insertText'; text: string };
export interface SlashItem {
  id: string;
  titleKey: TranslationKey;
  descriptionKey: TranslationKey;
  keywordsKey: TranslationKey;
  icon: string;
  hint: string | null;
  section: SlashSection;
  action: SlashAction;
}
export interface SlashHit { id: string; section: SlashSection | null }
export interface TurnEntry { slashId: string; titleKey: TranslationKey; target: TurnTarget; icon: string }
export interface BlockKind { kind: string; level: number | null }
export interface Counts { words: number; characters: number }
export interface BlockFacts {
  nodeType: string;
  level?: number | null;
  text: string;
  tone?: string | null;
  icon?: string | null;
  title?: string | null;
  align?: string | null;
  fileId?: string | null;
  // a taskList that is a checklist rather than a to-do list
  checklist?: boolean;
  editedKnown: boolean;
  counts: Counts;
}
export interface Label { key: TranslationKey; params: { colour: TranslationKey | null } | null }
export interface MenuSurface {
  label: Label;
  search: Label | null;
  noResults: Label | null;
  placement: 'bottom-start' | 'right-start';
}
export type MenuNode =
  | { id: string; label: Label; icon: string | null; shortcut: string | null; danger: boolean; disabled: boolean | null; checked: boolean | null }
  | { id: string; label: Label; icon: string | null; submenu: MenuNode[] }
  | { separator: true }
  | { label: Label }
  | { edited: boolean; counts: Counts };
export interface EditorMenu { surface: MenuSurface; entries: MenuNode[] }
export type ToolbarItem =
  | { divider: true }
  | { id: string; label: Label; icon: string; shortcut: string | null; pressed: { mark: string } | { heading: HeadingLevel } | null };
export type LinkMenuItem =
  | { id: 'preview' }
  | { id: 'open' | 'copy' | 'edit' | 'remove'; label: Label; icon: string };
export type MediaKind = 'audio' | 'video' | 'pdf' | 'html';

let slashCatalog: readonly SlashItem[] | null = null;
let turnCatalog: readonly TurnEntry[] | null = null;
let toolbarCatalog: readonly ToolbarItem[] | null = null;
let linkCatalog: readonly LinkMenuItem[] | null = null;

export function slashItems(): readonly SlashItem[] {
  return slashCatalog ??= call('slashItems', []) as SlashItem[];
}

export function slashSearch(query: string, titles: readonly string[], keywords: readonly string[]): SlashHit[] {
  return call('slashSearch', [query, titles, keywords]) as SlashHit[];
}

export function turnTargets(): readonly TurnEntry[] {
  return turnCatalog ??= call('turnTargets', []) as TurnEntry[];
}

export function isTurnTarget(value: unknown): TurnTarget | null {
  if (typeof value !== 'object' || value === null || !('kind' in value)) return null;
  const kind = typeof value.kind === 'string' ? value.kind : null;
  const level = kind === 'heading' && 'level' in value && typeof value.level === 'number' ? value.level : null;
  return call('isTurnTarget', [kind, level]) as TurnTarget | null;
}

export function blockKind(nodeType: string, parentListType: string | null, level: number | null): BlockKind {
  return call('blockKind', [nodeType, parentListType, level]) as BlockKind;
}

export function blockMenu(facts: BlockFacts): EditorMenu {
  return call('blockMenu', [facts]) as EditorMenu;
}

export function tableGripMenu(axis: 'row' | 'column', index: number, rows: number, columns: number, headerColumn: boolean): EditorMenu {
  return call('tableGripMenu', [axis, index, rows, columns, headerColumn]) as EditorMenu;
}

export function inlineToolbar(): readonly ToolbarItem[] {
  return toolbarCatalog ??= call('inlineToolbar', []) as ToolbarItem[];
}

export function linkMenu(): readonly LinkMenuItem[] {
  return linkCatalog ??= call('linkMenu', []) as LinkMenuItem[];
}

export function blockCounts(texts: readonly string[]): Counts {
  return call('blockCounts', [texts]) as Counts;
}

export function resolveMediaPath(src: string, pagePath: string | null, mode: 'any' | 'dotPrefixed'): string | null {
  return call('resolveMediaPath', [src, pagePath, mode]) as string | null;
}

export function vaultFileUrl(path: string): string {
  return call('vaultFileUrl', [path]) as string;
}

export function mediaKind(name: string): MediaKind | null {
  return call('mediaKind', [name]) as MediaKind | null;
}

export function youtubeId(src: string): string | null {
  return call('youtubeId', [src]) as string | null;
}
