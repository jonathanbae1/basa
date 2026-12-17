import { describe, expect, it } from 'vitest';
import type { ChartPoint, ChartSeries } from '../../core/model';
import type { ChartBlock } from '../../core/richBlocks';
import {
  CALENDAR_CELL_SIZE, CALENDAR_LEFT, CALENDAR_RIGHT, calendarRanges, durationOf, fromFence, fromSeries, plotWidth,
  type BoundData, type ChartSpecPoint,
} from './spec';

const point = (label: string, value: number | null, extra: Partial<ChartPoint> = {}): ChartPoint =>
  ({ key: label, label, color: 'gray', value, text: String(value), count: 1, rows: [`row-${label}`], ...extra });
const series = (kind: ChartSeries['kind'], points: ChartPoint[], extra: Partial<ChartSeries> = {}): ChartSeries =>
  ({ kind, x: 'x', function: 'countAll', points, ...extra });

describe('fromFence', () => {
  const block = (extra: Partial<ChartBlock> & Pick<ChartBlock, 'type'>): ChartBlock => ({ kind: 'chart', ...extra });
  const rows = [{ label: 'A', value: 1, link: '[[Page]]' }, { label: 'B', value: 2 }];

  it.each([
    ['bar', 'column'], ['column', 'column'], ['line', 'line'], ['area', 'area'], ['pie', 'pie'], ['donut', 'donut'],
    ['radar', 'radar'], ['polar', 'polar'], ['cloud', 'cloud'],
  ] as const)('draws the %s fence as a %s with one series of its rows and their links', (type, kind) => {
    expect(fromFence(block({ type, title: 'Sales', data: rows }))).toEqual({
      kind, title: 'Sales',
      series: [{ name: 'Sales', points: [{ key: 'A', label: 'A', value: 1, link: '[[Page]]' }, { key: 'B', label: 'B', value: 2 }] }],
    });
  });

  it('has no title, scheme or animation a fence does not name', () => {
    const spec = fromFence(block({ type: 'line', data: rows }));
    expect(Object.keys(spec).sort()).toEqual(['kind', 'series', 'title']);
    expect(spec.title).toBeUndefined();
  });

  it('carries stacked, unit, scheme and animate', () => {
    const spec = fromFence(block({ type: 'area', stacked: true, unit: 'h', scheme: 'purple', animate: { duration: 0, play: true }, data: rows }));
    expect(spec).toMatchObject({ stacked: true, unit: 'h', scheme: 'purple', animate: { duration: 0, play: true } });
  });

  it('splits rows with values into one series for each name', () => {
    const spec = fromFence(block({ type: 'column', series: ['2025', '2026'], data: [{ label: 'A', values: [1, 2], link: '[[Page]]' }, { label: 'B', values: [3, 4] }] }));
    expect(spec.series.map(item => item.name)).toEqual(['2025', '2026']);
    expect(spec.series[1]!.points).toEqual([{ key: 'A', label: 'A', value: 2, link: '[[Page]]' }, { key: 'B', label: 'B', value: 4 }]);
  });

  it('gives a scatter point its numbers, its label and its link, and a bubble its size', () => {
    const scatter = fromFence(block({ type: 'scatter', data: [{ x: 1, y: 2, label: 'One', link: '[[Page]]' }, { x: 3, y: 4 }] }));
    expect(scatter.series[0]!.points).toEqual([
      { key: 'One', label: 'One', value: 2, x: 1, y: 2, link: '[[Page]]' }, { key: null, label: '3, 4', value: 4, x: 3, y: 4 },
    ]);
    expect(fromFence(block({ type: 'bubble', data: [{ x: 1, y: 2, size: 5 }] })).series[0]!.points[0]).toMatchObject({ x: 1, y: 2, size: 5 });
  });

  it('makes the rows of a heatmap its series, in the order of their columns, with a hole where a cell is missing', () => {
    const spec = fromFence(block({ type: 'heatmap', data: [{ x: 'Mon', y: 'AM', value: 1 }, { x: 'Tue', y: 'AM', value: 2 }, { x: 'Tue', y: 'PM', value: 3 }] }));
    expect(spec.series.map(item => item.name)).toEqual(['AM', 'PM']);
    expect(spec.series.map(item => item.points.map(point => [point.label, point.value]))).toEqual([
      [['Mon', 1], ['Tue', 2]], [['Mon', null], ['Tue', 3]],
    ]);
  });

  it('dates a calendar point', () => {
    const spec = fromFence(block({ type: 'calendar', data: [{ date: '2026-12-14', value: 3 }] }));
    expect(spec.series[0]!.points).toEqual([{ key: '2026-12-14', label: '2026-12-14', value: 3, date: '2026-12-14' }]);
  });

  describe('from a source', () => {
    const bound: BoundData = { labels: ['A', 'B'], columns: [{ name: 'X', values: [1, 2] }, { name: 'Y', values: [3, 4] }] };

    it('builds a series for each value column, named by the block or else by the column', () => {
      expect(fromFence(block({ type: 'bar', title: 'T' }), bound).series.map(item => [item.name, item.points.map(point => point.value)])).toEqual([['X', [1, 2]], ['Y', [3, 4]]]);
      expect(fromFence(block({ type: 'bar', series: ['2025', '2026'] }), bound).series.map(item => item.name)).toEqual(['2025', '2026']);
    });

    it('names the one series of a single column after the title, and gives a database point its row', () => {
      const spec = fromFence(block({ type: 'line', title: 'T' }), { labels: ['A'], columns: [{ name: 'X', values: [1] }], rows: ['row-a'] });
      expect(spec.series).toEqual([{ name: 'T', points: [{ key: 'A', label: 'A', value: 1, rows: ['row-a'] }] }]);
    });

    it('dates the points of a calendar', () => {
      const spec = fromFence(block({ type: 'calendar' }), { labels: ['2026-12-14'], columns: [{ name: 'X', values: [1] }] });
      expect(spec.series[0]!.points[0]).toMatchObject({ date: '2026-12-14', value: 1 });
    });
  });
});

