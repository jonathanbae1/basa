import { ArrowDownUp, Ellipsis, Eye, Filter, Link2, Plus, Settings2, Unlink2, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { frozenCount, shownProps, TITLE_PROP } from '../../../core/database';
import type { DatabaseDef, PageId, PageMeta, ViewDef } from '../../../core/model';
import { unclaimedKeys } from '../../../core/properties';
import { t } from '../../i18n';
import { turnOn, updateView } from './actions';
import { ChartPanel } from './deferredViews';
import { FilterPanel } from './FilterPanel';
import { PropertiesPanel } from './PropertiesPanel';
import { Menu, type MenuEntry } from '../Menu';
import { Popover } from '../Popover';
import { BoardOptions, PageIconsSwitch, TimelinePanel, ViewField, ViewSwitch, type PanelProps } from './ViewPanels';

type SortRule = ViewDef['sorts'][number];

function SortPanel({ dbId, database, view, anchor, onClose }: PanelProps) {
  const write = (change: (sorts: SortRule[]) => SortRule[]) => updateView(dbId, view.id, (v) => ({ ...v, sorts: change(v.sorts) }));
  return <Popover anchor={anchor} onClose={onClose} className="db-panel" label={t('database.sorting')}>
    {view.sorts.length === 0 && <p className="muted small">{t('database.noSorts')}</p>}
    {view.sorts.map((sort, i) => <div className="db-rule" key={i}>
      <select className="text-input small" aria-label={t('database.sortBy')} value={sort.prop} onChange={(e) => write((rules) => rules.map((rule, j) => j === i ? { ...rule, prop: e.target.value } : rule))}>
        <option value={TITLE_PROP}>{t('database.name')}</option>
        {database.properties.map((prop) => <option value={prop.id} key={prop.id}>{prop.name}</option>)}
        <option value="created">{t('database.created')}</option><option value="updated">{t('database.edited')}</option>
      </select>
      <select className="text-input small" aria-label={t('database.direction')} value={sort.dir} onChange={(e) => write((rules) => rules.map((rule, j) => j === i ? { ...rule, dir: e.target.value as SortRule['dir'] } : rule))}>
        <option value="asc">{t('database.ascending')}</option><option value="desc">{t('database.descending')}</option>
      </select>
      <button className="icon-button tiny" type="button" aria-label={t('database.removeSort')} onClick={() => write((rules) => rules.filter((_, j) => i !== j))}><X size={14} /></button>
    </div>)}
    <button className="link-button" type="button" onClick={() => write((rules) => [...rules, { prop: TITLE_PROP, dir: 'asc' }])}><Plus size={14} /> {t('database.addASort')}</button>
  </Popover>;
}

function LayoutPanel(props: PanelProps) {
  const { dbId, database, view, anchor, onClose } = props;
  if (view.type === 'chart') return <ChartPanel {...props} />;
  if (view.type === 'timeline') return <TimelinePanel {...props} />;
  const columns = view.type === 'table' ? shownProps(database, view).length : 0;
  const groups = view.type === 'board' ? database.properties.filter((p) => p.type === 'select' || p.type === 'multiSelect' || p.type === 'checkbox') : [];
  const none = <option value="">{t('database.none')}</option>;
  return <Popover anchor={anchor} onClose={onClose} className="db-panel" label={t('slash.sections.layout')}>
    {view.type === 'table' && <ViewSwitch label={t('database.wrapCells')} on={!!view.wrap} toggle={() => updateView(dbId, view.id, (v) => {
      const { wrap, ...rest } = v;
      return wrap ? rest : { ...rest, wrap: true };
    })} />}
    {(view.type === 'table' || view.type === 'list') && <PageIconsSwitch dbId={dbId} view={view} />}
    {view.type === 'table' && <>
      <ViewField label={t('database.frozenColumns')} value={frozenCount(view, columns)} change={(value) => updateView(dbId, view.id, (v) => {
        const next = { ...v };
        if (Number(value)) next.frozen = Number(value);
        else delete next.frozen;
        return next;
      })}>
        <option value="0">{t('database.none')}</option><option value="1">{t('database.frozenName')}</option>
        {Array.from({ length: columns }, (_, i) => i + 2).map((count) => <option key={count} value={count}>{t('database.frozenUpTo', { count })}</option>)}
      </ViewField>
      {database.subItems && <ViewField label={t('database.subItemsView')} value={view.subItems ?? 'nested'} change={(subItems) => updateView(dbId, view.id, (v) => ({ ...v, subItems: subItems as 'nested' | 'flat' }))}>
        <option value="nested">{t('database.subItemsNested')}</option><option value="flat">{t('database.subItemsFlat')}</option>
      </ViewField>}
    </>}
    {view.type === 'board' && <>
      <ViewField label={t('database.groupCardsBy')} value={view.groupBy ?? ''} change={(id) => updateView(dbId, view.id, (v) => ({ ...v, groupBy: id || null }))}>{none}
        {groups.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>)}
      </ViewField>
      <ViewField label={t('database.subGroupBy')} value={view.subGroupBy ?? ''} change={(id) => updateView(dbId, view.id, (v) => {
        const next = { ...v };
        if (id) next.subGroupBy = id;
        else delete next.subGroupBy;
        return next;
      })}>{none}{groups.map((prop) => prop.id !== view.groupBy && <option key={prop.id} value={prop.id}>{prop.name}</option>)}</ViewField>
      <BoardOptions dbId={dbId} viewId={view.id} />
    </>}
    {view.type === 'calendar' && <ViewField label={t('database.placeRowsBy')} value={view.dateProp ?? ''} change={(id) => updateView(dbId, view.id, (v) => ({ ...v, dateProp: id || null }))}>{none}
      {database.properties.map((prop) => prop.type === 'date' && <option key={prop.id} value={prop.id}>{prop.name}</option>)}
    </ViewField>}
  </Popover>;
}

