import { describe, expect, it } from 'vitest';
import { buildOption, escapeHtml } from './option';
import { plotHeight, type ChartSpecPoint, type PlotSpec } from './spec';
import { THEME } from './testkit';

const pt = (label: string, value: number | null, extra: Partial<ChartSpecPoint> = {}): ChartSpecPoint => ({ key: label, label, value, ...extra });
const spec = (kind: PlotSpec['kind'], series: PlotSpec['series'], extra: Partial<PlotSpec> = {}): PlotSpec => ({ kind, series, ...extra });
const one = (kind: PlotSpec['kind'], extra: Partial<PlotSpec> = {}) =>
  spec(kind, [{ name: 'Count', points: [pt('A', 3), pt('B', 5), pt('C', 1)] }], extra);
const motion = { duration: 600, ko: false };
const build = (input: PlotSpec, shown?: number) => buildOption(input, THEME, { ...motion, shown });
interface TestDatum {
  value?: unknown;
  symbolSize?: number;
  itemStyle?: { color?: string };
}

interface TestSeries {
  type?: string;
  name?: string;
  stack?: string;
  areaStyle?: unknown;
  coordinateSystem?: string;
  calendarIndex?: number;
  radius?: string | string[];
  data: TestDatum[];
}

interface TestTip {
  name?: string;
  seriesName?: string;
  marker?: string;
  data?: { p?: { label: string; value: number | null; text?: string } };
}

interface TestCalendar {
  range: string | [string, string];
  cellSize: [number, number];
  yearLabel: { show: boolean };
  monthLabel: {
    nameMap: Record<number, string>;
    formatter?: (params: { yyyy: string; M: number; nameMap: string }) => string;
  };
}

interface TestOption {
  xAxis: { type: string; data: string[] };
  yAxis: { type: string; data?: string[]; axisLabel: { formatter: string } };
  series: [TestSeries, ...TestSeries[]];
  legend: { data: string[]; formatter: (name: string) => string };
  angleAxis: { type: string; data: string[] };
  radar: { indicator: Array<{ name: string; min?: number; max?: number }> };
  visualMap: { min: number; max: number; inRange: { color: string[] } };
  calendar: TestCalendar[];
  color: string[];
  aria: { label: { description: string } };
  tooltip: { formatter: (params: TestTip | TestTip[]) => string };
}

const option = (input: PlotSpec, shown?: number) => build(input, shown).option as unknown as TestOption;
const data = (series: TestSeries) => series.data.map(item => item.value);

