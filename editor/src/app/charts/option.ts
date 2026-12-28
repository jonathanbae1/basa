// The ECharts option of a chart spec: one builder per family of kinds, all pure, so a test can read what would be drawn.
import type { EChartsOption } from 'echarts';
import {
  CALENDAR_CELL_SIZE, CALENDAR_LEFT, calendarRanges, KIND_NAMES, YEAR_HEIGHT,
  type ChartSpecPoint, type ChartSpecSeries, type PlotSpec,
} from './spec';
import type { ChartTheme } from './theme';

export interface Motion {
  duration: number;
  ko: boolean;
  // the number of leading points a play shows; every point when absent
  shown?: number;
}

// where ECharts keeps a point: `series` and `index` are what a `showTip` or a `highlight` action takes, `series` is -1 for a
// point ECharts does not draw as an item of its own (a radar's)
export interface PointTarget {
  point: ChartSpecPoint;
  series: number;
  index: number;
  swatch?: string;
}

export interface Built {
  option: EChartsOption;
  targets: PointTarget[];
  // the number of steps a play takes
  total: number;
}

const MONTHS_KO = Array.from({ length: 12 }, (_, month) => `${month + 1}월`);
const DAYS_KO = ['일', '월', '화', '수', '목', '금', '토'];
const MAX_ARIA_POINTS = 12;

