import { useMemo, useState, type ReactNode } from 'react';
import { chartSeries } from '../../../core/database';
import type { ChartPoint, ChartSeries, DatabaseDef, PageId, PageMeta, ViewDef } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { Popover } from '../Popover';
import { NewRowButton } from './NewRowButton';
import { chipColor } from './PropertyValue';
import './chart.css';

export const numberOf = (point: ChartPoint): number => typeof point.value === 'number' ? point.value : 0;
export const hasData = (series: ChartSeries): boolean => series.points.length > 0;

export function domainOf(values: readonly number[]): [number, number] {
  let min = 0;
  let max = 0;
  for (const value of values) { if (value < min) min = value; if (value > max) max = value; }
  return [min, min === max ? 1 : max];
}

const TURN = 2 * Math.PI;

export function slicePath(cx: number, cy: number, outer: number, inner: number, from: number, to: number): string {
  const point = (r: number, a: number) => `${(cx + r * Math.sin(a)).toFixed(2)} ${(cy - r * Math.cos(a)).toFixed(2)}`;
  const start = point(outer, from);
  const inside = point(inner, from);
  if (to - from >= TURN - 1e-9) {
    const outerMid = point(outer, from + Math.PI);
    const innerMid = point(inner, from + Math.PI);
    return `M ${start} A ${outer} ${outer} 0 0 1 ${outerMid} A ${outer} ${outer} 0 0 1 ${start} Z M ${inside} A ${inner} ${inner} 0 0 0 ${innerMid} A ${inner} ${inner} 0 0 0 ${inside} Z`;
  }
  const large = to - from > Math.PI ? 1 : 0;
  return `M ${start} A ${outer} ${outer} 0 ${large} 1 ${point(outer, to)} L ${point(inner, to)} A ${inner} ${inner} 0 ${large} 0 ${inside} Z`;
}

export interface ChartGraphicProps { series: ChartSeries; name: string; onPoint(point: ChartPoint, anchor: DOMRect): void }