describe('the cartesian kinds', () => {
  it('draws a column chart as bars over a category axis', () => {
    const { xAxis, yAxis, series } = option(one('column'));
    expect(xAxis).toMatchObject({ type: 'category', data: ['A', 'B', 'C'] });
    expect(yAxis.type).toBe('value');
    expect(series).toHaveLength(1);
    expect(series[0]).toMatchObject({ type: 'bar', name: 'Count' });
    expect(data(series[0])).toEqual([3, 5, 1]);
  });

  it('draws a bar chart horizontally, the first category on top', () => {
    const { xAxis, yAxis } = option(one('bar'));
    expect(yAxis).toMatchObject({ type: 'category', inverse: true });
    expect(xAxis.type).toBe('value');
  });

  it('draws a line, and fills it for an area', () => {
    expect(option(one('line')).series[0]).toMatchObject({ type: 'line' });
    expect(option(one('line')).series[0].areaStyle).toBeUndefined();
    expect(option(one('area')).series[0].areaStyle).toBeDefined();
  });

  it('draws a series per group with its name in a legend, stacked when asked', () => {
    const grouped = spec('column', [
      { name: 'Amber', points: [pt('A', 1), pt('B', 2)] },
      { name: 'Blue', points: [pt('A', 3), pt('B', 4)] },
    ]);
    const plain = option(grouped);
    expect(plain.series.map(item => item.name)).toEqual(['Amber', 'Blue']);
    expect(plain.legend.data).toEqual(['Amber', 'Blue']);
    expect(plain.series.every(item => item.stack === undefined)).toBe(true);
    expect(option({ ...grouped, stacked: true }).series.map(item => item.stack)).toEqual(['total', 'total']);
    expect(option(one('column')).legend).toBeUndefined();
  });

  it('puts the unit on the value axis', () => {
    expect(option(one('column', { unit: ' h' })).yAxis.axisLabel.formatter).toBe('{value} h');
  });

  it('draws polar bars on a polar axis', () => {
    const polar = option(one('polar'));
    expect(polar.angleAxis).toMatchObject({ type: 'category', data: ['A', 'B', 'C'] });
    expect(polar.series[0]).toMatchObject({ type: 'bar', coordinateSystem: 'polar' });
  });

  it('draws a radar with one indicator per point and a series per group', () => {
    const radar = option(spec('radar', [
      { name: 'One', points: [pt('A', 3), pt('B', 5)] },
      { name: 'Two', points: [pt('A', 1), pt('B', 2)] },
    ]));
    expect(radar.radar.indicator.map(item => item.name)).toEqual(['A', 'B']);
    expect(radar.radar.indicator[0]!.max).toBeGreaterThan(5);
    expect(radar.series[0].data.map(item => item.value)).toEqual([[3, 5], [1, 2]]);
  });

  it('keeps an all-negative radar inside its scale', () => {
    const radar = option(spec('radar', [{ name: 'Loss', points: [pt('A', -5), pt('B', -2)] }]));
    const indicator = radar.radar.indicator[0] as { min: number; max: number };
    expect(indicator.min).toBeLessThanOrEqual(-5);
    expect(indicator.max).toBeGreaterThan(-2);
  });
});

describe('pie and donut', () => {
  const points = spec('pie', [{ name: 'Count', points: [pt('A', 3), pt('B', 0), pt('C', 1), pt('D', -2)] }]);

  it('draws a slice for each point with a positive value', () => {
    const built = build(points);
    expect(data((built.option as unknown as TestOption).series[0])).toEqual([3, 1]);
    expect(built.targets.map(target => target.point.label)).toEqual(['A', 'C']);
    expect(built.total).toBe(2);
  });

  it('leaves a hole in the middle of a donut', () => {
    expect((option(points).series[0].radius)).toBe('70%');
    expect(option({ ...points, kind: 'donut' }).series[0].radius).toHaveLength(2);
  });

  it('lists each slice with its value in the legend', () => {
    const legend = option(one('pie')).legend;
    expect(legend.formatter('B')).toBe('B  5');
  });
});

describe('scatter and bubble', () => {
  const rows = [pt('r1', 10, { x: 1, y: 10, size: 4 }), pt('r2', 20, { x: 2, y: 20, size: 16 })];

  it('plots each point at its numbers', () => {
    const scatter = option(spec('scatter', [{ name: '', points: rows }]));
    expect(data(scatter.series[0])).toEqual([[1, 10], [2, 20]]);
    expect(scatter.xAxis.type).toBe('value');
    expect(scatter.series[0].data.map(item => item.symbolSize)).toEqual([10, 10]);
  });

  it('sizes a bubble by the area its size gives', () => {
    const sizes = option(spec('bubble', [{ name: '', points: rows }])).series[0].data.map(item => item.symbolSize);
    expect(sizes[1]).toBe(48);
    expect(sizes[0]).toBe(10 + 38 * Math.sqrt(4 / 16));
  });
});

