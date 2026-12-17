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

function svg(tag: string, attrs: Record<string, string | number>) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
  return node;
}

const colors = ['blue', 'orange', 'green', 'purple', 'pink', 'brown', 'yellow', 'red', 'gray'];
function color(index: number) {
  return `var(--c-${colors[index % colors.length]}-text)`;
}

function draw(plot: SVGElement, type: PlainChart['type'], points: readonly Point[], low: number, high: number) {
  if (type === 'donut') {
    const total = points.reduce((sum, p) => sum + p.value / high, 0);
    let offset = 0;
    points.forEach(({ value }, i) => {
      const length = 100 * (value / high) / total;
      if (length) plot.append(svg('circle', { cx: 80, cy: 80, r: 64, pathLength: 100, fill: 'none', stroke: color(i),
        'stroke-width': 24, 'stroke-dasharray': `${length} 100`, 'stroke-dashoffset': -offset, transform: 'rotate(-90 80 80)' }));
      offset += length;
    });
    return;
  }
  const scale = Math.max(high, -low) || 1;
  const y = (value: number) => 152 - 144 * (value / scale - low / scale) / ((high / scale - low / scale) || 1);
  const zero = y(0);
  const step = 400 / points.length;
  plot.append(svg('path', { d: `M0 ${zero}H400`, stroke: 'var(--text-3)', 'vector-effect': 'non-scaling-stroke' }));
  if (type === 'bar') {
    const width = Math.min(84, step * 0.68);
    points.forEach(({ value }, i) => {
      const top = y(value);
      plot.append(svg('rect', { x: step * (i + 0.5) - width / 2, y: Math.min(top, zero), width, height: Math.abs(top - zero), rx: 2 }));
    });
    return;
  }
  const x = (i: number) => points.length === 1 ? 200 : 6 + 388 * i / (points.length - 1);
  const line = 'M' + points.map(({ value }, i) => `${x(i)} ${y(value)}`).join('L');
  if (type === 'area') plot.append(svg('path', { d: `${line}V${zero}H${x(0)}Z`, opacity: 0.16 }));
  plot.append(svg('path', { d: line, fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linejoin': 'round', 'vector-effect': 'non-scaling-stroke' }));
  if (points.length <= 32) points.forEach(({ value }, i) => plot.append(svg('circle', { cx: x(i), cy: y(value), r: 3 })));
}

export function renderChart(target: HTMLElement, block: PlainChart, editor: Editor, ko: boolean): () => void {
  const source = block.from;
  const donut = block.type === 'donut';
  const names = ko ? { bar: '막대 차트', line: '꺾은선 차트', area: '영역 차트', donut: '도넛 차트' }
    : { bar: 'Bar chart', line: 'Line chart', area: 'Area chart', donut: 'Donut chart' };
  function warn(message: string) {
    target.dataset.warning = message;
    target.textContent = message;
  }
  function paint(points: readonly Point[] | null | undefined) {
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
    if (!points.length) {
      figure.append(ko ? '원본에 표시할 행을 추가하세요.' : 'Add rows to the source to show this chart.');
    } else {
      const plot = svg('svg', { role: 'img', 'aria-label': names[block.type], viewBox: donut ? '0 0 160 160' : '0 0 400 160', preserveAspectRatio: donut ? 'xMidYMid meet' : 'none' });
      draw(plot, block.type, points, low, high);
      const legend = document.createElement('dl');
      points.forEach(({ label, value }, i) => {
        const item = document.createElement('div');
        const term = document.createElement('dt');
        term.textContent = label;
        if (donut) term.style.setProperty('--slice', color(i));
        const number = document.createElement('dd');
        number.textContent = String(value);
        item.append(term, number);
        legend.append(item);
      });
      figure.append(plot, legend);
    }
    target.replaceChildren(figure);
  }
  if (source && 'database' in source) {
    const update = () => paint(databaseData(source));
    update();
    return subscribeMirror(update);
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
    return () => { editor.off('update', update); };
  }
  paint(block.data);
  return () => {};
}