export function ChartGraphic({ series, name, onPoint }: ChartGraphicProps) {
  const { kind, points } = series;
  const label = t('database.chartAria', { name });
  const mark = (point: ChartPoint, content: ReactNode) => <g key={point.key ?? ''} className={`db-chart-point color-${chipColor(point.color)}`} role="button" tabIndex={0} data-point-key={point.key ?? ''}
    aria-label={t('database.chartPoint', { label: point.label, value: point.text })}
    onClick={(e) => onPoint(point, e.currentTarget.getBoundingClientRect())}
    onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onPoint(point, e.currentTarget.getBoundingClientRect()); } }}>
    {content}
  </g>;
  if (kind === 'donut') {
    const slices = points.filter((point) => numberOf(point) > 0);
    const sum = slices.reduce((n, point) => n + numberOf(point), 0);
    let angle = 0;
    return <div className="db-chart-donut">
      <svg className="db-chart-svg" role="group" aria-label={label} width={220} height={220}>
        {slices.map((point) => {
          const from = angle;
          angle += numberOf(point) / sum * TURN;
          return mark(point, <path className="db-chart-slice" d={slicePath(110, 110, 106, 63.8, from, angle)} />);
        })}
      </svg>
      <ul className="db-chart-legend">{slices.map((point) => <li className={`color-${chipColor(point.color)}`} key={point.key ?? ''}>
        <span className="db-chart-swatch" aria-hidden="true" /><span>{point.label}</span><span className="muted">{point.text}</span>
      </li>)}</ul>
    </div>;
  }
  const [min, max] = domainOf(points.map(numberOf));
  const share = (value: number) => (value - min) / (max - min);
  if (kind === 'bar') {
    const zero = share(0) * 100;
    return <div className="db-chart-bars" role="group" aria-label={label}>
      {points.map((point) => {
        const end = share(numberOf(point)) * 100;
        return <button type="button" key={point.key ?? ''} className={`db-chart-point color-${chipColor(point.color)}`} data-point-key={point.key ?? ''}
          aria-label={t('database.chartPoint', { label: point.label, value: point.text })}
          onClick={(e) => onPoint(point, e.currentTarget.getBoundingClientRect())}>
          <span>{point.label}</span>
          <svg viewBox="0 0 100 16" preserveAspectRatio="none" width="100%" height={16} aria-hidden="true">
            <line className="db-chart-axis" x1={zero} x2={zero} y2={16} vectorEffect="non-scaling-stroke" />
            <rect className="db-chart-bar" x={Math.min(end, zero)} width={Math.abs(zero - end)} height={16} />
          </svg>
          <span>{point.text}</span>
        </button>;
      })}
    </div>;
  }
  const step = 80;
  const plotWidth = step * points.length;
  const zero = 212 - share(0) * 200;
  const positions = points.map((point, i) => ({ x: step * (i + 0.5), y: 212 - share(numberOf(point)) * 200 }));
  return <div className="db-chart-plot" style={{ minWidth: points.length * 48, maxWidth: Math.max(360, plotWidth) }}>
    <svg className="db-chart-svg" role="group" aria-label={label} viewBox={`0 0 ${plotWidth} 224`} preserveAspectRatio="none" width="100%" height={224}>
      <line className="db-chart-axis" x2={plotWidth} y1={zero} y2={zero} />
      {kind === 'line' && <polyline className="db-chart-line" fill="none" points={positions.map(({ x, y }) => `${x},${y}`).join(' ')} />}
      {points.map((point, i) => {
        const { x, y } = positions[i]!;
        return mark(point, kind === 'line' ? <circle className="db-chart-dot" cx={x} cy={y} r={5} /> :
          <rect className="db-chart-bar" x={x - 20} y={Math.min(y, zero)} width={40} height={Math.abs(zero - y)} rx={3} />);
      })}
    </svg>
    <div className="db-chart-labels">{points.map((point) => <button type="button" key={point.key ?? ''} tabIndex={-1}
      onClick={(e) => onPoint(point, e.currentTarget.getBoundingClientRect())}>{point.text}<span>{point.label}</span></button>)}</div>
  </div>;
}

export function ChartView({ dbId, database, view, rows, today, editable }: { dbId: PageId; database: DatabaseDef; view: ViewDef; rows: PageMeta[]; today: string; editable: boolean }) {
  const state = useWorkspace();
  const [selected, setSelected] = useState<{ point: ChartPoint; anchor: DOMRect } | null>(null);
  const series = useMemo(() => view.chart?.x && rows.length ? chartSeries({ state, databaseId: dbId }, database, view, rows, today) : null,
    [state, dbId, database, view, rows, today]);
  if (!view.chart?.x) return <p className="muted db-hint">{t('database.chartHint')}</p>;
  if (series && 'error' in series) return <p className="db-hint db-chart-error" role="alert">{series.error}</p>;
  if (!series || !hasData(series)) return <div className="db-schedule-empty">
    <span className="db-chart-empty">{t('database.chartEmpty')}</span>
    {editable && <NewRowButton dbId={dbId} onCreated={openPage} />}
  </div>;
  return <div className="db-chart">
    <ChartGraphic series={series} name={state.pages[dbId]?.title ?? ''} onPoint={(point, anchor) => setSelected({ point, anchor })} />
    {selected && <Popover anchor={selected.anchor} onClose={() => setSelected(null)} label={t('database.chartRowsOf', { label: selected.point.label })} className="db-panel db-chart-rows">
      <p className="db-panel-heading">{selected.point.label}</p>
      <ul className="link-list">{selected.point.rows.map((id) => <li key={id} data-database-row-id={id}>
        <button className="link-row" type="button" onClick={() => { setSelected(null); openPage(id); }}><span className="link-row-title">{state.pages[id]?.title || t('page.untitled')}</span></button>
      </li>)}</ul>
    </Popover>}
  </div>;
}
