// Every kind, built by `buildOption` and drawn by the real library with its SVG renderer, in light and in dark.
import { init } from 'echarts/core';
import { describe, expect, it } from 'vitest';
import './echarts';
import { buildOption } from './option';
import { SCHEMES } from './schemes';
import { PALETTE, plotHeight, type ChartSpecPoint, type PlotSpec } from './spec';
import { mix, type ChartTheme } from './theme';

function theme(dark: boolean): ChartTheme {
  const background = dark ? 'rgb(25, 25, 25)' : 'rgb(255, 255, 255)';
  const colors = Object.fromEntries(PALETTE.map((name, index) => [name, `rgb(${40 + index * 20}, ${200 - index * 15}, ${90 + index * 12})`]));
  const ramp = (name: string) => [20, 40, 60, 80, 100].map(step => mix(colors[name] ?? colors.blue!, background, step));
  return {
    text: dark ? 'rgb(240, 240, 240)' : 'rgb(29, 29, 31)', muted: 'rgb(140, 140, 145)', border: 'rgb(120, 120, 120)', background, font: '',
    colors, palette: PALETTE.map(name => colors[name]!),
    ramps: Object.fromEntries(SCHEMES.map(name => [name, ramp(name)])) as ChartTheme['ramps'],
  };
}

const pt = (label: string, value: number | null, extra: Partial<ChartSpecPoint> = {}): ChartSpecPoint => ({ key: label, label, value, ...extra });
const labels = ['Jan', 'Feb', 'Mar', 'Apr'];
const values = [12, 23, 18, 31];
const plain = [{ name: 'Count', points: labels.map((label, index) => pt(label, values[index]!)) }];
const grouped = ['One', 'Two'].map((name, group) => ({ name, points: labels.map((label, index) => pt(label, values[index]! * (group + 1))) }));
const days = Array.from({ length: 40 }, (_, index) => {
  const date = new Date(Date.UTC(2026, 0, 1 + index * 5)).toISOString().slice(0, 10);
  return pt(date, (index * 7) % 20, { date });
});

const specs: Array<[string, PlotSpec]> = [
  ['column', { kind: 'column', series: plain }],
  ['bar', { kind: 'bar', series: plain }],
  ['line', { kind: 'line', series: plain }],
  ['area stacked', { kind: 'area', stacked: true, series: grouped }],
  ['column grouped with a scheme', { kind: 'column', scheme: 'green', series: grouped }],
  ['pie', { kind: 'pie', series: plain }],
  ['donut', { kind: 'donut', scheme: 'red', series: plain }],
  ['radar', { kind: 'radar', series: grouped }],
  ['polar', { kind: 'polar', series: plain }],
  ['scatter', { kind: 'scatter', series: [{ name: '', points: values.map((value, index) => pt(`r${index}`, value, { x: index, y: value })) }] }],
  ['bubble', { kind: 'bubble', series: [{ name: '', points: values.map((value, index) => pt(`r${index}`, value, { x: index, y: value, size: value })) }] }],
  ['heatmap', { kind: 'heatmap', series: grouped.map(item => ({ ...item, points: item.points.map((point, index) => (index === 1 ? { ...point, value: null } : point)) })) }],
  ['calendar', { kind: 'calendar', series: [{ name: '', points: days }] }],
];

describe.each([['light', false], ['dark', true]])('in %s', (_name, dark) => {
  it.each(specs)('renders %s', (_kind, input) => {
    const built = buildOption(input, theme(dark), { duration: 0, ko: false });
    const chart = init(null, null, { renderer: 'svg', ssr: true, width: 480, height: plotHeight(input) });
    chart.setOption(built.option);
    const svg = chart.renderToSVGString();
    chart.dispose();
    expect(svg).toContain('<svg');
    expect(svg).toMatch(/<(path|rect|circle)[\s>]/);
  });
});