describe('fromSeries', () => {
  it('keeps the value, the text and the rows of a single series, and the colour when the options have one', () => {
    const spec = fromSeries(series('column', [point('Open', 2, { color: 'blue', text: '$2' }), point('None', 0)]), 'Tasks');
    expect(spec.title).toBe('Tasks');
    expect(spec.series).toHaveLength(1);
    expect(spec.series[0]!.points[0]).toEqual({ key: 'Open', label: 'Open', value: 2, text: '$2', rows: ['row-Open'], color: 'blue' });
    // once one point has a colour every point has one
    expect(spec.series[0]!.points[1]!.color).toBe('gray');
    expect(fromSeries(series('column', [point('A', 1)])).series[0]!.points[0]).not.toHaveProperty('color');
  });

  it('reads a value that is not a number as 0', () => {
    expect(fromSeries(series('line', [point('A', null)])).series[0]!.points[0]!.value).toBe(0);
  });

  it('splits into a series per group, named by the group and in the order of the points', () => {
    const spec = fromSeries(series('area', [point('Jan', 3), point('Feb', 4)], {
      stacked: true, scheme: 'blue', animate: { duration: 0, play: true },
      series: [
        { key: 'a', label: 'Amber', color: 'orange', points: [point('Jan', 1), point('Feb', 1)] },
        { key: 'b', label: 'Blue', color: 'gray', points: [point('Jan', 2), point('Feb', 3)] },
      ],
    }));
    expect(spec.series.map(item => [item.name, item.color])).toEqual([['Amber', 'orange'], ['Blue', undefined]]);
    expect(spec.series[1]!.points.map(item => item.label)).toEqual(['Jan', 'Feb']);
    expect(spec).toMatchObject({ stacked: true, scheme: 'blue', animate: { duration: 0, play: true } });
  });

  it('gives a scatter or bubble point its numbers', () => {
    const spec = fromSeries(series('bubble', [point('r1', 10, { x: 1, y: 10, size: 5 })]));
    expect(spec.series[0]!.points[0]).toMatchObject({ x: 1, y: 10, size: 5, value: 10 });
    expect(fromSeries(series('scatter', [point('r1', 10, { x: 1, y: 10 })])).series[0]!.points[0]!.size).toBeUndefined();
  });

  it('leaves a heatmap cell without rows empty', () => {
    const cell = (label: string, count: number) => point(label, 0, { count });
    const spec = fromSeries(series('heatmap', [], { series: [{ key: 'r', label: 'Row', color: 'gray', points: [cell('A', 0), cell('B', 2)] }] }));
    expect(spec.series[0]!.points.map(item => item.value)).toEqual([null, 0]);
  });

  it('dates a calendar point by its key and drops the rows with no date', () => {
    const spec = fromSeries(series('calendar', [point('No date', 1, { key: null }), point('2026-03-04', 2, { key: '2026-03-04' })]));
    expect(spec.series[0]!.points).toHaveLength(1);
    expect(spec.series[0]!.points[0]).toMatchObject({ date: '2026-03-04', value: 2 });
  });
});