describe('heatmap and calendar', () => {
  it('puts the groups of x across and the rows of by down, and leaves an empty cell out', () => {
    const grid = spec('heatmap', [
      { name: 'Row 1', points: [pt('A', 1), pt('B', null)] },
      { name: 'Row 2', points: [pt('A', 4), pt('B', 2)] },
    ]);
    const built = build(grid);
    const { xAxis, yAxis, series, visualMap } = built.option as unknown as TestOption;
    expect(xAxis.data).toEqual(['A', 'B']);
    expect(yAxis.data).toEqual(['Row 1', 'Row 2']);
    expect(data(series[0])).toEqual([[0, 0, 1], [0, 1, 4], [1, 1, 2]]);
    expect(visualMap).toMatchObject({ min: 0, max: 4 });
    expect(visualMap.inRange.color).toHaveLength(5);
    expect(built.targets).toHaveLength(3);
  });

  it('draws the three months back from a month of data, with square cells', () => {
    const days = spec('calendar', [{ name: '', points: [
      pt('2026-12-01', 1, { date: '2026-12-01' }), pt('2026-12-05', 2, { date: '2026-12-05' }),
      pt('2026-12-10', 3, { date: '2026-12-10' }), pt('2026-12-17', 4, { date: '2026-12-17' }),
      pt('2026-12-24', 5, { date: '2026-12-24' }),
    ] }]);
    const built = build(days);
    const { calendar } = built.option as unknown as TestOption;
    expect(calendar).toHaveLength(1);
    expect(calendar[0]!.range).toEqual(['2026-10-01', '2026-12-31']);
    expect(calendar[0]!.cellSize).toEqual([16, 16]);
    expect(calendar[0]!.cellSize.every(size => size >= 11)).toBe(true);
    // both left and right make ECharts stretch the cells to the block width
    expect(calendar[0]).not.toHaveProperty('right');
    expect(calendar[0]!.yearLabel.show).toBe(false);
    expect(plotHeight(days)).toBe(150 + 40);
  });

  it('draws one calendar per year, limited to its months, with the year in January and no year label', () => {
    const days = spec('calendar', [{ name: '', points: [
      pt('2025-12-31', 2, { date: '2025-12-31' }), pt('2026-01-02', 1, { date: '2026-01-02' }), pt('2026-03-04', 5, { date: '2026-03-04' }),
    ] }]);
    const built = build(days);
    const { calendar, series } = built.option as unknown as TestOption;
    expect(calendar.map(item => item.range)).toEqual([['2025-12-01', '2025-12-31'], ['2026-01-01', '2026-03-31']]);
    expect(calendar.every(item => !item.yearLabel.show)).toBe(true);
    expect(calendar[0]!.monthLabel.formatter?.({ yyyy: '2025', M: 12, nameMap: 'Dec' })).toBe('Dec');
    expect(calendar[1]!.monthLabel.formatter?.({ yyyy: '2026', M: 1, nameMap: 'Jan' })).toBe('Jan 2026');
    expect(calendar[1]!.monthLabel.formatter?.({ yyyy: '2026', M: 2, nameMap: 'Feb' })).toBe('Feb');
    expect(series.map(item => item.calendarIndex)).toEqual([0, 1]);
    expect(series[1]!.data.map(item => item.value)).toEqual([['2026-01-02', 1], ['2026-03-04', 5]]);
    expect(plotHeight(days)).toBe(2 * 150 + 40);
    expect(built.targets.map(target => [target.series, target.index])).toEqual([[0, 0], [1, 0], [1, 1]]);
  });

  it('names the months and days in Korean', () => {
    const days = spec('calendar', [{ name: '', points: [pt('2026-01-02', 1, { date: '2026-01-02' })] }]);
    const { calendar } = buildOption(days, THEME, { ...motion, ko: true }).option as unknown as TestOption;
    expect(calendar[0]!.monthLabel.nameMap[0]).toBe('1월');
  });
});

