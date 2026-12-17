// The one description of a chart that both surfaces build and `drawChart` reads. A fence and a database view differ
// only in where the points come from: `fromFence` and `fromSeries`.
import type { ChartKind, ChartScheme, ChartSeries, ColorName, PageId, PropValue } from '../../core/model';
import type { ChartBlock, ChartRow } from '../../core/richBlocks';

export interface ChartAnimate {
  // milliseconds, 0 to 5000; 600 when absent, 0 turns the animation off
  duration?: number;
  // a button that builds the chart point by point
  play?: boolean;
}

export interface ChartSpecPoint {
  key: string | null;
  label: string;
  // null for a cell of a heatmap that has no rows
  value: number | null;
  // a scatter or bubble point
  x?: number;
  y?: number;
  size?: number;
  // the day of a calendar point, YYYY-MM-DD
  date?: string;
  // the value as its source shows it (a currency, a percentage); the number and the unit when absent
  text?: string;
  // the colour of the option the point stands for
  color?: ColorName;
  // the rows the point sums up, which a click opens
  rows?: readonly PageId[];
  // a wiki link a click opens
  link?: string;
}

// The points of every series are in the order of the first one: the categories of a bar, line, area, radar or polar chart,
// and the columns of a heatmap, whose series are its rows.
export interface ChartSpecSeries {
  name: string;
  color?: ColorName;
  points: ChartSpecPoint[];
}

export interface ChartSpec {
  kind: ChartKind;
  title?: string;
  unit?: string;
  stacked?: boolean;
  scheme?: ChartScheme;
  animate?: ChartAnimate;
  series: ChartSpecSeries[];
}

// the colours a chart has without a scheme, in the order its series and slices take them
export const PALETTE = ['blue', 'orange', 'green', 'purple', 'pink', 'brown', 'yellow', 'red', 'gray'] as const;

// the kinds ECharts draws; a cloud is plain DOM (`cloud.ts`)
export type PlotSpec = ChartSpec & { kind: Exclude<ChartKind, 'cloud'> };
export const isPlot = (spec: ChartSpec): spec is PlotSpec => spec.kind !== 'cloud';

// the name of each kind in English and in Korean
export const KIND_NAMES: Record<ChartKind, [string, string]> = {
  bar: ['Bar chart', '가로 막대 차트'],
  column: ['Column chart', '세로 막대 차트'],
  line: ['Line chart', '꺾은선 차트'],
  area: ['Area chart', '영역 차트'],
  donut: ['Donut chart', '도넛 차트'],
  pie: ['Pie chart', '원형 차트'],
  radar: ['Radar chart', '방사형 차트'],
  polar: ['Polar chart', '극좌표 차트'],
  scatter: ['Scatter chart', '산점도'],
  bubble: ['Bubble chart', '버블 차트'],
  heatmap: ['Heatmap', '히트맵'],
  calendar: ['Calendar chart', '달력 차트'],
  cloud: ['Word cloud', '태그 클라우드'],
};

export const CALENDAR_CELL_SIZE = 16;
export const CALENDAR_LEFT = 36;
export const CALENDAR_RIGHT = 8;
export const YEAR_HEIGHT = 150;
const CALENDAR_MIN_MONTHS = 3;

// the months a calendar shows in one year: first and last day inclusive, and the weeks they span
export interface CalendarRange {
  year: string;
  from: string;
  to: string;
  weeks: number;
}

const pad2 = (value: number): string => String(value).padStart(2, '0');
const monthNumber = (month: string): number => {
  const [year, mon] = month.split('-').map(Number) as [number, number];
  return year * 12 + mon - 1;
};
const monthString = (index: number): string => `${Math.floor(index / 12)}-${pad2((index % 12) + 1)}`;
const lastDay = (month: string): string => {
  const [year, mon] = month.split('-').map(Number) as [number, number];
  return `${month}-${pad2(new Date(Date.UTC(year, mon, 0)).getUTCDate())}`;
};
const weeksOf = (from: string, to: string): number => {
  const day = 86_400_000;
  const start = Date.parse(`${from}T00:00:00Z`);
  const end = Date.parse(`${to}T00:00:00Z`);
  const first = start - new Date(start).getUTCDay() * day;
  const last = end - new Date(end).getUTCDay() * day;
  return Math.round((last - first) / (7 * day)) + 1;
};

