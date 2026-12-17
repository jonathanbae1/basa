// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { TITLE_PROP } from '../../../core/database';
import type { DatabaseDef, ViewDef } from '../../../core/model';
import { setHost, type EditorHost } from '../../../host/EditorHost';
import { applyMirror } from '../../../host/mirror';
import { charts, type FakeChart } from '../../charts/testkit';
import { cleanup, mountDatabase } from '../../components/database/testkit';
import { BlockIds, blockSchema } from '../BlockSchema';
import { renderChart } from './chart';

vi.mock('../../charts/echarts', async () => {
  const { fakeEcharts } = await import('../../charts/testkit');
  return fakeEcharts();
});

let editor: Editor;
let target: HTMLElement;
let dispose: (() => void) | undefined;
beforeEach(() => {
  charts.length = 0;
  editor = new Editor({ extensions: [StarterKit, Table, TableRow, TableHeader, TableCell, BlockIds, ...blockSchema] });
  target = document.createElement('div');
});
afterEach(async () => {
  dispose?.();
  dispose = undefined;
  editor.destroy();
  await cleanup();
});

const setTable = (rows: string[][]) => editor.commands.setContent({ type: 'doc', content: [{
  type: 'table', attrs: { blockId: 'cafebabe' }, content: rows.map((cells, i) => ({
    type: 'tableRow', content: cells.map(text => ({ type: i ? 'tableCell' : 'tableHeader', content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] })),
  })),
}] });

// the chart drawn after `count` charts were: the library arrives in a chunk of its own
const drawn = async (count: number): Promise<FakeChart> => {
  await vi.waitFor(() => expect(charts).toHaveLength(count));
  return charts[count - 1]!;
};
const series = (chart: FakeChart) => chart.last().series[0];
const values = (chart: FakeChart) => series(chart).data.map((item: { value: number }) => item.value);

it.each([['bar', 'column'], ['line', 'line'], ['area', 'line'], ['donut', 'pie']] as const)('draws the %s series as a %s series and describes it without interpreting markup', async (type, drawnAs) => {
  dispose = renderChart(target, { kind: 'chart', type, data: [{ label: '<img>', value: 2 }, { label: '서울', value: 5 }] }, editor, true);
  const chart = await drawn(1);
  expect(series(chart).type).toBe(drawnAs === 'column' ? 'bar' : drawnAs);
  expect(values(chart)).toEqual([2, 5]);
  expect(chart.last().aria.label.description).toContain('차트');
  expect(chart.last().aria.label.description).toContain('<img> 2, 서울 5');
  expect(target.querySelector('img')).toBeNull();
  expect(target.querySelector('figcaption')?.textContent).toMatch(/차트$/);
  if (type === 'donut') expect(series(chart).radius).toHaveLength(2);
  if (type === 'area') expect(series(chart).areaStyle).toBeDefined();
});

it('shows the title of the block as its caption and offers no point to open', async () => {
  dispose = renderChart(target, { kind: 'chart', type: 'bar', title: 'Sales', data: [{ label: 'A', value: 1 }] }, editor, false);
  const chart = await drawn(1);
  expect(target.querySelector('figcaption')?.textContent).toBe('Sales');
  expect(chart.handlers.has('click')).toBe(false);
  expect(target.querySelector('.chart-points')).toBeNull();
});

it('says so when the source has no rows', () => {
  dispose = renderChart(target, { kind: 'chart', type: 'bar', data: [] }, editor, false);
  expect(target.querySelector('figure')?.textContent).toContain('Add rows to the source');
  expect(charts).toHaveLength(0);
});

