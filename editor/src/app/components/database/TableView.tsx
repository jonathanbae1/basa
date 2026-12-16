import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, Maximize2, Plus } from 'lucide-react';
import { memo, useDeferredValue, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent } from 'react';
import { aggregateFunctions, frozenCount, resultType, shownNodes, TITLE_PROP, withCalc, type ShownAnchor } from '../../../core/database';
import { MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH } from '../../../core/migrations';
import type { CalcCell, DatabaseDef, PageId, PageMeta, PropDef, SubItemNode, ViewDef } from '../../../core/model';
import { openPage } from '../../../host/router';
import { run } from '../../../host/workspace';
import { t } from '../../i18n';
import { dropGap, EDGE_SCROLL, MAX_SCROLL_STEP, trackDrag } from './drag';
import { moveViewProperty, updateView, WrapContext } from './actions';
import { Menu } from '../Menu';
import { NewRowButton } from './NewRowButton';
import { Popover } from '../Popover';
import { calcEntries } from './calcGroups';
import { aggregateLabel } from './PropertyFormat';
import { PropertySettings } from './PropertySettings';
import { DraftInput, NewProperty, PropertyInput } from './PropertyValue';
import { RowPageIcon } from './RowPageIcon';
import { ScrollRow } from './ScrollControls';

export interface ViewProps { dbId: PageId; database: DatabaseDef; view: ViewDef; rows: PageMeta[]; props: PropDef[]; editable: boolean }
// A width measurement or column drag changes the table, not its cell editors.
const TableInput = memo(PropertyInput);
const TITLE_WIDTH = 260;
const COLUMN_WIDTH = 180;
const ADD_WIDTH = 36;

type Panel = { kind: 'property' | 'calc'; id: string; anchor: HTMLElement } | { kind: 'add'; anchor: HTMLElement };