// The months a calendar chart shows: the data's earliest month through its latest, extended back to at least three
// months, split into one range for each calendar year it touches.
export function calendarRanges(points: readonly ChartSpecPoint[]): CalendarRange[] {
  const dates = points.map(point => point.date).filter((date): date is string => !!date).sort();
  const firstDate = dates[0];
  const lastDate = dates.at(-1);
  if (!firstDate || !lastDate) return [];
  const first = monthNumber(firstDate.slice(0, 7));
  const last = monthNumber(lastDate.slice(0, 7));
  const start = Math.min(first, last - (CALENDAR_MIN_MONTHS - 1));
  const ranges: CalendarRange[] = [];
  for (let year = Math.floor(start / 12); year <= Math.floor(last / 12); year++) {
    const firstMonth = Math.max(start, year * 12);
    const lastMonth = Math.min(last, year * 12 + 11);
    const from = `${monthString(firstMonth)}-01`;
    const to = lastDay(monthString(lastMonth));
    ranges.push({ year: String(year), from, to, weeks: weeksOf(from, to) });
  }
  return ranges;
}

// the height of the plot in pixels
export function plotHeight(spec: PlotSpec): number {
  const count = spec.series[0]?.points.length ?? 0;
  switch (spec.kind) {
    case 'bar': return Math.max(220, count * (spec.series.length > 1 ? spec.series.length * 14 + 14 : 32) + 48);
    case 'heatmap': return spec.series.length * 30 + 110;
    case 'calendar': return calendarRanges(spec.series[0]?.points ?? []).length * YEAR_HEIGHT + 40;
    case 'pie': case 'donut': return 300;
    case 'radar': case 'polar': return 340;
    default: return 280;
  }
}

// the width a calendar needs for square cells; a narrower block scrolls sideways instead of squeezing them
export function plotWidth(spec: PlotSpec): number | undefined {
  if (spec.kind !== 'calendar') return undefined;
  const ranges = calendarRanges(spec.series[0]?.points ?? []);
  if (!ranges.length) return undefined;
  return CALENDAR_LEFT + Math.max(...ranges.map(range => range.weeks)) * CALENDAR_CELL_SIZE + CALENDAR_RIGHT;
}

export const DEFAULT_DURATION = 600;
export const MAX_DURATION = 5000;

// the length of the animation in milliseconds; none under reduced motion
export function durationOf(animate: ChartAnimate | undefined, reducedMotion: boolean): number {
  if (reducedMotion) return 0;
  return Math.min(MAX_DURATION, Math.max(0, animate?.duration ?? DEFAULT_DURATION));
}

const numberOf = (value: PropValue): number => (typeof value === 'number' ? value : 0);

// What a binder read from the page's data: the label of every row, and one column of numbers for each value name. The
// rows are the database rows the points stand for, when the source is a database.
export interface BoundData {
  labels: string[];
  columns: { name: string; values: number[] }[];
  rows?: PageId[];
}

type Row<T> = Extract<ChartRow, T>;

const pointOf = (label: string, value: number, link?: string): ChartSpecPoint => (link ? { key: label, label, value, link } : { key: label, label, value });

