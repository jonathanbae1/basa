import { describe, expect, it } from 'vitest';
import type { ChartPoint, ChartSeries } from '../../core/model';
import { durationOf, fromFence, fromSeries } from './spec';

const point = (label: string, value: number | null, extra: Partial<ChartPoint> = {}): ChartPoint =>
  ({ key: label, label, color: 'gray', value, text: String(value), count: 1, rows: [`row-${label}`], ...extra });
const series = (kind: ChartSeries['kind'], points: ChartPoint[], extra: Partial<ChartSeries> = {}): ChartSeries =>
  ({ kind, x: 'x', function: 'countAll', points, ...extra });

describe('fromFence', () => {
  const points = [{ label: 'A', value: 1 }, { label: 'B', value: 2 }];
  it.each([['bar', 'column'], ['line', 'line'], ['area', 'area'], ['donut', 'donut']] as const)('draws a %s fence as a %s', (type, kind) => {
    const spec = fromFence({ kind: 'chart', type, title: 'Sales' }, points);
    expect(spec).toEqual({ kind, title: 'Sales', series: [{ name: 'Sales', points: [{ key: 'A', label: 'A', value: 1 }, { key: 'B', label: 'B', value: 2 }] }] });
  });

  it('has no title, scheme or animation a fence does not name', () => {
    const spec = fromFence({ kind: 'chart', type: 'line' }, points);
    expect(Object.keys(spec).sort()).toEqual(['kind', 'series', 'title']);
    expect(spec.title).toBeUndefined();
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