export function TableView({ dbId, database, view, rows, props, editable, switching, onFilter, calcs, nodes }: ViewProps & { switching: boolean; onFilter(): void; calcs: Record<string, CalcCell>; nodes: SubItemNode[] | null }) {
  const wrap = useRef<HTMLDivElement>(null);
  const table = useRef<HTMLTableElement>(null);
  const [panel, setPanel] = useState<Panel | null>(null);
  const [collapsed, setCollapsed] = useState<Set<PageId>>(() => new Set());
  const [resize, setResize] = useState<{ id: string; width: number } | null>(null);
  const [drag, setDrag] = useState<{ id: string; left?: number; height?: number } | null>(null);
  const [available, setAvailable] = useState(Infinity);
  useLayoutEffect(() => {
    if (!wrap.current || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(([entry]) => { if (entry) setAvailable(entry.contentRect.width); });
    observer.observe(wrap.current);
    return () => observer.disconnect();
  }, []);
  const name = t('database.name');
  const untitled = t('page.untitled');
  const titleWidth = Math.max(144, Math.min(TITLE_WIDTH, available / 2));
  const widths = [TITLE_PROP, ...props.map((prop) => prop.id)].map((id) => resize?.id === id ? resize.width : view.widths?.[id] ?? (id === TITLE_PROP ? titleWidth : COLUMN_WIDTH));
  // Keep at least half the scrollport available to reach unfrozen fields, without changing saved widths.
  let frozen = frozenCount(view, props.length);
  let pinned = 0;
  for (let i = 0; i < frozen; i++) {
    if (pinned + widths[i]! > available / 2) { frozen = i; break; }
    pinned += widths[i]!;
  }
  let total = 0;
  const offsets = widths.map((width) => { const offset = total; total += width; return offset; });
  const rendered = useMemo(() => {
    if (!nodes) return rows.map((row) => ({ row, node: null }));
    const byId = new Map(rows.map((row) => [row.id, row]));
    return shownNodes(nodes, collapsed).map((node) => ({ row: byId.get(node.id)!, node }));
  }, [nodes, rows, collapsed]);
  // Only a view switch starts at the table header. A document load might
  // restore a deep scroll position and needs every row on its first frame.
  // A row is at least 34px tall; render a full screen before the remaining
  // cell editors, whose render can be interrupted by another view switch.
  const firstScreen = Math.ceil(window.innerHeight / 34) + 1;
  const complete = useDeferredValue(true, !switching || rendered.length <= firstScreen);
  const displayed = complete ? rendered : rendered.slice(0, firstScreen);
  const close = () => setPanel(null);
  const sticky = (index: number, base = '') => ({
    className: [base, index < frozen ? 'is-frozen' : '', index === frozen - 1 ? 'is-frozen-last' : ''].filter(Boolean).join(' ') || undefined,
    style: index < frozen ? { left: offsets[index] } : undefined,
  });
  const widthFor = (id: string, width: number | null) => updateView(dbId, view.id, (v) => {
    const widths = { ...v.widths };
    if (width === null) delete widths[id];
    else widths[id] = width;
    return { ...v, widths };
  });
  const beginResize = (event: PointerEvent<HTMLSpanElement>, id: string, initial: number) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    const element = event.currentTarget;
    const { pointerId, clientX } = event;
    element.setPointerCapture(pointerId);
    let width = initial;
    const move = (e: globalThis.PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      width = Math.min(MAX_COLUMN_WIDTH, Math.max(MIN_COLUMN_WIDTH, initial + e.clientX - clientX));
      setResize({ id, width });
    };
    const finish = (e: globalThis.PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      element.removeEventListener('pointermove', move);
      element.removeEventListener('pointerup', finish);
      element.removeEventListener('pointercancel', finish);
      if (element.hasPointerCapture(pointerId)) element.releasePointerCapture(pointerId);
      setResize(null);
      if (e.type === 'pointerup') widthFor(id, width);
    };
    element.addEventListener('pointermove', move);
    element.addEventListener('pointerup', finish);
    element.addEventListener('pointercancel', finish);
  };
  const handle = (id: string, i: number) => editable && <span className="db-resize" role="separator" aria-orientation="vertical" aria-label={t('database.dragToResize')}
    onPointerDown={(e) => beginResize(e, id, widths[i]!)} onDoubleClick={(e) => { e.stopPropagation(); widthFor(id, null); }} />;
  const reorder = (event: PointerEvent<HTMLButtonElement>, id: string) => {
    const scroller = wrap.current!;
    const grid = table.current!;
    const items = [...grid.querySelectorAll<HTMLElement>('th[data-prop-id]')];
    let target: ShownAnchor | undefined;
    let frame = 0;
    let lastX = event.clientX;
    let velocity = 0;
    const mark = () => {
      const { beside, side } = dropGap(items, lastX, 'x');
      const propId = beside?.dataset.propId;
      if (!beside || propId === undefined) return;
      const box = beside.getBoundingClientRect();
      const gridBox = grid.getBoundingClientRect();
      target = { id: propId, side };
      setDrag({ id, left: (side === 'before' ? box.left : box.right) - gridBox.left, height: gridBox.height });
    };
    const scroll = () => {
      scroller.scrollLeft += velocity;
      mark();
      frame = requestAnimationFrame(scroll);
    };
    trackDrag(event, 'x', {
      start: () => setDrag({ id }),
      move: (x) => {
        lastX = x;
        mark();
        const bounds = scroller.getBoundingClientRect();
        const direction = x < bounds.left + EDGE_SCROLL ? -1 : x > bounds.right - EDGE_SCROLL ? 1 : 0;
        velocity = direction * MAX_SCROLL_STEP;
        if (velocity && !frame && scroller.scrollWidth > scroller.clientWidth) frame = requestAnimationFrame(scroll);
        else if (!velocity && frame) { cancelAnimationFrame(frame); frame = 0; }
      },
      end: (commit) => {
        if (frame) cancelAnimationFrame(frame);
        setDrag(null);
        if (commit && target && target.id !== id) moveViewProperty(dbId, view.id, id, target);
      },
    });
  };
  const onInserted = (id: string) => requestAnimationFrame(() => {
    const headers = table.current?.querySelectorAll<HTMLTableCellElement>('th[data-prop-id]');
    const header = headers && [...headers].find((th) => th.dataset.propId === id)?.querySelector('button');
    if (header) setPanel({ kind: 'property', id, anchor: header });
  });
  const calcMenu = panel?.kind === 'calc' ? panel : null;
  const currentProp = panel && 'id' in panel ? props.find((prop) => prop.id === panel.id) : undefined;
  const footer = (id: string, label: string) => {
    const cell = calcs[id];
    if (!editable && !cell) return <span className="db-calc" />;
    // the function's name stands before its value in muted text, so a count and an average are told apart
    const fn = view.calcs?.[id];
    return <button className={`db-calc${cell ? ' has-calc' : ''}${cell?.error ? ' is-error' : ''}`} type="button" disabled={!editable} aria-label={t('database.calcFor', { name: label })} title={cell?.error}
      onClick={(e) => setPanel({ kind: 'calc', id, anchor: e.currentTarget })}>{cell
        ? <>{fn && !cell.error && <span className="db-calc-name">{aggregateLabel(fn)}</span>} <span className="db-calc-value">{cell.error ? t('database.error') : cell.text}</span></>
        : <span className="db-calc-value">{t('database.calculate')}</span>}</button>;
  };
  return <><ScrollRow />
  <div className="db-scroll-frame" style={{ '--db-shade-start': `${pinned}px` } as CSSProperties}>
  <div className="db-table-wrap" ref={wrap} role="region" tabIndex={0} aria-label={view.name}
    style={{ scrollPaddingLeft: pinned }}>
    <WrapContext.Provider value={!!view.wrap}>
      <table ref={table} className={`db-table is-filled${view.wrap ? ' is-wrap' : ''}`} style={{ width: total + ADD_WIDTH }}>
        <colgroup>{widths.map((width, index) => <col key={index} style={{ width }} />)}<col /></colgroup>
        <thead><tr>
          <th scope="col" {...sticky(0, 'db-col-title')}>{name}{handle(TITLE_PROP, 0)}</th>
          {props.map((prop, i) => {
            const sort = view.sorts[0]?.prop === prop.id ? view.sorts[0].dir : null;
            return <th key={prop.id} scope="col" data-prop-id={prop.id} aria-sort={sort === 'asc' ? 'ascending' : sort === 'desc' ? 'descending' : undefined} {...sticky(i + 1, drag?.id === prop.id ? 'is-dragging' : '')}>
              <button className="db-header" type="button" title={prop.description || prop.name} onClick={editable ? (e) => setPanel({ kind: 'property', id: prop.id, anchor: e.currentTarget }) : undefined}
                onPointerDown={editable ? (e) => reorder(e, prop.id) : undefined}>{prop.name}
                {sort && <span className="db-sort-mark" role="img" aria-label={t(sort === 'asc' ? 'database.sortedAscending' : 'database.sortedDescending')}>{sort === 'asc' ? <ArrowUp size={12} /> : <ArrowDown size={12} />}</span>}
              </button>{handle(prop.id, i + 1)}
            </th>;
          })}
          <th scope="col" className="db-col-add">{editable && <button className="icon-button tiny" type="button" aria-label={t('page.addAProperty')} onClick={(e) => setPanel({ kind: 'add', anchor: e.currentTarget })}><Plus size={14} /></button>}</th>
        </tr></thead>
        <tbody aria-busy={!complete}>{displayed.map(({ row, node }) => {
          const title = row.title || untitled;
          const folded = collapsed.has(row.id);
          const titleCol = sticky(0, 'db-col-title');
          return <tr data-database-row-id={row.id} key={row.id} className={node?.cyclic ? 'db-cyclic' : undefined} title={node?.cyclic ? t('database.cyclicParent') : undefined}>
            <td {...titleCol}>
              <div className="db-title" title={title} style={node ? { paddingLeft: Math.min(8 + node.depth * 20, widths[0]! * 0.35) } : undefined}>
                {node && (node.children ? <button className="icon-button tiny db-fold" type="button" aria-expanded={!folded} aria-label={t(folded ? 'database.expandRow' : 'database.collapseRow', { title })} onClick={() => setCollapsed((old) => {
                  const next = new Set(old); if (old.has(row.id)) next.delete(row.id); else next.add(row.id); return next;
                })}>{folded ? <ChevronRight size={14} /> : <ChevronDown size={14} />}</button> : <span className="db-fold-space" />)}
                <RowPageIcon row={row} view={view} />
                <DraftInput className="db-title-input" label={name} type="text" placeholder={untitled} editable={editable} multiline={view.wrap} expand value={row.title}
                  onCommit={(title) => run({ type: 'page.rename', id: row.id, title, now: Date.now() })} />
                <button className="icon-button tiny db-open" type="button" aria-label={t('database.openTitle', { title })} title={t('common.open')} onClick={() => openPage(row.id)}><Maximize2 size={14} /></button>
              </div>
            </td>
            {props.map((prop, i) => <td key={prop.id} {...sticky(i + 1)}><TableInput dbId={dbId} prop={prop} row={row} editable={editable} expand /></td>)}<td />
          </tr>;
        })}</tbody>
        <tfoot><tr className="db-calc-row"><td>{footer(TITLE_PROP, name)}</td>{props.map((prop) => <td key={prop.id}>{footer(prop.id, prop.name)}</td>)}<td /></tr></tfoot>
      </table>
    </WrapContext.Provider>
    {drag?.left !== undefined && <div className="db-col-drop" style={{ left: drag.left, height: drag.height }} />}
    {editable && <NewRowButton dbId={dbId} onCreated={() => requestAnimationFrame(() => table.current?.tBodies[0]?.lastElementChild?.querySelector<HTMLElement>('.db-title-input')?.focus())} />}
    {editable && panel?.kind === 'add' && <Popover anchor={panel.anchor} onClose={close} label={t('database.newProperty')} className="db-panel"><NewProperty dbId={dbId} database={database} onDone={close} /></Popover>}
    {editable && panel?.kind === 'property' && currentProp && <PropertySettings key={currentProp.id} dbId={dbId} database={database} prop={currentProp} view={view} visible={props} anchor={panel.anchor} onClose={close} onFilter={onFilter} onInserted={onInserted} />}
    {editable && calcMenu && <Menu anchor={calcMenu.anchor} label={t('database.calcFor', { name: currentProp?.name ?? name })} onClose={close}
      entries={calcEntries(aggregateFunctions(currentProp ? resultType(currentProp) : 'title'), view.calcs?.[calcMenu.id] ?? null,
        (fn) => updateView(dbId, view.id, (v) => withCalc(v, calcMenu.id, fn)))} />}
  </div>
  </div></>;
}