it('follows the marked table instead of cached inline data, recovers and unsubscribes', async () => {
  dispose = renderChart(target, { kind: 'chart', type: 'bar', from: { table: 'cafebabe', label: 'Name', value: 'N' }, data: [{ label: 'Old', value: 42 }] }, editor, false);
  expect(target.dataset.warning).toBeTruthy();
  expect(target.textContent).not.toContain('Old');
  const replace = (n: string) => editor.commands.setContent({ type: 'doc', content: [{
    type: 'table', attrs: { blockId: 'cafebabe' }, content: [['Name', 'N'], ['A', '-2'], ['B', n]].map((cells, i) => ({
      type: 'tableRow', content: cells.map(text => ({ type: i ? 'tableCell' : 'tableHeader', content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] })),
    })),
  }] });
  replace('4');
  expect(target.dataset.warning).toBeUndefined();
  const first = await drawn(1);
  expect(values(first)).toEqual([-2, 4]);
  expect(first.last().xAxis.data).toEqual(['A', 'B']);
  replace('unknown');
  expect(target.textContent).toBe(target.dataset.warning);
  expect(first.disposed).toBe(true);
  replace('8');
  const second = await drawn(2);
  expect(values(second)).toEqual([-2, 8]);
  dispose();
  dispose = undefined;
  expect(second.disposed).toBe(true);
  replace('9');
  expect(charts).toHaveLength(2);
});

it.each(['donut', 'pie'] as const)('refuses a %s with a negative value or a total of 0', (type) => {
  const from = { table: 'cafebabe', label: 'Name', value: 'N' };
  setTable([['Name', 'N'], ['A', '-1'], ['B', '3']]);
  dispose = renderChart(target, { kind: 'chart', type, from }, editor, false);
  expect(target.dataset.warning).toContain(type);
  setTable([['Name', 'N'], ['A', '0'], ['B', '0']]);
  expect(target.dataset.warning).toContain(type);
  expect(charts).toHaveLength(0);
});

it('draws a table with two value columns as two series named by the headers or by `series`', async () => {
  setTable([['Name', 'A', 'B'], ['x', '1', '2'], ['y', '3', '4']]);
  dispose = renderChart(target, { kind: 'chart', type: 'column', stacked: true, unit: 'h', from: { table: 'cafebabe', label: 'Name', value: ['A', 'B'] } }, editor, false);
  const chart = await drawn(1);
  expect(chart.last().series.map((item: { name: string; data: { value: number }[] }) => [item.name, item.data.map(point => point.value)])).toEqual([['A', [1, 3]], ['B', [2, 4]]]);
  expect(chart.last().series.every((item: { stack?: string }) => item.stack)).toBe(true);
  expect(chart.last().legend).toBeDefined();
  dispose();
  dispose = renderChart(target, { kind: 'chart', type: 'column', series: ['2025', '2026'], from: { table: 'cafebabe', label: 'Name', value: ['A', 'B'] } }, editor, false);
  const named = await drawn(2);
  expect(named.last().series.map((item: { name: string }) => item.name)).toEqual(['2025', '2026']);
});

it('warns when one of several value columns is not in the table', () => {
  setTable([['Name', 'A'], ['x', '1']]);
  dispose = renderChart(target, { kind: 'chart', type: 'column', from: { table: 'cafebabe', label: 'Name', value: ['A', 'B'] } }, editor, false);
  expect(target.dataset.warning).toBeTruthy();
});

it('draws the days of a table on a calendar and warns for a day that is not one', async () => {
  setTable([['Day', 'N'], ['2026-12-14', '3'], ['2026-12-15', '1']]);
  dispose = renderChart(target, { kind: 'chart', type: 'calendar', scheme: 'green', from: { table: 'cafebabe', label: 'Day', value: 'N' } }, editor, false);
  const chart = await drawn(1);
  expect(chart.last().series[0].data.map((item: { value: unknown[] }) => item.value)).toEqual([['2026-12-14', 3], ['2026-12-15', 1]]);
  setTable([['Day', 'N'], ['Monday', '3']]);
  expect(target.dataset.warning).toBeTruthy();
});

it.each(['scatter', 'bubble', 'heatmap'] as const)('asks a %s chart for data rows instead of a source', (type) => {
  dispose = renderChart(target, { kind: 'chart', type, from: { table: 'cafebabe', label: 'Name', value: 'N' } }, editor, false);
  expect(target.dataset.warning).toMatch(/scatter, bubble or heatmap/);
  expect(charts).toHaveLength(0);
});

