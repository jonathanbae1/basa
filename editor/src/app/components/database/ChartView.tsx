import { useEffect, useMemo, useRef, useState } from 'react';
import { chartSeries } from '../../../core/database';
import type { ChartSeries, DatabaseDef, PageId, PageMeta, ViewDef } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { drawChart } from '../../charts/draw';
import { fromSeries, type ChartSpec, type ChartSpecPoint } from '../../charts/spec';
import { dateLocale, t } from '../../i18n';
import { Popover } from '../Popover';
import { NewRowButton } from './NewRowButton';
import './chart.css';

export const hasData = (series: ChartSeries): boolean => series.points.length > 0;

interface ChartGraphicProps {
  spec: ChartSpec;
  name: string;
  sumSlices: boolean;
  onPoint(point: ChartSpecPoint, anchor: DOMRect): void;
}

// A chart drawn by the one renderer. A click opens its point where it was made; a point pressed from the keyboard opens
// where its button is.
function ChartGraphic({ spec, name, sumSlices, onPoint }: ChartGraphicProps) {
  const host = useRef<HTMLDivElement>(null);
  const pointer = useRef<DOMRect | null>(null);
  const open = useRef(onPoint);
  open.current = onPoint;
  useEffect(() => drawChart(host.current!, spec, {
    ko: dateLocale() === 'ko',
    sumSlices,
    onOpen: (point) => open.current(point, pointer.current ?? host.current!.getBoundingClientRect()),
  }), [spec, sumSlices]);
  return <div className="db-chart-graphic" role="group" aria-label={t('database.chartAria', { name })} ref={host}
    onClickCapture={(e) => {
      const key = (e.target as Element).closest('.chart-points');
      pointer.current = key ? (e.target as Element).getBoundingClientRect() : new DOMRect(e.clientX, e.clientY, 0, 0);
    }} />;
}

export function ChartView({ dbId, database, view, rows, today, editable }: { dbId: PageId; database: DatabaseDef; view: ViewDef; rows: PageMeta[]; today: string; editable: boolean }) {
  const state = useWorkspace();
  const [selected, setSelected] = useState<{ point: ChartSpecPoint; anchor: DOMRect } | null>(null);
  const series = useMemo(() => view.chart?.x && rows.length ? chartSeries({ state, databaseId: dbId }, database, view, rows, today) : null,
    [state, dbId, database, view, rows, today]);
  const name = state.pages[dbId]?.title ?? '';
  const spec = useMemo(() => series && !('error' in series) ? fromSeries(series, name) : null, [series, name]);
  if (!view.chart?.x) return <p className="muted db-hint">{t('database.chartHint')}</p>;
  if (series && 'error' in series) return <p className="db-hint db-chart-error" role="alert">{series.error}</p>;
  if (!series || !spec || !hasData(series)) return <div className="db-schedule-empty">
    <span className="db-chart-empty">{t('database.chartEmpty')}</span>
    {editable && <NewRowButton dbId={dbId} onCreated={openPage} />}
  </div>;
  const measure = view.chart.y.function;
  return <div className="db-chart">
    <ChartGraphic spec={spec} name={name} sumSlices={measure === 'sum' || measure === 'countAll'} onPoint={(point, anchor) => {
      // a point of one row opens that row, a point of several lists them
      if (point.rows?.length === 1) openPage(point.rows[0]!);
      else if (point.rows?.length) setSelected({ point, anchor });
    }} />
    {selected && <Popover anchor={selected.anchor} onClose={() => setSelected(null)} label={t('database.chartRowsOf', { label: selected.point.label })} className="db-panel db-chart-rows">
      <p className="db-panel-heading">{selected.point.label}</p>
      <ul className="link-list">{(selected.point.rows ?? []).map((id) => <li key={id} data-database-row-id={id}>
        <button className="link-row" type="button" onClick={() => { setSelected(null); openPage(id); }}><span className="link-row-title">{state.pages[id]?.title || t('page.untitled')}</span></button>
      </li>)}</ul>
    </Popover>}
  </div>;
}
