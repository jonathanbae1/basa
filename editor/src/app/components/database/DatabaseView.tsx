import { ChevronLeft, ChevronRight, Columns3, Plus, Trash2, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { calcValues, isNested, newView, rowsOf, shownProps, subItemTree, visibleRows } from '../../../core/database';
import { dateKey, parseDateKey } from '../../../core/daily';
import type { DatabaseDef, PageId, PageMeta, ViewDef, ViewType } from '../../../core/model';
import { unclaimedKeys } from '../../../core/properties';
import { newId } from '../../../host/files';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { dateLocale, t, tp } from '../../i18n';
import { viewLabel } from '../../i18n/labels';
import { monthGrid } from '../calendarGrid';
import { Menu } from '../Menu';
import { Popover } from '../Popover';
import { addColumnsFromPages, ViewCells, createRow, databaseOf, setDescription, setValue, updateDatabase, updateView, useViewCells } from './actions';
import { BoardView } from './BoardView';
import { Card, DRAG } from './Cards';
import { ChartView, TimelineView } from './deferredViews';
import { NewRowButton } from './NewRowButton';
import { DraftInput } from './PropertyValue';
import { TableView, type ViewProps } from './TableView';
import { Toolbar } from './Toolbar';
import { VIEW_ICONS, ViewTabs } from './ViewTabs';

export function findViewByRef(database: DatabaseDef, ref: string | null | undefined): ViewDef | null {
  if (!ref) return null;
  const name = ref.trim().toLowerCase();
  return database.views.find((view) => view.id === ref) ?? (name ? database.views.find((view) => view.name.trim().toLowerCase() === name) : null) ?? null;
}

export function DatabaseDescription({ dbId, text, editable }: { dbId: PageId; text: string; editable: boolean }) {
  if (!editable && !text) return null;
  return <DraftInput type="text" multiline className="db-description" label={t('database.description')} editable={editable} value={text} placeholder={t('database.addDescription')}
    style={{ fieldSizing: 'content' }} onCommit={(value) => setDescription(dbId, value)} />;
}

function Calendar({ dbId, database, view, rows, editable, today }: ViewProps & { today: string }) {
  const present = parseDateKey(today)!;
  const [month, setMonth] = useState(() => new Date(present.getFullYear(), present.getMonth(), 1));
  const [over, setOver] = useState<string | null>(null);
  const [detail, setDetail] = useState<{ key: string; date: string; anchor: HTMLElement } | null>(null);
  const prop = database.properties.find((p) => p.id === view.dateProp);
  if (!prop) return <p className="muted db-hint">{t('database.calendarHint')}</p>;
  const events = new Map<string, PageMeta[]>();
  if (prop.type === 'date') for (const row of rows) {
    const day = row.properties[prop.id];
    if (typeof day !== 'string' || !/^\d{4}-\d\d-\d\d$/.test(day)) continue;
    const sameDay = events.get(day);
    if (sameDay) sameDay.push(row);
    else events.set(day, [row]);
  }
  const locale = dateLocale();
  const { year, index, title, weekdays, days } = monthGrid(month, locale);
  const add = (key: string) => {
    const id = createRow(dbId, { [prop.id]: key });
    if (id !== null) openPage(id);
  };
  const eventButton = (row: PageMeta) => <button key={row.id} type="button" className="db-event" title={row.title} draggable={editable || undefined}
    data-database-row-id={row.id} onClick={() => openPage(row.id)}
    onDragStart={editable ? (e) => { e.dataTransfer.setData(DRAG, row.id); e.dataTransfer.effectAllowed = 'move'; } : undefined}
    onDragEnd={() => setOver(null)}>{row.title || t('page.untitled')}</button>;
  const firstDay = year === present.getFullYear() && index === present.getMonth() ? present : month;
  const preview = 2;
  return <div className="db-calendar">
    <header className="db-calendar-head"><h3>{title}</h3>
      <button className="icon-button small" type="button" aria-label={t('database.previousMonth')} onClick={() => setMonth(new Date(year, index - 1, 1))}><ChevronLeft size={14} /></button>
      <button className="button small" type="button" onClick={() => setMonth(new Date(present.getFullYear(), present.getMonth(), 1))}>{t('sidebar.today')}</button>
      <button className="icon-button small" type="button" aria-label={t('database.nextMonth')} onClick={() => setMonth(new Date(year, index + 1, 1))}><ChevronRight size={14} /></button>
    </header>
    {!days.some((day) => day.getMonth() === index && events.has(dateKey(day))) && <div className="db-schedule-empty">
      {t('database.monthEmpty')}
      {editable && <button className="link-button" type="button" onClick={() => add(dateKey(firstDay))}>
        {t('database.newRowOn', { date: firstDay.toLocaleDateString(locale) })}
      </button>}
    </div>}
    <div className="db-calendar-grid" role="grid">
      {weekdays.map((name, i) => <div key={i} className="db-weekday" role="columnheader">{name}</div>)}
      {days.map((day) => {
        const key = dateKey(day);
        const items = events.get(key);
        const date = day.toLocaleDateString(locale);
        return <div key={key} className={`db-day${day.getMonth() !== index ? ' is-outside' : ''}${key === today ? ' is-today' : ''}${key === over ? ' is-over' : ''}`} role="gridcell"
          onDragOver={editable ? (e) => { if (Array.from(e.dataTransfer.types).includes(DRAG)) { e.preventDefault(); setOver(key); } } : undefined}
          onDragLeave={editable ? (e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(null); } : undefined}
          onDrop={editable ? (e) => {
            const id = e.dataTransfer.getData(DRAG);
            if (!id) return;
            e.preventDefault(); setOver(null); setValue(id, prop.id, key);
          } : undefined}>
          <span className="db-day-number" aria-current={key === today ? 'date' : undefined}>{day.getDate()}</span>
          {items?.slice(0, preview).map(eventButton)}
          {items && <button type="button" className={`db-day-count${items.length <= preview ? ' is-compact' : ''}`}
            aria-label={`${date}, ${tp('database.rows', items.length)}`} aria-haspopup="dialog" aria-expanded={detail?.key === key}
            onClick={(e) => setDetail({ key, date, anchor: e.currentTarget })}>
            {items.length > preview && <span>{t('database.dayMore', { count: items.length - preview })}</span>}
            <strong>{items.length}</strong>
          </button>}
          {editable && <button className="db-day-add" type="button" aria-label={t('database.newRowOn', { date })} onClick={() => add(key)}><Plus size={14} /></button>}
        </div>;
      })}
    </div>
    {detail && <Popover className="db-panel db-day-detail" label={detail.date} anchor={detail.anchor} onClose={() => setDetail(null)}>
      <p className="db-panel-heading">{detail.date}</p>
      {events.get(detail.key)?.map(eventButton)}
      {editable && <button type="button" className="link-button" onClick={() => add(detail.key)}>{t('database.newRowOn', { date: detail.date })}</button>}
    </Popover>}
  </div>;
}

export function DatabaseView({ page, editable, linkedView, embedded }: { page: PageMeta; editable: boolean; linkedView?: string | null; embedded?: boolean }) {
  return page.database ? <DatabaseBody dbId={page.id} database={page.database} editable={editable} linkedView={linkedView} embedded={embedded} /> : null;
}

const FALLBACK_ID = ':table';
// the room a full-page board leaves below itself in the window
const BOARD_MARGIN = 24;
const VIEW_TYPES = Object.keys(VIEW_ICONS) as ViewType[];

type ViewPopover = { kind: 'add'; anchor: HTMLElement } | { kind: 'settings'; anchor: HTMLElement; snapshot: ViewDef };

function DatabaseBody({ dbId, database, editable, linkedView, embedded }: { dbId: PageId; database: DatabaseDef; editable: boolean; linkedView?: string | null; embedded?: boolean }) {
  const state = useWorkspace();
  const today = dateKey(new Date());
  const linked = findViewByRef(database, linkedView);
  const viewKey = `basa.view.${dbId}`;
  const dismissedKey = `basa.columns-dismissed.${dbId}`;
  const [savedView] = useState(() => linked ? null : localStorage.getItem(viewKey));
  const [selection, setSelection] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState(() => localStorage.getItem(dismissedKey));
  const [requested, setRequested] = useState(0);
  const [panel, setPanel] = useState<ViewPopover | null>(null);
  const hasViews = database.views.length > 0;
  const fallback = useMemo(() => hasViews ? null : newView('table', database, () => FALLBACK_ID), [hasViews, database]);
  const active = linked ?? database.views.find((view) => view.id === (selection ?? savedView)) ?? database.views[0] ?? fallback!;
  const attempted = useRef(false);
  useEffect(() => {
    if (hasViews) { attempted.current = false; return; }
    if (!editable || attempted.current || databaseOf(dbId)?.views.length !== 0) return;
    attempted.current = true;
    updateDatabase(dbId, (current) => ({ ...current, views: [newView('table', current, newId)] }));
  }, [dbId, editable, hasViews]);
  const allRows = useMemo(() => rowsOf(state, dbId), [state, dbId]);
  const rows = useMemo(() => visibleRows(allRows, active, database, today, { state, databaseId: dbId }), [allRows, active, database, today, state, dbId]);
  const props = useMemo(() => shownProps(database, active), [database, active]);
  const cells = useViewCells(database, rows, active.type === 'calendar' || active.type === 'timeline' || active.type === 'chart' ? null : props, today);
  const calcs = useMemo(() => active.type === 'table' && active.calcs ? calcValues({ state, databaseId: dbId }, database, active, allRows, today) : {}, [state, dbId, database, active, allRows, today]);
  const nodes = useMemo(() => active.type === 'table' && isNested(database, active) ? subItemTree(state, dbId, database, rows.map((row) => row.id)) : null, [state, dbId, database, active, rows]);
  const keys = useMemo(() => editable ? unclaimedKeys(database, allRows) : [], [database, allRows, editable]);
  const signature = keys.join('\n');
  const section = useRef<HTMLElement>(null);
  const viewport = useRef<{ page: HTMLElement; top: number } | null>(null);
  const choose = (id: string) => {
    if (linked || id === active.id) return;
    const page = section.current?.closest<HTMLElement>('.page-scroll');
    if (page) viewport.current = { page, top: page.scrollTop };
    setSelection(id);
    localStorage.setItem(viewKey, id);
  };
  // Replacing a focused view may reveal the document selection. Keep the
  // outer page at the same offset for this commit only, before first paint.
  useLayoutEffect(() => {
    const saved = viewport.current;
    viewport.current = null;
    if (saved && saved.page.scrollTop !== saved.top) saved.page.scrollTop = saved.top;
  }, [active.id]);
  const close = () => setPanel(null);
  const viewProps = { dbId, database, view: active, rows, props, editable: editable && hasViews };
  const settings = panel?.kind === 'settings' ? database.views.find((v) => v.id === panel.snapshot.id) : undefined;
  // A board on the page of its database is never taller than what the reader sees of the page, so that its scrollbar and
  // the ends of its columns are in the window (database.css reads --db-board-max).
  const onBoard = active.type === 'board';
  useLayoutEffect(() => {
    const shell = section.current;
    const scroller = shell?.closest<HTMLElement>('.page-scroll');
    if (!shell || !scroller || embedded || !onBoard || typeof ResizeObserver === 'undefined') return;
    const fit = () => shell.style.setProperty('--db-board-max', `${Math.max(0, scroller.clientHeight - BOARD_MARGIN)}px`);
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(scroller);
    return () => { observer.disconnect(); shell.style.removeProperty('--db-board-max'); };
  }, [embedded, onBoard]);
  const viewRows = <ViewCells.Provider value={cells}>
    {active.type === 'table' ? <TableView {...viewProps} key={active.id} switching={selection === active.id} onFilter={() => setRequested((n) => n + 1)} calcs={calcs} nodes={nodes} />
      : active.type === 'board' ? <BoardView {...viewProps} key={active.id} limited={embedded} />
      : active.type === 'calendar' ? <Calendar {...viewProps} key={active.id} today={today} />
      : active.type === 'chart' ? <ChartView {...viewProps} key={active.id} today={today} />
      : active.type === 'timeline' ? <TimelineView {...viewProps} key={active.id} />
      : active.type === 'gallery' ? <div className="db-gallery">{rows.map((row) => <Card key={row.id} row={row} props={props} database={database} named />)}</div>
      : <ul className="link-list db-list">{rows.map((row) => <Card key={row.id} row={row} props={props} database={database} list={active} named />)}</ul>}
  </ViewCells.Provider>;
  return <section ref={section} className="database" aria-label={t('sidebar.database')}>
    {embedded && <DatabaseDescription dbId={dbId} editable={editable} text={database.description ?? ''} />}
    <div className="db-bar">
      {linked ? <div className="db-tabs"><span className="db-tab is-active">{linked.name}</span></div>
        : <ViewTabs views={hasViews ? database.views : [active]} active={active} editable={editable} onChoose={choose}
          onAdd={(anchor) => setPanel({ kind: 'add', anchor })} onSettings={(snapshot, anchor) => setPanel({ kind: 'settings', anchor, snapshot })} />}
      <Toolbar dbId={dbId} database={database} view={active} rows={allRows} editable={editable && hasViews} filterRequest={requested} />
    </div>
    {!!keys.length && signature !== dismissed && <div className="db-suggest" role="note"><Columns3 size={16} />
      <span>{tp('database.suggestColumns', keys.length, { names: keys.length <= 4 ? keys.join(', ') : t('database.andMore', { names: keys.slice(0, 4).join(', '), count: keys.length - 4 }) })}</span>
      <button className="button small" type="button" onClick={() => addColumnsFromPages(dbId, keys)}>{t('database.addAsColumns')}</button>
      <button className="icon-button tiny" type="button" aria-label={t('common.dismiss')} onClick={() => { setDismissed(signature); localStorage.setItem(dismissedKey, signature); }}><X size={14} /></button>
    </div>}
    {!rows.length && ['list', 'gallery', 'table', 'board'].includes(active.type) && <div className="db-empty" role="status">
      {allRows.length ? t('database.noPagesMatch') : t('database.noRowsYet')}
      {!!allRows.length && viewProps.editable && <button className="link-button" type="button" onClick={() => setRequested((n) => n + 1)}>{t('database.filters')}</button>}
    </div>}
    {viewRows}
    {editable && active.type !== 'table' && active.type !== 'chart' && <NewRowButton dbId={dbId} onCreated={openPage} />}
    <p className="db-count muted small">{allRows.length === rows.length ? tp('database.rows', rows.length) : t('database.rowsOf', { count: rows.length, total: allRows.length })}</p>
    {editable && panel?.kind === 'add' && <Menu anchor={panel.anchor} label={t('database.addAView')} onClose={close} entries={VIEW_TYPES.map((type) => ({ label: viewLabel(type), icon: VIEW_ICONS[type], onSelect: () => {
      const view = newView(type, database, newId);
      if (updateDatabase(dbId, (current) => ({ ...current, views: [...current.views, view] }))) choose(view.id);
    } }))} />}
    {editable && panel?.kind === 'settings' && settings && <Popover anchor={panel.anchor} label={t('database.viewSettings')} onClose={close}>
      <label className="field"><span>{t('database.name')}</span><DraftInput type="text" label={t('database.viewName')} className="text-input small" editable value={settings.name}
        onCommit={(name) => updateView(dbId, settings.id, (view) => ({ ...view, name }))} /></label>
      <label className="field"><span>{t('slash.sections.layout')}</span><select className="text-input small" value={settings.type} onChange={(e) => {
        const type = e.target.value as ViewType;
        const defaults = newView(type, database, () => settings.id);
        updateView(dbId, settings.id, (view) => ({ ...view, type, groupBy: view.groupBy ?? defaults.groupBy, dateProp: view.dateProp ?? defaults.dateProp,
          ...(defaults.zoom && !view.zoom ? { zoom: defaults.zoom } : {}), ...(defaults.chart && !view.chart ? { chart: defaults.chart } : {}) }));
      }}>{VIEW_TYPES.map((type) => <option key={type} value={type}>{viewLabel(type)}</option>)}</select></label>
      <div className="popover-actions">
        <button className="button small" type="button" onClick={() => {
          const original = panel.snapshot;
          updateDatabase(dbId, (current) => ({ ...current, views: [...current.views, { ...original, id: newId(), name: `${original.name} copy` }] })); close();
        }}>{t('pageMenu.duplicate')}</button>
        <button className="button small danger" type="button" disabled={database.views.length <= 1} onClick={() => {
          const i = database.views.indexOf(settings);
          const next = database.views[i + 1] ?? database.views[i - 1];
          if (updateDatabase(dbId, (current) => ({ ...current, views: current.views.filter((v) => v.id !== settings.id) })) && next && active.id === settings.id) choose(next.id);
          close();
        }}><Trash2 size={14} /> {t('database.deleteView')}</button>
      </div>
    </Popover>}
  </section>;
}