it('opens the page a row names when its word is clicked and nothing for a name that is no page', async () => {
  const open = vi.fn();
  mountDatabase({ properties: [], views: [] }, [], [{ id: 'g', path: 'Garden.md', title: 'Garden', icon: null, parent: null, kind: 'page' }]);
  setHost({ openPage: open } as unknown as EditorHost);
  dispose = renderChart(target, { kind: 'chart', type: 'cloud', data: [
    { label: 'Garden', value: 3, link: '[[Garden#Soil]]' }, { label: 'Missing', value: 2, link: '[[Nowhere]]' }, { label: 'Plain', value: 1 },
  ] }, editor, false);
  await vi.waitFor(() => expect(target.querySelector('.chart-word')).not.toBeNull());
  const words = [...target.querySelectorAll<HTMLElement>('.chart-word')];
  expect(words.map(word => word.tagName)).toEqual(['BUTTON', 'BUTTON', 'SPAN']);
  words[0]!.click();
  expect(open).toHaveBeenCalledWith('g', null, 'Soil');
  words[1]!.click();
  expect(open).toHaveBeenCalledTimes(1);
});

it('opens the link of a plotted point and the row of a database point', async () => {
  const open = vi.fn();
  const database: DatabaseDef = {
    properties: [{ id: 'n', name: 'Count', type: 'number', options: [] }],
    views: [{ id: 'v', type: 'table', name: 'All', groupBy: null, dateProp: null, hidden: [], filters: [], sorts: [] } as ViewDef],
  };
  mountDatabase(database, [{ id: 'a', properties: { n: 1 } }], [{ id: 'g', path: 'Garden.md', title: 'Garden', icon: null, parent: null, kind: 'page' }]);
  setHost({ openPage: open } as unknown as EditorHost);
  dispose = renderChart(target, { kind: 'chart', type: 'line', data: [{ label: 'A', value: 1, link: '[[Garden]]' }, { label: 'B', value: 2 }] }, editor, false);
  const inline = await drawn(1);
  const point = inline.last().series[0].data[0];
  inline.click({ data: point });
  expect(open).toHaveBeenLastCalledWith('g', null, null);
  inline.click({ data: inline.last().series[0].data[1] });
  expect(open).toHaveBeenCalledTimes(1);
  dispose();
  dispose = renderChart(target, { kind: 'chart', type: 'bar', from: { database: 'db', view: 'v', label: TITLE_PROP, value: 'n' } }, editor, false);
  const bound = await drawn(2);
  bound.click({ data: bound.last().series[0].data[0] });
  expect(open).toHaveBeenLastCalledWith('a', null, null);
});

it('uses the saved view filters and order and responds to mirror changes until disposal', async () => {
  const database: DatabaseDef = {
    properties: [{ id: 'n', name: 'Count', type: 'number', options: [] }],
    views: [{ id: 'v', type: 'table', name: 'Saved', groupBy: null, dateProp: null, hidden: [],
      filters: [{ id: 'f', prop: 'n', op: 'notEmpty', value: null }], sorts: [{ prop: 'n', dir: 'desc' }] } as ViewDef],
  };
  mountDatabase(database, [{ id: 'a', properties: { n: 1 } }, { id: 'b', properties: { n: 7 } }, { id: 'c', properties: {} }]);
  dispose = renderChart(target, { kind: 'chart', type: 'line', from: { database: 'db', view: 'v', label: TITLE_PROP, value: 'n' } }, editor, false);
  const first = await drawn(1);
  expect(first.last().xAxis.data).toEqual(['b', 'a']);
  expect(values(first)).toEqual([7, 1]);
  applyMirror([]);
  expect(target.dataset.warning).toBeTruthy();
  expect(first.disposed).toBe(true);
  mountDatabase(database, [{ id: 'd', properties: { n: 3 } }]);
  expect(target.dataset.warning).toBeUndefined();
  const second = await drawn(2);
  expect(values(second)).toEqual([3]);
  dispose();
  dispose = undefined;
  applyMirror([]);
  expect(second.disposed).toBe(true);
  expect(charts).toHaveLength(2);
});
