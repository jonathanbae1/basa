// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { TITLE_PROP } from '../../../core/database';
import type { DatabaseDef, ViewDef } from '../../../core/model';
import { applyMirror } from '../../../host/mirror';
import { cleanup, mountDatabase } from '../../components/database/testkit';
import { BlockIds, blockSchema } from '../BlockSchema';
import { renderChart } from './chart';

let editor: Editor;
let target: HTMLElement;
let dispose: (() => void) | undefined;
beforeEach(() => {
  editor = new Editor({ extensions: [StarterKit, Table, TableRow, TableHeader, TableCell, BlockIds, ...blockSchema] });
  target = document.createElement('div');
});
afterEach(async () => {
  dispose?.();
  dispose = undefined;
  editor.destroy();
  await cleanup();
});

it.each(['bar', 'line', 'area', 'donut'] as const)('exposes the %s series as readable text without interpreting markup', type => {
  dispose = renderChart(target, { kind: 'chart', type, data: [{ label: '<img>', value: 2 }, { label: '서울', value: 5 }] }, editor, true);
  expect(target.querySelector('svg[role="img"]')?.getAttribute('aria-label')).toContain('차트');
  expect(target.querySelector('img')).toBeNull();
  expect(target.querySelector('dl')?.textContent).toBe('<img>2서울5');
  if (type === 'donut') expect(Number(target.querySelector('circle')?.getAttribute('stroke-dasharray')?.split(' ')[0])).toBeCloseTo(200 / 7);
});

it('follows the marked table instead of cached inline data, recovers and unsubscribes', () => {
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
  expect(target.querySelector('dl')?.textContent).toBe('A-2B4');
  expect([...target.querySelectorAll('rect')].map(bar => Number(bar.getAttribute('height')))).toEqual([48, 96]);
  replace('unknown');
  expect(target.textContent).toBe(target.dataset.warning);
  replace('8');
  dispose();
  dispose = undefined;
  replace('9');
  expect(target.querySelector('dl')?.textContent).toBe('A-2B8');
});

it('uses the saved view filters and order and responds to mirror changes until disposal', () => {
  const database: DatabaseDef = {
    properties: [{ id: 'n', name: 'Count', type: 'number', options: [] }],
    views: [{ id: 'v', type: 'table', name: 'Saved', groupBy: null, dateProp: null, hidden: [],
      filters: [{ id: 'f', prop: 'n', op: 'notEmpty', value: null }], sorts: [{ prop: 'n', dir: 'desc' }] } as ViewDef],
  };
  mountDatabase(database, [{ id: 'a', properties: { n: 1 } }, { id: 'b', properties: { n: 7 } }, { id: 'c', properties: {} }]);
  dispose = renderChart(target, { kind: 'chart', type: 'line', from: { database: 'db', view: 'v', label: TITLE_PROP, value: 'n' } }, editor, false);
  expect(target.querySelector('dl')?.textContent).toBe('b7a1');
  applyMirror([]);
  expect(target.dataset.warning).toBeTruthy();
  mountDatabase(database, [{ id: 'd', properties: { n: 3 } }]);
  expect(target.dataset.warning).toBeUndefined();
  dispose();
  dispose = undefined;
  applyMirror([]);
  expect(target.querySelector('dl')?.textContent).toBe('d3');
});