describe('calendarRanges', () => {
  const day = (date: string): ChartSpecPoint => ({ key: date, label: date, value: 1, date });

  it('draws October through December for five days in December', () => {
    const days = ['2026-12-01', '2026-12-05', '2026-12-10', '2026-12-17', '2026-12-24'].map(day);
    expect(calendarRanges(days)).toEqual([{ year: '2026', from: '2026-10-01', to: '2026-12-31', weeks: 14 }]);
  });

  it('gives one range per year, limited to that year’s months', () => {
    const days = [day('2025-12-31'), day('2026-01-02'), day('2026-03-04')];
    expect(calendarRanges(days).map(({ year, from, to }) => ({ year, from, to }))).toEqual([
      { year: '2025', from: '2025-12-01', to: '2025-12-31' },
      { year: '2026', from: '2026-01-01', to: '2026-03-31' },
    ]);
  });

  it('extends back across a year boundary to show three months', () => {
    expect(calendarRanges([day('2026-01-15')]).map(({ year, from, to }) => ({ year, from, to }))).toEqual([
      { year: '2025', from: '2025-11-01', to: '2025-12-31' },
      { year: '2026', from: '2026-01-01', to: '2026-01-31' },
    ]);
  });
});

describe('plotWidth', () => {
  const day = (date: string): ChartSpecPoint => ({ key: date, label: date, value: 1, date });
  const labelMargin = CALENDAR_LEFT + CALENDAR_RIGHT;

  it('sizes a calendar for its square cells and leaves the other kinds to their block', () => {
    const days = ['2026-12-01', '2026-12-05', '2026-12-10'].map(day);
    const threeMonths = plotWidth({ kind: 'calendar', series: [{ name: '', points: days }] });
    expect(threeMonths).toBe(14 * CALENDAR_CELL_SIZE + labelMargin);
    const fullYear = plotWidth({ kind: 'calendar', series: [{ name: '', points: [day('2026-01-01'), day('2026-12-31')] }] });
    expect(fullYear).toBeGreaterThan(threeMonths!);
    expect(plotWidth({ kind: 'column', series: [{ name: '', points: [] }] })).toBeUndefined();
  });
});

describe('durationOf', () => {
  it('is 600 milliseconds unless the chart says, and at most 5000', () => {
    expect(durationOf(undefined, false)).toBe(600);
    expect(durationOf({ duration: 1200 }, false)).toBe(1200);
    expect(durationOf({ duration: 0 }, false)).toBe(0);
    expect(durationOf({ duration: 9000 }, false)).toBe(5000);
  });

  it('is 0 under reduced motion, whatever the chart says', () => {
    expect(durationOf({ duration: 1200 }, true)).toBe(0);
    expect(durationOf(undefined, true)).toBe(0);
  });
});