describe('colour', () => {
  it('uses the palette when the chart has no scheme, the colour of a series or a point first', () => {
    expect(option(spec('column', [{ name: 'A', points: [pt('x', 1)] }, { name: 'B', points: [pt('x', 1)] }])).color).toEqual(['blue', 'orange']);
    expect(option(spec('column', [{ name: 'A', color: 'red', points: [pt('x', 1)] }])).color).toEqual(['red']);
    const coloured = option(spec('column', [{ name: '', points: [pt('x', 1, { color: 'green' })] }]));
    expect(coloured.series[0].data[0]!.itemStyle?.color).toBe('green');
  });

  it('draws every kind in the colours of its scheme', () => {
    expect(option(one('column', { scheme: 'purple' })).color).toEqual(['purple-5']);
    expect(option(spec('line', [{ name: 'A', points: [pt('x', 1)] }, { name: 'B', points: [pt('x', 1)] }], { scheme: 'red' })).color).toEqual(['red-5', 'red-3']);
    expect(option(one('pie', { scheme: 'orange' })).series[0].data.map(item => item.itemStyle?.color)).toEqual(['orange-5', 'orange-3', 'orange-4']);
    const heat = spec('heatmap', [{ name: 'Row', points: [pt('A', 1)] }], { scheme: 'orange' });
    expect(option(heat).visualMap.inRange.color).toEqual(['orange-1', 'orange-2', 'orange-3', 'orange-4', 'orange-5']);
    // a scheme overrides the colour an option has
    expect(option(spec('column', [{ name: '', points: [pt('x', 1, { color: 'green' })] }], { scheme: 'blue' })).series[0].data[0]!.itemStyle).toBeUndefined();
  });
});

describe('motion', () => {
  it('animates for the duration given, and not at all for 0', () => {
    expect(option(one('column'))).toMatchObject({ animation: true, animationDuration: 600 });
    expect(buildOption(one('column'), THEME, { duration: 0, ko: false }).option).toMatchObject({ animation: false, animationDuration: 0 });
  });

  it('keeps the tooltip and the axis line at the pointer instead of gliding after it', () => {
    for (const kind of ['column', 'bar', 'line', 'area', 'polar', 'radar', 'pie', 'donut'] as const) {
      expect(option(one(kind)).tooltip, kind).toMatchObject({ transitionDuration: 0, axisPointer: { animation: false } });
    }
  });

  it('shows the leading points of a play, and keeps every category on the axis', () => {
    const early = option(one('column'), 2);
    expect(early.series[0].data).toHaveLength(2);
    expect(early.xAxis.data).toEqual(['A', 'B', 'C']);
    expect(build(one('column')).total).toBe(3);
    expect(option(one('column'), 0).series[0].data).toEqual([]);
  });
});

describe('the description and tooltip', () => {
  it('names the kind in the language of the page and lists the first points for a screen reader', () => {
    expect(option(one('line', { title: 'Sales' })).aria.label.description).toBe('Line chart: Sales. A 3, B 5, C 1');
    expect((buildOption(one('line'), THEME, { ...motion, ko: true }).option as unknown as TestOption).aria.label.description).toContain('꺾은선 차트');
  });

  it('does not read a label as markup', () => {
    const tip = option(spec('column', [{ name: 'S', points: [pt('<img src=x onerror=alert(1)>', 2, { text: '2 <b>' })] }])).tooltip;
    const html = tip.formatter({ name: '<img src=x onerror=alert(1)>', seriesName: 'S', marker: '', data: { p: { label: 'x', value: 2, text: '2 <b>' } } });
    expect(html).toContain('&lt;img');
    expect(html).not.toContain('<img');
    expect(html).not.toContain('<b>');
    expect(escapeHtml(`"'&`)).toBe('&quot;&#39;&amp;');
  });

  it('leaves out a series the play has not reached yet', () => {
    const tip = option(one('column')).tooltip;
    expect(tip.formatter([{ name: 'A', seriesName: 'Count', marker: '', data: undefined }])).toBe('');
  });
});

describe('plotHeight', () => {
  it('gives a bar chart a row for each category and a heatmap a row for each group of by', () => {
    const many = spec('bar', [{ name: '', points: Array.from({ length: 20 }, (_, index) => pt(`P${index}`, index)) }]);
    expect(plotHeight(many)).toBe(20 * 32 + 48);
    expect(plotHeight(one('bar'))).toBe(220);
    expect(plotHeight(spec('heatmap', [{ name: 'a', points: [] }, { name: 'b', points: [] }]))).toBe(170);
  });
});
