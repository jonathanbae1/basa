import type { Editor } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { dateKey } from '../../../core/daily';
import { cellValues, computedValues, formatValue, hasComputed, rowsOf, TITLE_PROP, visibleRows } from '../../../core/database';
import type { ChartBlock } from '../../../core/richBlocks';
import { getMirror, subscribeMirror } from '../../../host/mirror';
import { openPage } from '../../../host/router';
import { KIND_NAMES, fromFence, type BoundData, type ChartSpec, type ChartSpecPoint } from '../../charts/spec';
import { openWikiLink } from './bound';
import './chart.css';

type Source = NonNullable<ChartBlock['from']>;

// the day a calendar point stands for: a `YYYY-MM-DD` day, which a date cell may carry a time or an end after
const dayOf = (text: string): string | null => /^(\d{4}-\d{2}-\d{2})(?:$|[T\s/])/.exec(text)?.[1] ?? null;

function tableOf(editor: Editor, id: string) {
  let table: PMNode | undefined;
  editor.state.doc.forEach(node => {
    if (node.type.name === 'table' && node.attrs.blockId === id) table = node;
  });
  return table;
}

function tableData(table: PMNode | undefined, source: Extract<Source, { table: string }>, calendar: boolean): BoundData | null {
  if (!table?.firstChild) return null;
  const headers: string[] = [];
  table.firstChild.forEach(cell => headers.push(cell.textContent.trim()));
  const names = [source.value].flat();
  const x = headers.indexOf(source.label);
  const ys = names.map(name => headers.indexOf(name));
  // every name must be one header of the table
  const unique = (name: string) => headers.indexOf(name) >= 0 && headers.indexOf(name) === headers.lastIndexOf(name);
  if (![source.label, ...names].every(unique)) return null;
  const labels: string[] = [];
  const columns = names.map(name => ({ name, values: [] as number[] }));
  for (let i = 1; i < table.childCount; i++) {
    const row = table.child(i);
    const text = row.maybeChild(x)?.textContent.trim();
    const label = text && calendar ? dayOf(text) : text;
    if (!label) return null;
    const numbers = ys.map(y => row.maybeChild(y)?.textContent.trim());
    if (numbers.some(raw => !raw || !/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(raw) || !Number.isFinite(Number(raw)))) return null;
    labels.push(label);
    numbers.forEach((raw, at) => columns[at]!.values.push(Number(raw)));
  }
  return { labels, columns };
}

function databaseData(source: Extract<Source, { database: string }>, calendar: boolean): BoundData | null {
  const state = getMirror();
  const databaseId = source.database;
  const db = state.pages[databaseId]?.database;
  const view = db?.views.find(v => v.id === source.view);
  const x = db?.properties.find(p => p.id === source.label);
  const names = [source.value].flat();
  const ys = names.map(id => db?.properties.find(p => p.id === id));
  if (!db || !view || (!x && source.label !== TITLE_PROP) || ys.some(y => !y)) return null;
  const today = dateKey(new Date());
  const context = { state, databaseId };
  const rows = visibleRows(rowsOf(state, databaseId), view, db, today, context);
  const computed = hasComputed(db) ? computedValues(context, db, rows, today) : null;
  const cells = cellValues({ ...db, properties: [...new Set([...(x ? [x] : []), ...ys as NonNullable<(typeof ys)[number]>[]])] }, rows, computed);
  const bound: BoundData = { labels: [], columns: ys.map((_, i) => ({ name: names[i]!, values: [] })), rows: [] };
  for (const row of rows) {
    const raw = x ? cells[row.id]?.[x.id] : row.title;
    const values = ys.map(y => cells[row.id]?.[y!.id]);
    if (values.some(value => typeof value !== 'number' || !Number.isFinite(value))) return null;
    let label: string | null;
    if (calendar) {
      // a row that has no day has no place on a calendar
      label = typeof raw === 'string' ? dayOf(raw) : null;
      if (!label) continue;
    } else {
      if (raw == null || (typeof raw === 'object' && 'error' in raw)) return null;
      label = (x ? formatValue(x, raw) : row.title).trim();
      if (!label) return null;
    }
    bound.labels.push(label);
    bound.rows!.push(row.id);
    values.forEach((value, at) => bound.columns[at]!.values.push(value as number));
  }
  return bound;
}

// the kinds whose points a table or a database cannot give: a point there is not a label and a number
const INLINE_ONLY: readonly ChartBlock['type'][] = ['scatter', 'bubble', 'heatmap'];

// the opening of a chart's points: a row's `link`, or else the database row the point stands for
function open(point: ChartSpecPoint) {
  if (point.link) openWikiLink(point.link);
  else if (point.rows?.length) openPage(point.rows[0]!);
}

export function renderChart(target: HTMLElement, block: ChartBlock, editor: Editor, ko: boolean): () => void {
  const source = block.from;
  const calendar = block.type === 'calendar';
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
  function draw(plot: HTMLElement, spec: ChartSpec) {
    const mine = painted;
    // a click opens what a point links to; a chart with nothing to open offers no point to press
    const openable = spec.series.some(item => item.points.some(point => point.link || point.rows?.length));
    import('../../charts/draw').then(({ drawChart }) => {
      if (mine === painted) stopDrawing = drawChart(plot, spec, { ko, onOpen: openable ? open : undefined });
    }).catch((error: unknown) => {
      console.error('Could not load the chart', error);
      plot.textContent = ko ? '차트를 불러오지 못했습니다.' : 'Could not load the chart.';
    });
  }
  function paint(bound: BoundData | null | undefined) {
    stop();
    if (bound === null) return warn(ko ? '차트의 원본과 열 이름, 숫자 값을 확인하세요.' : 'Check the chart source, columns and numeric values.');
    const spec = fromFence(block, bound);
    const names = KIND_NAMES[spec.kind][ko ? 1 : 0];
    const points = spec.series[0]?.points ?? [];
    // a pie or a donut sums its values up
    if ((spec.kind === 'pie' || spec.kind === 'donut') && points.length && (points.some(point => point.value! < 0) || !points.some(point => point.value))) {
      return warn(ko ? `${names}에는 음수가 없어야 하며 합계가 0보다 커야 합니다.` : `Use nonnegative values with a positive total for a ${spec.kind} chart.`);
    }
    delete target.dataset.warning;
    const figure = document.createElement('figure');
    figure.className = 'rich-chart';
    const caption = document.createElement('figcaption');
    caption.textContent = block.title || names;
    figure.append(caption);
    const plot = document.createElement('div');
    if (points.length) figure.append(plot);
    else figure.append(ko ? '원본에 표시할 행을 추가하세요.' : 'Add rows to the source to show this chart.');
    target.replaceChildren(figure);
    if (points.length) draw(plot, spec);
  }
  if (source && INLINE_ONLY.includes(block.type)) {
    warn(ko ? '산점도, 버블 차트, 히트맵은 원본 대신 데이터 행으로 입력하세요.' : 'Give a scatter, bubble or heatmap chart data rows instead of a source.');
    return stop;
  }
  if (source && 'database' in source) {
    const update = () => paint(databaseData(source, calendar));
    update();
    const unsubscribe = subscribeMirror(update);
    return () => { unsubscribe(); stop(); };
  }
  if (source) {
    let current = tableOf(editor, source.table);
    paint(tableData(current, source, calendar));
    const update = () => {
      const next = tableOf(editor, source.table);
      if (next === current) return;
      current = next;
      paint(tableData(next, source, calendar));
    };
    editor.on('update', update);
    return () => { editor.off('update', update); stop(); };
  }
  paint(undefined);
  return stop;
}