const LAYOUT_LABELS = ['database.group', 'database.date', 'database.viewChart', 'database.viewTimeline', 'slash.sections.layout'] as const;
type Tool = 'filter' | 'sort' | 'layout' | 'properties' | 'options';

export function Toolbar({ dbId, database, view, rows, editable, filterRequest }: { dbId: PageId; database: DatabaseDef; view: ViewDef; rows: PageMeta[]; editable: boolean; filterRequest: number }) {
  const [panel, setPanel] = useState<{ kind: Tool; anchor: HTMLButtonElement } | null>(null);
  const filter = useRef<HTMLButtonElement>(null);
  const lastRequest = useRef(filterRequest);
  useEffect(() => {
    if (lastRequest.current !== filterRequest && filter.current && editable) setPanel({ kind: 'filter', anchor: filter.current });
    lastRequest.current = filterRequest;
  }, [filterRequest, editable]);
  const toggle = (kind: Tool, anchor: HTMLButtonElement) => setPanel((current) => current?.kind === kind ? null : { kind, anchor });
  const close = () => setPanel(null);
  const index = ({ board: 0, calendar: 1, chart: 2, timeline: 3, gallery: 4, table: 4, list: 4 } as const)[view.type];
  const unused = view.type === 'gallery';
  const settings: MenuEntry[] = [];
  if (editable && !database.subItems) settings.push({ label: t('database.turnOnSubItems'), icon: Link2, onSelect: () => turnOn(dbId, 'subItems') });
  if (editable && !database.dependencies) settings.push({ label: t('database.turnOnDependencies'), icon: Unlink2, onSelect: () => turnOn(dbId, 'dependencies') });
  const options = t('database.databaseOptions');
  const panelProps = panel && { dbId, database, view, anchor: panel.anchor, onClose: close };
  // Each tool has an icon and a name. The name is visually hidden when the bar is narrow (database.css), so the title
  // carries it for the pointer as the content does for assistive technology.
  const filterName = t('database.filter');
  const sortName = t('database.sort');
  const layout = t(LAYOUT_LABELS[index]!);
  const properties = t('database.properties');
  return <div className="db-tools">
    <button ref={filter} className={`text-tool${view.filters.length ? ' is-active' : ''}`} type="button" title={filterName} disabled={!editable} onClick={(e) => toggle('filter', e.currentTarget)}><Filter size={13} /><span className="db-tool-text">{filterName}</span><span className="db-tool-count">{view.filters.length || ''}</span></button>
    <button className={`text-tool${view.sorts.length ? ' is-active' : ''}`} type="button" title={sortName} disabled={!editable} onClick={(e) => toggle('sort', e.currentTarget)}><ArrowDownUp size={13} /><span className="db-tool-text">{sortName}</span><span className="db-tool-count">{view.sorts.length || ''}</span></button>
    <button className={`text-tool${unused ? ' db-tool-unused' : ''}`} type="button" title={layout} disabled={!editable || unused} aria-hidden={unused || undefined} onClick={(e) => toggle('layout', e.currentTarget)}>
      <Settings2 size={13} /><span className="db-tool-label db-tool-text"><span>{layout}</span>{LAYOUT_LABELS.map((key) => <span key={key} aria-hidden="true" className="db-tool-spacer" data-label={t(key)} />)}</span>
    </button>
    <button className="text-tool" type="button" title={properties} onClick={(e) => toggle('properties', e.currentTarget)}><Eye size={13} /><span className="db-tool-text">{properties}</span></button>
    {settings.length > 0 && <button className="icon-button small" type="button" aria-label={options} onClick={(e) => toggle('options', e.currentTarget)}><Ellipsis size={14} /></button>}
    {panel && panelProps && (panel.kind === 'properties' ? <PropertiesPanel {...panelProps} editable={editable} unclaimed={unclaimedKeys(database, rows)} /> : editable && (
      panel.kind === 'filter' ? <FilterPanel {...panelProps} /> : panel.kind === 'sort' ? <SortPanel {...panelProps} /> : panel.kind === 'layout'
        ? <LayoutPanel {...panelProps} /> : <Menu anchor={panel.anchor} onClose={close} entries={settings} label={options} />
    ))}
  </div>;
}
