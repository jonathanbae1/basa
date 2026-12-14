import { useId, useLayoutEffect, useMemo, useRef, useState, type PointerEvent } from 'react';
import { arrowPath, axisOf, axisRange, canDrag, clampSpan, DAY_WIDTH, dayKey, dayNumber, daysFor, DEFAULT_ZOOM, dependencyEdges, dragSpan, dropCommand, openingScroll, timelineBars, type DragMode, type Span } from '../../../core/database';
import type { Command } from '../../../host/EditorHost';
import { openPage } from '../../../host/router';
import { run, useWorkspace } from '../../../host/workspace';
import { dateKey } from '../../../core/daily';
import type { DatabaseDef, PageId, PageMeta, ViewDef } from '../../../core/model';
import { dateLocale, t } from '../../i18n';
import { trackDrag } from './drag';
import { RowPageIcon } from './RowPageIcon';
import './timeline.css';

const HEAD = 48;
const ROW = 36;
const BAR = 24;

export function TimelineView({ dbId, database, view, rows, editable }: { dbId: PageId; database: DatabaseDef; view: ViewDef; rows: PageMeta[]; editable: boolean }) {
  const state = useWorkspace();
  const today = dateKey(new Date());
  const current = dayNumber(today)!;
  const zoom = view.zoom ?? DEFAULT_ZOOM;
  const locale = dateLocale();
  const dayWidth = DAY_WIDTH[zoom];
  const marker = useId();
  const scroller = useRef<HTMLDivElement>(null);
  const didScroll = useRef(false);
  const [focused, setFocused] = useState<number | null>(null);
  const [drag, setDrag] = useState<{ id: PageId; span: Span } | null>(null);
  const { start, end, bars, undated } = useMemo(() => timelineBars({ state, databaseId: dbId }, database, view, rows, today), [state, dbId, database, view, rows, today]);
  const spans = useMemo(() => bars.map(({ span }) => span), [bars]);
  const { first, last, clamped } = useMemo(() => axisRange(spans, current, zoom), [spans, current, zoom]);
  const { ticks, groups, truncated } = useMemo(() => axisOf(first, last, zoom, locale), [first, last, zoom, locale]);
  const edges = useMemo(() => database.dependencies ? dependencyEdges(state, database, rows) : [], [state, database, rows]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || didScroll.current || !spans.length) return;
    didScroll.current = true;
    const rail = el.querySelector<HTMLElement>('.db-tl-titles')!.offsetWidth;
    el.scrollLeft = openingScroll(spans, current, first, zoom, Math.max(0, el.clientWidth - rail));
  }, [spans, current, first, zoom]);
  if (!start) return <p className="muted db-hint">{t('database.timelineHint')}</p>;
  const wide = clamped || truncated;
  const plane = (last - first + 1) * dayWidth;
  const x = (day: number) => (day - first) * dayWidth;
  const movable = editable && !wide && canDrag(start, end);
  const positioned = bars.map(({ row, span }, i) => ({ row, span: drag?.id === row.id ? drag.span : clamped ? clampSpan(span, first, last) : span, i }));
  const byId = edges.length ? new Map(positioned.map((item) => [item.row.id, item])) : null;
  const capture = (event: PointerEvent<HTMLElement>, id: PageId, span: Span, mode: DragMode) => {
    if (!movable) return;
    if (mode !== 'move') event.stopPropagation();
    const origin = event.clientX;
    let moved = span;
    trackDrag(event, 'x', {
      start: () => setDrag({ id, span }),
      move: (left) => { moved = dragSpan(span, mode, daysFor(left - origin, zoom)); setDrag({ id, span: moved }); },
      end: (committed) => {
        setDrag(null);
        if (!committed || (span.start === moved.start && span.end === moved.end)) return;
        run(dropCommand(id, moved, start, end, Date.now()) as Command);
      },
    });
  };
  const noDate = t('database.noDate');
  const selected = drag?.span ?? (focused !== null ? bars[focused]?.span : null);
  return <div className="db-timeline" data-zoom={zoom}>
    {wide && <p className="db-tl-wide muted small">{t('database.timelineTooWide')}</p>}
    {!bars.length ? <p className="db-schedule-empty">{t('database.timelineEmpty')}</p> :
    <div className="db-tl-scroll" ref={scroller} onBlur={() => setFocused(null)}>
      <div className="db-tl-canvas">
        <div className="db-tl-titles">
          <div className="db-tl-corner" style={{ height: HEAD }}>
            {selected ? <>{dayKey(selected.start)}{selected.start !== selected.end && <span>{dayKey(selected.end)}</span>}</> : t('database.date')}
          </div>
          {bars.map(({ row, span }, i) => <div className="db-tl-title" style={{ height: ROW }} key={row.id} data-database-row-id={row.id}>
            <RowPageIcon row={row} view={view} /><button className="db-tl-title-link" type="button" onFocus={() => setFocused(i)}
              title={t('database.timelineBar', { title: row.title || t('page.untitled'), from: dayKey(span.start), to: dayKey(span.end) })}
              onClick={() => openPage(row.id)}>{row.title || t('page.untitled')}</button>
          </div>)}
        </div>
        <div className="db-tl-plane" style={{ width: plane }}>
          <div className="db-tl-axis" style={{ height: HEAD }}>
            <div className="db-tl-groups">{groups.map(({ day, days, label }) => <span key={day} className="db-tl-group" style={{ left: x(day), width: days * dayWidth }}>{label}</span>)}</div>
            <div className="db-tl-ticks">{ticks.map(({ day, days, label }) => <span key={day} className="db-tl-tick" style={{ left: x(day), width: days * dayWidth }}>{label}</span>)}</div>
          </div>
          <div className="db-tl-rows" style={{ height: ROW * bars.length }}>
            {ticks.map(({ day }) => <span key={day} className="db-tl-line" aria-hidden="true" style={{ left: x(day) }} />)}
            {current >= first && current <= last && <span className="db-tl-today" title={t('sidebar.today')} data-today={today} style={{ left: x(current) + dayWidth / 2 }} />}
            {positioned.map(({ row, span, i }) => {
              const title = row.title || t('page.untitled');
              const from = dayKey(span.start);
              const to = dayKey(span.end);
              const original = bars[i]!.span;
              return <div key={row.id} className={`db-tl-bar${movable ? ' is-movable' : ''}${drag?.id === row.id ? ' is-dragging' : ''}`} role="button" tabIndex={0}
                data-database-row-id={row.id} data-start={from} data-end={to} onFocus={() => setFocused(i)}
                aria-label={t('database.timelineBar', { title, from: dayKey(original.start), to: dayKey(original.end) })}
                style={{ left: x(span.start), width: (span.end - span.start + 1) * dayWidth, top: ROW * i + (ROW - BAR) / 2, height: BAR }}
                onClick={() => openPage(row.id)} onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openPage(row.id); } }}
                onPointerDown={movable ? (e) => capture(e, row.id, original, 'move') : undefined}>
                {movable && <span className="db-tl-handle is-start" role="presentation" title={t('database.resizeStart', { title })} onPointerDown={(e) => capture(e, row.id, original, 'start')} />}
                <span className="db-tl-bar-label">{title}</span>
                {movable && <span className="db-tl-handle is-end" role="presentation" title={t('database.resizeEnd', { title })} onPointerDown={(e) => capture(e, row.id, original, 'end')} />}
              </div>;
            })}
            {byId && <svg className="db-tl-arrows" aria-hidden="true" width={plane} height={ROW * bars.length}>
              <defs><marker id={marker} className="db-tl-arrowhead" markerWidth={6} markerHeight={6} refX={5} refY={3} orient="auto"><path d="M0 0 L6 3 L0 6 Z" /></marker></defs>
              {edges.map(({ from, to }, index) => {
                const source = byId.get(from), dest = byId.get(to);
                return source && dest && <path key={index} className="db-tl-arrow" data-from={from} data-to={to} markerEnd={`url(#${marker})`}
                  d={arrowPath(x(source.span.end + 1), ROW * (source.i + 0.5), x(dest.span.start), ROW * (dest.i + 0.5), ROW)} />;
              })}
            </svg>}
          </div>
        </div>
      </div>
    </div>}
    {undated.length > 0 && <section className="db-tl-nodate" aria-label={noDate}><p className="db-panel-heading">{noDate}</p><ul className="link-list">
      {undated.map((row) => <li key={row.id} data-database-row-id={row.id}><button type="button" className="link-row" onClick={() => openPage(row.id)}>
        <RowPageIcon row={row} view={view} /><span className="link-row-title">{row.title || t('page.untitled')}</span>
      </button></li>)}
    </ul></section>}
  </div>;
}
