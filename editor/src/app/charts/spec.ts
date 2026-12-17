// The one description of a chart that both surfaces build and `drawChart` reads. A fence and a database view differ
// only in where the points come from: `fromFence` and `fromSeries`.
import type { ChartKind, ChartScheme, ChartSeries, ColorName, PageId, PropValue } from '../../core/model';
import type { ChartBlock } from '../../core/richBlocks';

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

// the years a calendar's days fall in, ascending
export const calendarYears = (points: readonly ChartSpecPoint[]): string[] => [...new Set(points.map(point => point.date!.slice(0, 4)))].sort();

export const YEAR_HEIGHT = 150;

// the height of the plot in pixels
export function plotHeight(spec: PlotSpec): number {
  const count = spec.series[0]?.points.length ?? 0;
  switch (spec.kind) {
    case 'bar': return Math.max(220, count * (spec.series.length > 1 ? spec.series.length * 14 + 14 : 32) + 48);
    case 'heatmap': return spec.series.length * 30 + 110;
    case 'calendar': return calendarYears(spec.series[0]?.points ?? []).length * YEAR_HEIGHT + 40;
    case 'pie': case 'donut': return 300;
    case 'radar': case 'polar': return 340;
    default: return 280;
  }
}

export const DEFAULT_DURATION = 600;
export const MAX_DURATION = 5000;

// the length of the animation in milliseconds; none under reduced motion
export function durationOf(animate: ChartAnimate | undefined, reducedMotion: boolean): number {
  if (reducedMotion) return 0;
  return Math.min(MAX_DURATION, Math.max(0, animate?.duration ?? DEFAULT_DURATION));
}

const numberOf = (value: PropValue): number => (typeof value === 'number' ? value : 0);

// A fence draws the points its binder read from the page's data, a table or a database. The fence's `bar` has always been
// vertical bars, which a database view calls a column.
export function fromFence(block: ChartBlock, points: readonly { label: string; value: number }[]): ChartSpec {
  return {
    kind: block.type === 'bar' ? 'column' : block.type,
    title: block.title,
    series: [{ name: block.title ?? '', points: points.map(({ label, value }) => ({ key: label, label, value })) }],
  };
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
