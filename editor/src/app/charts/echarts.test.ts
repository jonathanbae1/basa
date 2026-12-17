import type { EChartsOption } from 'echarts';
import { init } from 'echarts/core';
import { describe, expect, it } from 'vitest';
import './echarts';

function render(option: EChartsOption): string {
  const chart = init(null, null, { renderer: 'svg', ssr: true, width: 400, height: 240 });
  chart.setOption(option);
  const svg = chart.renderToSVGString();
  chart.dispose();
  return svg;
}

const categories = ['Jan', 'Feb', 'Mar', 'Apr'];
const values = [12, 23, 18, 31];
const calendarDays = Array.from({ length: 60 }, (_, index) => {
  const date = new Date(Date.UTC(2026, 0, 1 + index));
  return [date.toISOString().slice(0, 10), (index * 7) % 20];
});

const kinds: Array<[string, EChartsOption]> = [
  ['bar', { xAxis: { type: 'category', data: categories }, yAxis: { type: 'value' }, series: [{ type: 'bar', data: values }] }],
  ['column', { yAxis: { type: 'category', data: categories }, xAxis: { type: 'value' }, series: [{ type: 'bar', data: values }] }],
  ['line', { xAxis: { type: 'category', data: categories }, yAxis: { type: 'value' }, series: [{ type: 'line', data: values }] }],
  ['area', { xAxis: { type: 'category', data: categories }, yAxis: { type: 'value' }, series: [{ type: 'line', areaStyle: {}, data: values }] }],
  ['pie', { series: [{ type: 'pie', data: categories.map((name, index) => ({ name, value: values[index] })) }] }],
  ['donut', { series: [{ type: 'pie', radius: ['40%', '70%'], data: categories.map((name, index) => ({ name, value: values[index] })) }] }],
  ['radar', { radar: { indicator: categories.map((name) => ({ name, max: 40 })) }, series: [{ type: 'radar', data: [{ value: values }] }] }],
  ['polar bar', { polar: {}, angleAxis: { type: 'category', data: categories }, radiusAxis: {}, series: [{ type: 'bar', coordinateSystem: 'polar', data: values }] }],
  ['scatter', { xAxis: { type: 'value' }, yAxis: { type: 'value' }, series: [{ type: 'scatter', data: values.map((value, index) => [index, value]) }] }],
  ['bubble', { xAxis: { type: 'value' }, yAxis: { type: 'value' }, series: [{ type: 'scatter', data: values.map((value, index) => ({ value: [index, value], symbolSize: value })) }] }],
  ['heatmap', {
    xAxis: { type: 'category', data: categories },
    yAxis: { type: 'category', data: ['A', 'B'] },
    visualMap: { min: 0, max: 20, show: false },
    series: [{ type: 'heatmap', data: [[0, 0, 5], [1, 0, 10], [2, 1, 15], [3, 1, 20]] }],
  }],
  ['calendar heatmap', {
    visualMap: { min: 0, max: 20, show: false },
    calendar: { range: '2026' },
    series: [{ type: 'heatmap', coordinateSystem: 'calendar', data: calendarDays }],
  }],
];

describe('chart kinds', () => {
  it.each(kinds)('renders %s with the SVG renderer', (_kind, option) => {
    const svg = render(option);
    expect(svg).toContain('<svg');
    expect(svg).toMatch(/<(path|rect)[\s>]/);
  });
});
