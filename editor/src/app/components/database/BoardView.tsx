import { ChevronsLeft, Eye, EyeOff, GripVertical, Plus } from 'lucide-react';
import { useMemo, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent } from 'react';
import { groupKeyOf, groupRows, reorderGroups, toggleGroupHidden, type ShownAnchor } from '../../../core/database';
import { dateKey } from '../../../core/daily';
import type { PageId, PropDef, PropValue, RowGroup } from '../../../core/model';
import { openPage } from '../../../host/router';
import { run, useWorkspace } from '../../../host/workspace';
import { t, tp } from '../../i18n';
import { Popover } from '../Popover';
import { createRow, setValue, updateView } from './actions';
import { Card, DRAG } from './Cards';
import { dropGap, trackDrag } from './drag';
import { Chip, chipColor } from './PropertyValue';
import { ScrollRow } from './ScrollControls';
import type { ViewProps } from './TableView';
import { clampColumnWidth, DEFAULT_COLUMN_WIDTH, MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, toggleCollapsed, useViewPrefs, visibleColumns } from './viewPrefs';

const WIDTH_STEP = 16;
// A board inside a page shows this many cards of a column, and this many more with each press of the button under them.
const CARD_STEP = 25;

function columnValue(prop: PropDef, key: string | null): PropValue {
  if (prop.type === 'checkbox') return key === 'true';
  if (!key) return null;
  return prop.type === 'multiSelect' ? [key] : key;
}

// What the board hides: one button, with the count, that lists the groups and brings them back.
function HiddenGroups({ hidden, editable, onShow, onShowAll }: { hidden: RowGroup[]; editable: boolean; onShow: (key: string) => void; onShowAll: () => void }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const label = t('database.hiddenGroups');
  return <>
    <button type="button" className="link-button db-hidden-groups" aria-haspopup="dialog" aria-expanded={!!anchor}
      onClick={(e) => setAnchor(anchor ? null : e.currentTarget)}>{tp('database.hiddenGroupsCount', hidden.length)}</button>
    {anchor && <Popover anchor={anchor} label={label} className="db-panel db-hidden-columns" onClose={() => setAnchor(null)}>
      <p className="db-panel-heading">{label}</p>
      <ul className="db-prop-list">{hidden.map((group) => {
        const key = groupKeyOf(group.key);
        const show = t('database.showColumn', { name: group.label });
        return <li key={key} data-hidden-group-key={key}><Chip option={{ name: group.label, color: group.color }} /><span className="muted small">{group.count}</span>
          <button className="icon-button tiny" type="button" aria-label={show} title={show} disabled={!editable} onClick={() => onShow(key)}><Eye size={14} /></button>
        </li>;
      })}</ul>
      {hidden.length > 1 && <div className="popover-actions"><button className="button small" type="button" disabled={!editable} onClick={onShowAll}>{t('database.showAllGroups')}</button></div>}
    </Popover>}
  </>;
}

