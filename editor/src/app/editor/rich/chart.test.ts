// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { TITLE_PROP } from '../../../core/database';
import type { DatabaseDef, ViewDef } from '../../../core/model';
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

it('refuses a donut with a negative value, as before', () => {
  dispose = renderChart(target, { kind: 'chart', type: 'donut', data: [{ label: 'A', value: -1 }, { label: 'B', value: 3 }] }, editor, false);
  expect(target.dataset.warning).toMatch(/donut/);
  expect(charts).toHaveLength(0);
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