const HTML = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' } as const;
// the tooltip is HTML, and a label is whatever a page or a row holds
export const escapeHtml = (text: string): string => text.replace(/[&<>"']/g, char => HTML[char as keyof typeof HTML]);

interface Tip {
  name?: string;
  seriesName?: string;
  marker?: string;
  percent?: number;
  dataIndex?: number;
  data?: { p?: ChartSpecPoint; row?: string };
}

export function buildOption(spec: PlotSpec, theme: ChartTheme, { duration, ko, shown }: Motion): Built {
  const { kind, series } = spec;
  const unit = spec.unit ?? '';
  const first = series[0]?.points ?? [];
  const multiple = series.length > 1;
  const cut = <T>(items: T[]): T[] => (shown === undefined ? items : items.slice(0, shown));
  const text = (point: ChartSpecPoint) => point.text ?? `${point.value ?? ''}${unit}`;
  const sequential = theme.ramps[spec.scheme ?? (kind === 'calendar' ? 'green' : 'blue')];
  // a scheme colours every kind: one series takes its full colour, several take its four strongest steps, darkest first
  const cycle = spec.scheme ? [sequential[4]!, sequential[2]!, sequential[3]!, sequential[1]!] : theme.palette;
  const pointColor = (point: ChartSpecPoint) => (spec.scheme || !point.color ? undefined : theme.colors[point.color]);
  const colorOf = (item: ChartSpecSeries, index: number) =>
    (!spec.scheme && item.color && theme.colors[item.color]) || (multiple ? cycle[index % cycle.length]! : cycle[0]!);
  const colors = series.map(colorOf);
  const lines = { lineStyle: { color: theme.border } };
  const labels = { color: theme.muted };
  const targets: PointTarget[] = [];
  let total = first.length;

  const names = KIND_NAMES[kind][ko ? 1 : 0];
  const head = spec.title ? `${names}: ${spec.title}` : names;
  const description = `${head}. ${first.slice(0, MAX_ARIA_POINTS).map(point => `${point.label} ${text(point)}`).join(', ')}`;

  // the tooltip and the axis line sit at the pointer: ECharts glides the box for 0.4 s and the line for 0.2 s by default,
  // so both trail a moving pointer
  const tooltip = (trigger: 'item' | 'axis', formatter: (params: Tip | Tip[]) => string) => ({
    trigger,
    confine: true,
    transitionDuration: 0,
    axisPointer: { animation: false },
    backgroundColor: theme.background,
    borderColor: theme.border,
    textStyle: { color: theme.text, fontSize: 12 },
    formatter,
  });
  const single = (format: (tip: Tip) => string) => (params: Tip | Tip[]) => format(Array.isArray(params) ? params[0]! : params);
  // the category, and the series that have a point there (a play has not reached the others)
  const categoryTip = (params: Tip | Tip[]) => {
    const list = (Array.isArray(params) ? params : [params]).filter(tip => tip.data?.p);
    const lines = list.map(tip => `${tip.marker ?? ''}${escapeHtml(multiple ? `${tip.seriesName}: ` : `${tip.name}: `)}${escapeHtml(text(tip.data!.p!))}`);
    return `${multiple ? `${escapeHtml(list[0]?.name ?? '')}<br/>` : ''}${lines.join('<br/>')}`;
  };

  const base = {
    animation: duration > 0,
    animationDuration: duration,
    animationDurationUpdate: Math.min(duration, 300),
    color: colors,
    textStyle: { color: theme.muted, ...(theme.font ? { fontFamily: theme.font } : {}) },
    aria: { enabled: true, label: { description } },
  };
  const legend = (data: string[], format?: (name: string) => string) => ({
    type: 'scroll', bottom: 0, data, formatter: format, textStyle: labels, pageTextStyle: labels, pageIconColor: theme.muted,
  });
  const grid = (bottom: number) => ({ left: 8, right: 16, top: 16, bottom, outerBoundsMode: 'same', outerBoundsContain: 'axisLabel' });
  const dataOf = (point: ChartSpecPoint, extra: object = {}) => ({
    name: point.label, value: point.value, p: point, ...(pointColor(point) ? { itemStyle: { color: pointColor(point) } } : {}), ...extra,
  });
  const allTargets = (index: number, points: ChartSpecPoint[]) => points.forEach((point, at) => targets.push({ point, series: index, index: at }));
  const valueRange = (values: number[]): [number, number] => {
    const low = Math.min(0, ...values);
    const high = Math.max(...values);
    return [low, high > low ? high : low + 1];
  };
  const scale = (min: number, max: number, name = 'scale') => ({
    type: 'continuous', min, max, calculable: false, orient: 'horizontal', left: 'center', bottom: 0, itemWidth: 12, itemHeight: 140,
    inRange: { color: sequential }, textStyle: labels, id: name,
  });

  let option: Record<string, unknown>;
  if (kind === 'bar' || kind === 'column' || kind === 'line' || kind === 'area') {
    const horizontal = kind === 'bar';
    const category = {
      type: 'category', data: first.map(point => point.label), inverse: horizontal, axisTick: { show: false },
      axisLine: lines, axisLabel: { ...labels, hideOverlap: true, width: 96, overflow: 'truncate' },
    };
    const value = { type: 'value', axisLabel: { ...labels, ...(unit ? { formatter: `{value}${unit}` } : {}) }, splitLine: lines };
    series.forEach((item, index) => allTargets(index, item.points));
    option = {
      ...base,
      tooltip: tooltip('axis', categoryTip),
      legend: multiple ? legend(series.map(item => item.name)) : undefined,
      grid: grid(multiple ? 40 : 8),
      [horizontal ? 'yAxis' : 'xAxis']: category,
      [horizontal ? 'xAxis' : 'yAxis']: value,
      series: series.map((item, index) => {
        const data = cut(item.points).map(point => dataOf(point));
        const stack = spec.stacked ? { stack: 'total' } : {};
        if (kind === 'bar' || kind === 'column') return { type: 'bar', name: item.name, data, barMaxWidth: 48, ...stack };
        return {
          type: 'line', name: item.name, data, showSymbol: first.length <= 32, symbolSize: 6, lineStyle: { color: colors[index], width: 2 },
          ...(kind === 'area' ? { areaStyle: { color: colors[index], opacity: 0.16 } } : {}), ...stack,
        };
      }),
    };
  } else if (kind === 'polar') {
    series.forEach((item, index) => allTargets(index, item.points));
    option = {
      ...base,
      tooltip: tooltip('axis', categoryTip),
      legend: multiple ? legend(series.map(item => item.name)) : undefined,
      polar: { radius: ['12%', '70%'], center: ['50%', multiple ? '46%' : '50%'] },
      angleAxis: { type: 'category', data: first.map(point => point.label), axisLabel: labels, axisLine: lines, splitLine: lines },
      radiusAxis: { axisLabel: labels, axisLine: { show: false }, splitLine: lines },
      series: series.map(item => ({
        type: 'bar', coordinateSystem: 'polar', name: item.name, data: cut(item.points).map(point => dataOf(point)), ...(spec.stacked ? { stack: 'total' } : {}),
      })),
    };
  } else if (kind === 'radar') {
    const values = series.flatMap(item => item.points.map(point => point.value ?? 0));
    const [low, high] = valueRange(values);
    series.forEach(item => item.points.forEach((point, at) => targets.push({ point, series: -1, index: at })));
    option = {
      ...base,
      tooltip: tooltip('item', single(tip => {
        const item = series[tip.dataIndex ?? 0];
        return `${tip.marker ?? ''}${escapeHtml(item?.name || head)}<br/>${(item?.points ?? []).map(point => `${escapeHtml(point.label)}: ${escapeHtml(text(point))}`).join('<br/>')}`;
      })),
      legend: multiple ? legend(series.map(item => item.name)) : undefined,
      radar: {
        indicator: first.map(point => ({ name: point.label, min: low, max: high + (high - low) * 0.1 })),
        radius: '66%', center: ['50%', multiple ? '45%' : '50%'], triggerEvent: true,
        axisName: labels, axisLine: lines, splitLine: lines, splitArea: { show: false },
      },
      series: [{
        type: 'radar',
        data: series.map((item, index) => ({
          name: item.name,
          value: item.points.map((point, at) => (shown === undefined || at < shown ? point.value ?? 0 : low)),
          lineStyle: { color: colors[index], width: 2 }, areaStyle: { color: colors[index], opacity: 0.18 }, itemStyle: { color: colors[index] },
        })),
      }],
    };
  } else if (kind === 'pie' || kind === 'donut') {
    const slices = first.filter(point => (point.value ?? 0) > 0);
    slices.forEach((point, index) => targets.push({
      point, series: 0, index, swatch: pointColor(point) ?? cycle[index % cycle.length]!,
    }));
    total = slices.length;
    const texts = new Map(slices.map(point => [point.label, text(point)]));
    option = {
      ...base,
      tooltip: tooltip('item', single(tip => `${tip.marker ?? ''}${escapeHtml(tip.name ?? '')}: ${escapeHtml(text(tip.data!.p!))} (${tip.percent}%)`)),
      legend: legend(slices.map(point => point.label), name => `${name}  ${texts.get(name) ?? ''}`),
      series: [{
        type: 'pie', radius: kind === 'donut' ? ['46%', '70%'] : '70%', center: ['50%', '45%'], label: { show: false },
        itemStyle: { borderColor: theme.background, borderWidth: 2 },
        data: cut(slices).map((point, at) => dataOf(point, { itemStyle: { color: targets[at]!.swatch, borderColor: theme.background, borderWidth: 2 } })),
      }],
    };
  } else if (kind === 'scatter' || kind === 'bubble') {
    const peak = Math.max(0, ...series.flatMap(item => item.points.map(point => point.size ?? 0)));
    const diameter = (point: ChartSpecPoint) => (kind === 'bubble' && peak > 0 ? 10 + 38 * Math.sqrt(Math.max(0, point.size ?? 0) / peak) : 10);
    series.forEach((item, index) => allTargets(index, item.points));
    total = Math.max(0, ...series.map(item => item.points.length));
    const axis = { type: 'value', scale: true, axisLabel: labels, axisLine: lines, splitLine: lines };
    option = {
      ...base,
      tooltip: tooltip('item', single(tip => {
        const point = tip.data!.p!;
        const size = kind === 'bubble' ? `, ${point.size}` : '';
        return `${tip.marker ?? ''}${escapeHtml(point.label)}<br/>${point.x}, ${point.y}${size}`;
      })),
      legend: multiple ? legend(series.map(item => item.name)) : undefined,
      grid: grid(multiple ? 40 : 8),
      xAxis: axis,
      yAxis: axis,
      series: series.map(item => ({
        type: 'scatter', name: item.name, itemStyle: { opacity: kind === 'bubble' ? 0.7 : 1 },
        data: cut(item.points).map(point => dataOf(point, { value: [point.x ?? 0, point.y ?? 0], symbolSize: diameter(point) })),
      })),
    };
  } else if (kind === 'heatmap') {
    const cells = series.flatMap((item, row) => item.points.flatMap((point, column) => (point.value === null ? [] : [{ point, row, column }])));
    cells.forEach(({ point }, index) => targets.push({ point, series: 0, index }));
    total = cells.length;
    const [low, high] = valueRange(cells.map(({ point }) => point.value!));
    option = {
      ...base,
      tooltip: tooltip('item', single(tip => `${escapeHtml(`${tip.data!.p!.label} / ${tip.data!.row}`)}: ${escapeHtml(text(tip.data!.p!))}`)),
      visualMap: scale(low, high),
      grid: { left: 8, right: 16, top: 8, bottom: 64, outerBoundsMode: 'same', outerBoundsContain: 'axisLabel' },
      xAxis: { type: 'category', data: first.map(point => point.label), axisTick: { show: false }, axisLine: lines, axisLabel: { ...labels, hideOverlap: true } },
      yAxis: { type: 'category', data: series.map(item => item.name), inverse: true, axisTick: { show: false }, axisLine: { show: false }, axisLabel: { ...labels, width: 96, overflow: 'truncate' } },
      series: [{
        type: 'heatmap', itemStyle: { borderColor: theme.background, borderWidth: 2, borderRadius: 3 }, emphasis: { itemStyle: { borderColor: theme.text } },
        data: cut(cells).map(({ point, row, column }) => ({ value: [column, row, point.value], p: point, row: series[row]!.name })),
      }],
    };
  } else {
    const days = first.filter(point => point.date);
    const ranges = calendarRanges(days);
    const [low, high] = valueRange(days.map(point => point.value ?? 0));
    total = days.length;
    const shownDays = cut(days);
    const counted = ranges.map(() => 0);
    days.forEach(point => {
      const series = ranges.findIndex(range => range.year === point.date!.slice(0, 4));
      targets.push({ point, series, index: counted[series]!++ });
    });
    const crossed = ranges.length > 1;
    const monthLabel = (params: { yyyy: string; M: number; nameMap: string }): string =>
      crossed && params.M === 1 ? `${params.nameMap} ${params.yyyy}` : params.nameMap;
    option = {
      ...base,
      tooltip: tooltip('item', single(tip => `${escapeHtml(tip.data!.p!.date!)}: ${escapeHtml(text(tip.data!.p!))}`)),
      visualMap: scale(low, high),
      calendar: ranges.map((range, index) => ({
        // no right offset: ECharts turns cellSize to auto when both left and right are set, and the cells must stay square
        range: [range.from, range.to], top: 28 + index * YEAR_HEIGHT, left: CALENDAR_LEFT,
        cellSize: [CALENDAR_CELL_SIZE, CALENDAR_CELL_SIZE], splitLine: { show: false },
        itemStyle: { color: theme.background, borderColor: theme.border, borderWidth: 1 },
        yearLabel: { show: false },
        dayLabel: { color: theme.muted, nameMap: ko ? DAYS_KO : 'en' },
        monthLabel: { color: theme.muted, nameMap: ko ? MONTHS_KO : 'en', ...(crossed ? { formatter: monthLabel } : {}) },
      })),
      series: ranges.map((range, index) => ({
        type: 'heatmap', coordinateSystem: 'calendar', calendarIndex: index,
        data: shownDays.filter(point => point.date!.startsWith(range.year)).map(point => ({ value: [point.date, point.value], p: point })),
      })),
    };
  }
  return { option: option as EChartsOption, targets, total };
}