export function BoardView({ dbId, database, view, rows, props, editable, limited }: ViewProps & { limited?: boolean }) {
  const state = useWorkspace();
  const today = dateKey(new Date());
  const field = database.properties.find((p) => p.id === view.groupBy);
  const subField = database.properties.find((p) => p.id === view.subGroupBy && p.id !== view.groupBy);
  const [drag, setDrag] = useState<{ key: string; target?: ShownAnchor } | null>(null);
  const [over, setOver] = useState<{ column: string; lane: string | null } | null>(null);
  const [prefs, setPrefs] = useViewPrefs(dbId, view.id);
  // how many cards past the first CARD_STEP a column shows, by lane and column; it lasts as long as the board is on screen
  const [extra, setExtra] = useState<Record<string, number>>({});
  // the width while the edge is being dragged; it is stored when the pointer is released
  const [resizing, setResizing] = useState<number | null>(null);
  const grouped = useMemo(() => {
    if (!field) return null;
    const scope = { state, databaseId: dbId };
    const columns = groupRows(rows, field.id, database, today, view, scope).filter((group) => group.key !== null || group.rows.length > 0);
    const lanes = subField ? groupRows(rows, subField.id, database, today, undefined, scope)
      .filter((group) => group.key !== null || group.rows.length > 0)
      .map((lane) => ({ lane, members: new Set(lane.rows.map((row) => row.id)) })) : null;
    return { columns, lanes };
  }, [state, dbId, database, view, rows, today, field, subField]);
  if (!field || !grouped) return <p className="muted db-hint">{t('database.boardHint')}</p>;
  const { columns, lanes } = grouped;
  const cardProps = props.filter((prop) => prop.id !== field.id && prop.id !== subField?.id);
  const shown = visibleColumns(columns.filter((column) => !column.hidden), prefs);
  const hidden = columns.filter((column) => column.hidden);
  const move = (key: string, target: ShownAnchor) => {
    const groupOrder = reorderGroups(columns.map((g) => groupKeyOf(g.key)), key, target);
    if (groupOrder) updateView(dbId, view.id, (v) => ({ ...v, groupOrder }));
  };
  const start = (event: PointerEvent<HTMLButtonElement>, key: string) => {
    const items = Array.from(event.currentTarget.closest('.db-board')!.querySelectorAll<HTMLElement>('[data-group-key]'));
    let target: ShownAnchor | undefined;
    trackDrag(event, 'x', {
      start: () => setDrag({ key }),
      move: (x) => {
        const { beside, side } = dropGap(items, x, 'x');
        const id = beside?.dataset.groupKey;
        target = id !== undefined ? { id, side } : undefined;
        setDrag({ key, target });
      },
      end: (commit) => { setDrag(null); if (commit && target) move(key, target); },
    });
  };
  const width = resizing ?? prefs.columnWidth;
  const resize = (event: PointerEvent<HTMLElement>) => {
    const origin = event.clientX;
    const initial = prefs.columnWidth;
    let next = initial;
    trackDrag(event, 'x', {
      start: () => setResizing(initial),
      move: (x) => { next = clampColumnWidth(initial + x - origin); setResizing(next); },
      end: (commit) => { setResizing(null); if (commit) setPrefs({ columnWidth: next }); },
    });
  };
  const resizeByKey = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (event.key === 'Home') { event.preventDefault(); setPrefs({ columnWidth: DEFAULT_COLUMN_WIDTH }); return; }
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    event.preventDefault();
    setPrefs({ columnWidth: clampColumnWidth(prefs.columnWidth + (event.key === 'ArrowRight' ? WIDTH_STEP : -WIDTH_STEP)) });
  };
  const sizing = { '--db-column-w': `${width}px` } as CSSProperties;
  const board = (lane?: RowGroup, members?: ReadonlySet<PageId>) => <div className="db-scroll-frame"><div role="region" tabIndex={0} aria-label={lane?.label ?? view.name}
    className={`db-board card-${prefs.cardSize}${resizing !== null ? ' is-resizing' : ''}`} style={sizing}>{shown.map((column, index) => {
    const key = groupKeyOf(column.key);
    const laneKey = lane ? groupKeyOf(lane.key) : null;
    const cards = members ? column.rows.filter((row) => members.has(row.id)) : column.rows;
    const slot = `${laneKey ?? ''}\n${key}`;
    const visible = limited ? cards.slice(0, CARD_STEP + (extra[slot] ?? 0)) : cards;
    const remaining = cards.length - visible.length;
    const more = Math.min(CARD_STEP, remaining);
    const grip = t('database.dragColumn', { name: column.label });
    const hide = t('database.hideColumn', { name: column.label });
    const values = { [field.id]: columnValue(field, column.key) };
    if (subField && lane) values[subField.id] = columnValue(subField, lane.key);
    const hovered = over?.column === key && over.lane === laneKey;
    const collapsed = prefs.collapsed.includes(key);
    const toggle = t(collapsed ? 'database.expandColumn' : 'database.collapseColumn', { name: column.label });
    const orderClass = drag?.key === key ? ' is-dragging' : drag?.target?.id === key ? ` is-drop-${drag.target.side}` : '';
    return <section key={key} className={`db-column color-${chipColor(column.color)}${hovered ? ' is-over' : ''}${collapsed ? ' is-collapsed' : ''}${orderClass}`} data-group-key={key} aria-label={column.label}
      onDragOver={editable ? (e) => {
        if (!Array.from(e.dataTransfer.types).includes(DRAG)) return;
        e.preventDefault();
        if (!hovered) setOver({ column: key, lane: laneKey });
      } : undefined}
      onDragLeave={editable ? (e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(null); } : undefined}
      onDrop={editable ? (e) => {
        const id = e.dataTransfer.getData(DRAG);
        if (!id) return;
        e.preventDefault();
        setOver(null);
        if (subField && lane) run({ type: 'page.setProperties', id, values, now: Date.now() });
        else setValue(id, field.id, values[field.id]!);
      } : undefined}>
      {collapsed ? <button type="button" className="db-column-strip" aria-expanded={false} title={toggle} onClick={() => setPrefs({ collapsed: toggleCollapsed(prefs.collapsed, key) })}>
        <span className="db-column-count muted small" aria-label={t('database.columnCount', { count: cards.length })}>{cards.length}</span>
        <Chip option={{ name: column.label, color: column.color }} />
      </button> : <>
        <header className="db-column-head">
          {editable && <button type="button" className="icon-button tiny db-column-grip" title={grip} aria-label={grip} onPointerDown={(e) => start(e, key)} onKeyDown={(e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
            e.preventDefault();
            const next = e.key === 'ArrowRight';
            const other = shown[index + (next ? 1 : -1)];
            if (other) move(key, { id: groupKeyOf(other.key), side: next ? 'after' : 'before' });
          }}><GripVertical size={12} /></button>}
          <button type="button" className="db-column-toggle" aria-expanded title={toggle} onClick={() => setPrefs({ collapsed: toggleCollapsed(prefs.collapsed, key) })}>
            <span className="db-column-dot" aria-hidden="true" /><Chip option={{ name: column.label, color: column.color }} />
            <span className="db-column-count muted small" aria-label={t('database.columnCount', { count: cards.length })}>{cards.length}</span>
          </button>
          <button className="icon-button tiny db-column-collapse" type="button" aria-label={toggle} title={toggle} onClick={() => setPrefs({ collapsed: toggleCollapsed(prefs.collapsed, key) })}><ChevronsLeft size={14} /></button>
          {editable && <button className="icon-button tiny db-column-hide" type="button" aria-label={hide} title={hide} onClick={() => updateView(dbId, view.id, (v) => toggleGroupHidden(v, key))}><EyeOff size={14} /></button>}
        </header>
        <div className="db-column-body">
          {visible.map((row) => <div key={row.id} draggable={editable || undefined} onDragStart={editable ? (e) => { e.dataTransfer.setData(DRAG, row.id); e.dataTransfer.effectAllowed = 'move'; } : undefined} onDragEnd={() => setOver(null)}>
            <Card row={row} props={cardProps} database={database} named={prefs.propertyNames} />
          </div>)}
          {remaining > 0 && <button className="db-show-more" type="button" onClick={() => setExtra((old) => ({ ...old, [slot]: (old[slot] ?? 0) + CARD_STEP }))}>
            {t('database.showMoreCards', { count: more })}{remaining > more && <span className="muted"> {t('database.cardsRemaining', { count: remaining })}</span>}
          </button>}
          {editable && <button className="db-new-row" type="button" onClick={() => { const id = createRow(dbId, values); if (id !== null) openPage(id); }}><Plus size={14} /> {t('database.new')}</button>}
        </div>
        <span className="db-column-resize" role="separator" aria-orientation="vertical" tabIndex={0} aria-label={t('database.dragToResize')} aria-valuemin={MIN_COLUMN_WIDTH} aria-valuemax={MAX_COLUMN_WIDTH} aria-valuenow={width}
          onPointerDown={resize} onKeyDown={resizeByKey} onDoubleClick={() => setPrefs({ columnWidth: DEFAULT_COLUMN_WIDTH })} />
      </>}
    </section>;
  })}</div></div>;
  return <>
    <ScrollRow>{hidden.length > 0 && <HiddenGroups hidden={hidden} editable={editable}
      onShow={(key) => updateView(dbId, view.id, (v) => toggleGroupHidden(v, key))}
      onShowAll={() => updateView(dbId, view.id, ({ groupHidden: _shown, ...rest }) => rest)} />}</ScrollRow>
    {lanes ? <div className="db-board-lanes">{lanes.map(({ lane, members }) => <section className="db-lane" key={lane.key ?? ''} data-lane-key={lane.key ?? ''} aria-label={lane.label}>
      <header className="db-lane-head">{lane.label}</header>{board(lane, members)}
    </section>)}</div> : board()}
  </>;
}