// the series of the inline `data` rows; the core has checked the rows against the type
function dataSeries(block: ChartBlock): ChartSpecSeries[] {
  const rows = block.data ?? [];
  const title = block.title ?? '';
  switch (block.type) {
    case 'scatter': case 'bubble': {
      const items = rows.filter((row): row is Row<{ x: number }> => 'x' in row && typeof row.x === 'number');
      return [{ name: title, points: items.map(({ x, y, size, label, link }) => {
        const point: ChartSpecPoint = { key: label ?? null, label: label ?? `${x}, ${y}`, value: y, x, y };
        if (size !== undefined) point.size = size;
        if (link) point.link = link;
        return point;
      }) }];
    }
    case 'heatmap': {
      const cells = rows.filter((row): row is Row<{ x: string }> => 'x' in row && typeof row.x === 'string');
      const columns = [...new Set(cells.map(cell => cell.x))];
      return [...new Set(cells.map(cell => cell.y))].map(y => ({
        name: y,
        points: columns.map(x => {
          const cell = cells.findLast(item => item.x === x && item.y === y);
          return { key: x, label: x, value: cell?.value ?? null };
        }),
      }));
    }
    case 'calendar': {
      const days = rows.filter((row): row is Row<{ date: string }> => 'date' in row);
      return [{ name: title, points: days.map(({ date, value }) => ({ key: date, label: date, value, date })) }];
    }
    default: {
      if (!block.series) {
        return [{ name: title, points: rows.filter((row): row is Row<{ label: string; value: number }> => 'label' in row && 'value' in row).map(row => pointOf(row.label, row.value, row.link)) }];
      }
      const items = rows.filter((row): row is Row<{ values: number[] }> => 'values' in row);
      return block.series.map((name, index) => ({ name, points: items.map(row => pointOf(row.label, row.values[index] ?? 0, row.link)) }));
    }
  }
}

// the series of a table or a database: one for each value column, named by the block's `series` or else the column
function boundSeries(block: ChartBlock, bound: BoundData): ChartSpecSeries[] {
  const single = bound.columns.length === 1;
  return bound.columns.map((column, index) => ({
    name: block.series?.[index] ?? (single ? block.title ?? '' : column.name),
    points: bound.labels.map((label, at) => {
      const point: ChartSpecPoint = pointOf(label, column.values[at]!);
      if (block.type === 'calendar') point.date = label;
      if (bound.rows) point.rows = [bound.rows[at]!];
      return point;
    }),
  }));
}

// A fence draws the points of its inline `data`, or what its binder read from a table or a database. The fence's `bar`
// has always been vertical bars, which a database view calls a column.
export function fromFence(block: ChartBlock, bound?: BoundData): ChartSpec {
  const spec: ChartSpec = {
    kind: block.type === 'bar' ? 'column' : block.type,
    title: block.title,
    series: bound ? boundSeries(block, bound) : dataSeries(block),
  };
  if (block.stacked) spec.stacked = true;
  if (block.unit) spec.unit = block.unit;
  if (block.scheme) spec.scheme = block.scheme;
  if (block.animate) spec.animate = block.animate;
  return spec;
}

// a database view's chart: `result` is what `chartSeries` answered, `title` names the single series
export function fromSeries(result: ChartSeries, title = ''): ChartSpec {
  const { kind } = result;
  // points colour themselves with the options they stand for when any of them has a colour (a gray is the colour of none)
  const coloured = !result.series?.length && result.points.some(source => source.color !== 'gray');
  const point = (source: ChartSeries['points'][number]): ChartSpecPoint => {
    const out: ChartSpecPoint = { key: source.key, label: source.label, value: numberOf(source.value), text: source.text, rows: source.rows };
    if (kind === 'heatmap' && source.count === 0) out.value = null;
    if (kind === 'scatter' || kind === 'bubble') Object.assign(out, { x: source.x, y: source.y, size: source.size });
    if (kind === 'calendar' && source.key) out.date = source.key;
    if (coloured) out.color = source.color;
    return out;
  };
  // the rows that have no value of `x` have no place on a calendar
  const used = (points: ChartSeries['points']) => (kind === 'calendar' ? points.filter(source => source.key !== null) : points);
  const series: ChartSpecSeries[] = result.series?.length
    ? result.series.map(group => ({ name: group.label, ...(group.color === 'gray' ? {} : { color: group.color }), points: used(group.points).map(point) }))
    : [{ name: title, points: used(result.points).map(point) }];
  const spec: ChartSpec = { kind, series };
  if (title) spec.title = title;
  if (result.stacked) spec.stacked = true;
  if (result.scheme) spec.scheme = result.scheme;
  if (result.animate) spec.animate = result.animate;
  return spec;
}
