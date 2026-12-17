import type { Editor } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { dateKey } from '../../../core/daily';
import { cellValues, computedValues, formatValue, hasComputed, rowsOf, TITLE_PROP, visibleRows } from '../../../core/database';
import type { ChartBlock, ChartRow } from '../../../core/richBlocks';
import { getMirror, subscribeMirror } from '../../../host/mirror';
import './chart.css';

type Point = Extract<ChartRow, { label: string; value: number }>;
type Source = NonNullable<PlainChart['from']>;

// The charts this renderer draws: one series of labelled numbers in one of the four first types
export type PlainChart = Omit<ChartBlock, 'type' | 'data' | 'from'> & {
  type: 'bar' | 'line' | 'area' | 'donut';
  data?: Point[];
  from?: NonNullable<ChartBlock['from']> & { value: string };
};

export function isPlainChart(block: ChartBlock): block is PlainChart {
  return ['bar', 'line', 'area', 'donut'].includes(block.type) && !block.series && typeof block.from?.value !== 'object';
}

function tableOf(editor: Editor, id: string) {
  let table: PMNode | undefined;
  editor.state.doc.forEach(node => {
    if (node.type.name === 'table' && node.attrs.blockId === id) table = node;
  });
  return table;
}

function tableData(table: PMNode | undefined, source: Source) {
  if (!table?.firstChild) return null;
  const headers: string[] = [];
  table.firstChild.forEach(cell => headers.push(cell.textContent.trim()));
  const x = headers.indexOf(source.label), y = headers.indexOf(source.value);
  if (x < 0 || y < 0 || headers.lastIndexOf(source.label) !== x || headers.lastIndexOf(source.value) !== y) return null;
  const points: Point[] = [];
  for (let i = 1; i < table.childCount; i++) {
    const row = table.child(i);
    const label = row.maybeChild(x)?.textContent.trim();
    const raw = row.maybeChild(y)?.textContent.trim();
    if (!label || !raw || !/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(raw) || !Number.isFinite(Number(raw))) return null;
    points.push({ label, value: Number(raw) });
  }
  return points;
}

function databaseData(source: Extract<Source, { database: string }>) {
  const state = getMirror();
  const databaseId = source.database;
  const db = state.pages[databaseId]?.database;
  const view = db?.views.find(v => v.id === source.view);
  const x = db?.properties.find(p => p.id === source.label);
  const y = db?.properties.find(p => p.id === source.value);
  if (!db || !view || (!x && source.label !== TITLE_PROP) || !y) return null;
  const today = dateKey(new Date());
  const context = { state, databaseId };
  const rows = visibleRows(rowsOf(state, databaseId), view, db, today, context);
  const computed = hasComputed(db) ? computedValues(context, db, rows, today) : null;
  const cells = cellValues({ ...db, properties: x && x !== y ? [x, y] : [y] }, rows, computed);
  const points: Point[] = [];
  for (const row of rows) {
    const value = cells[row.id]?.[y.id];
    const raw = x ? cells[row.id]?.[x.id] : row.title;
    if (typeof value !== 'number' || !Number.isFinite(value) || raw == null || (typeof raw === 'object' && 'error' in raw)) return null;
    const label = x ? formatValue(x, raw) : row.title;
    if (!label.trim()) return null;
    points.push({ label, value });
  }
  return points;
}

export function renderChart(target: HTMLElement, block: PlainChart, editor: Editor, ko: boolean): () => void {
  const source = block.from;
  const donut = block.type === 'donut';
  const names = ko ? { bar: '막대 차트', line: '꺾은선 차트', area: '영역 차트', donut: '도넛 차트' }
    : { bar: 'Bar chart', line: 'Line chart', area: 'Area chart', donut: 'Donut chart' };
  let stopDrawing: (() => void) | undefined;
  // the number of the paint whose chart is wanted: the drawing code is a chunk that loads when the first chart is drawn
  let painted = 0;
  function stop() {
    painted++;
    stopDrawing?.();
    stopDrawing = undefined;
  }
  function warn(message: string) {
    target.dataset.warning = message;
    target.textContent = message;
  }
  function draw(plot: HTMLElement, points: readonly Point[]) {
    const mine = painted;
    // a point opens nothing yet: a table's points have no page to open, and a point that carries a `link` will pass an
    // `onOpen` here
    import('../../charts/draw').then(({ drawFence }) => {
      if (mine === painted) stopDrawing = drawFence(plot, block, points, ko);
    }).catch((error: unknown) => {
      console.error('Could not load the chart', error);
      plot.textContent = ko ? '차트를 불러오지 못했습니다.' : 'Could not load the chart.';
    });
  }
  function paint(points: readonly Point[] | null | undefined) {
    stop();
    if (!points) return warn(ko ? '차트의 원본과 열 이름, 숫자 값을 확인하세요.' : 'Check the chart source, columns and numeric values.');
    let low = 0, high = 0;
    for (const { value } of points) { low = Math.min(low, value); high = Math.max(high, value); }
    if (donut && points.length && (low < 0 || !high)) return warn(ko ? '도넛 차트에는 음수가 없어야 하며 합계가 0보다 커야 합니다.' : 'Use nonnegative values with a positive total for a donut chart.');
    delete target.dataset.warning;
    const figure = document.createElement('figure');
    figure.className = 'rich-chart';
    const caption = document.createElement('figcaption');
    caption.textContent = block.title || names[block.type];
    figure.append(caption);
    const plot = document.createElement('div');
    if (points.length) figure.append(plot);
    else figure.append(ko ? '원본에 표시할 행을 추가하세요.' : 'Add rows to the source to show this chart.');
    target.replaceChildren(figure);
    if (points.length) draw(plot, points);
  }
  if (source && 'database' in source) {
    const update = () => paint(databaseData(source));
    update();
    const unsubscribe = subscribeMirror(update);
    return () => { unsubscribe(); stop(); };
  }
  if (source) {
    let current = tableOf(editor, source.table);
    paint(tableData(current, source));
    const update = () => {
      const next = tableOf(editor, source.table);
      if (next === current) return;
      current = next;
      paint(tableData(next, source));
    };
    editor.on('update', update);
    return () => { editor.off('update', update); stop(); };
  }
  paint(block.data);
  return stop;
}
