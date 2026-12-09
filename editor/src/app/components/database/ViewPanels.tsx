import type { ReactNode } from 'react';
import { aggregateFunctions, DEFAULT_ZOOM, newView, resultType, TITLE_PROP, ZOOMS } from '../../../core/database';
import type { AggregateFunction, ChartDef, DatabaseDef, PageId, PropDef, ViewDef } from '../../../core/model';
import { t, type TranslationKey } from '../../i18n';
import { Popover } from '../Popover';
import { aggregateLabel } from './PropertyFormat';
import { updateView } from './actions';
import { CARD_SIZES, useViewPrefs } from './viewPrefs';

export interface PanelProps { dbId: PageId; database: DatabaseDef; view: ViewDef; anchor: HTMLElement; onClose: () => void }

export function ViewSwitch({ label, on, toggle }: { label: string; on: boolean; toggle(): void }) {
  return <div className="field-inline"><span>{label}</span><button type="button" className={`switch${on ? ' is-on' : ''}`} role="switch" aria-checked={on} aria-label={label} onClick={toggle}><span className="switch-thumb" /></button></div>;
}

export function ViewField({ label, value, change, children }: { label: string; value: string | number; change(value: string): void; children: ReactNode }) {
  return <label className="field"><span>{label}</span><select className="text-input small" value={value} onChange={(e) => change(e.target.value)}>{children}</select></label>;
}

export function PageIconsSwitch({ dbId, view }: { dbId: PageId; view: ViewDef }) {
  return <ViewSwitch label={t('database.showPageIcons')} on={!!view.pageIcons} toggle={() => updateView(dbId, view.id, (old) => {
    const { pageIcons, ...rest } = old;
    return pageIcons ? rest : { ...rest, pageIcons: true };
  })} />;
}

const SIZE_LABELS = { small: 'database.cardSmall', medium: 'database.cardMedium', large: 'database.cardLarge' } as const;

// the board choices FORMAT has no key for; they are kept on this device (viewPrefs.ts), not in the page
export function BoardOptions({ dbId, viewId }: { dbId: PageId; viewId: string }) {
  const [prefs, set] = useViewPrefs(dbId, viewId);
  const size = t('database.cardSize');
  return <>
    <div className="field"><span>{size}</span><div className="segmented" role="radiogroup" aria-label={size}>
      {CARD_SIZES.map((option) => {
        const on = prefs.cardSize === option;
        return <button key={option} type="button" role="radio" aria-checked={on} className={on ? 'is-active' : undefined} onClick={() => set({ cardSize: option })}>{t(SIZE_LABELS[option])}</button>;
      })}
    </div></div>
    <ViewSwitch label={t('database.showPropertyNames')} on={prefs.propertyNames} toggle={() => set({ propertyNames: !prefs.propertyNames })} />
    <ViewSwitch label={t('database.hideEmptyGroups')} on={prefs.hideEmptyGroups} toggle={() => set({ hideEmptyGroups: !prefs.hideEmptyGroups })} />
    <p className="muted small">{t('database.thisDeviceOnly')}</p>
  </>;
}

export const defaultChart = (database: DatabaseDef, viewId: string): ChartDef => newView('chart', database, () => viewId).chart!;

export function chartFunctions(prop: PropDef): AggregateFunction[] {
  return aggregateFunctions(resultType(prop)).filter((fn) => fn !== 'showOriginal' && fn !== 'earliest' && fn !== 'latest');
}

const KINDS = { bar: 'database.chartBar', column: 'database.chartColumn', line: 'database.chartLine', donut: 'database.chartDonut' } as const;
const ZOOM_LABELS: Record<typeof ZOOMS[number], TranslationKey> = {
  day: 'database.zoomDay', week: 'database.zoomWeek', month: 'database.zoomMonth', quarter: 'database.zoomQuarter', year: 'database.zoomYear',
};

export function ChartPanel({ dbId, database, view, anchor, onClose }: PanelProps) {
  const chart = view.chart ?? defaultChart(database, view.id);
  const property = database.properties.find((prop) => prop.id === chart.y.property);
  const patch = (change: Partial<ChartDef>) => updateView(dbId, view.id, (v) => ({ ...v, chart: { ...(v.chart ?? chart), ...change } }));
  return <Popover anchor={anchor} onClose={onClose} label={t('database.chartSettings')} className="db-panel">
    <ViewField label={t('database.chartKind')} value={chart.kind} change={(kind) => patch({ kind: kind as ChartDef['kind'] })}>
      {Object.entries(KINDS).map(([kind, label]) => <option key={kind} value={kind}>{t(label)}</option>)}
    </ViewField>
    <ViewField label={t('database.chartX')} value={chart.x} change={(x) => patch({ x })}>
      <option value={TITLE_PROP}>{t('database.name')}</option>{database.properties.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>)}
    </ViewField>
    <ViewField label={t('database.chartY')} value={chart.y.property ?? ''} change={(id) => {
      const found = database.properties.find((prop) => prop.id === id);
      const functions = found ? chartFunctions(found) : [];
      const fn = chart.y.property && functions.includes(chart.y.function) ? chart.y.function
        : functions.includes('sum') ? 'sum' : functions[0] ?? 'countAll';
      patch({ y: found ? { property: id, function: fn } : { function: 'countAll' } });
    }}><option value="">{t('database.chartCountRows')}</option>{database.properties.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>)}</ViewField>
    {property && <ViewField label={t('database.chartCalculation')} value={chart.y.function} change={(fn) => patch({ y: { ...chart.y, function: fn as AggregateFunction } })}>
      {chartFunctions(property).map((fn) => <option key={fn} value={fn}>{aggregateLabel(fn)}</option>)}
    </ViewField>}
    <ViewField label={t('database.chartSort')} value={chart.sort ?? 'x'} change={(sort) => patch({ sort: sort as ChartDef['sort'] })}>
      <option value="x">{t('database.chartSortX')}</option><option value="value">{t('database.chartSortValue')}</option>
    </ViewField>
    <ViewSwitch label={t('database.chartHideEmpty')} on={!!chart.hideEmpty} toggle={() => patch({ hideEmpty: !chart.hideEmpty })} />
  </Popover>;
}

export function TimelinePanel({ dbId, database, view, anchor, onClose }: PanelProps) {
  const dates = database.properties.filter((prop) => prop.type === 'date' || prop.type === 'created' || prop.type === 'edited' ||
    (prop.type === 'formula' && prop.result === 'date'));
  return <Popover anchor={anchor} onClose={onClose} label={t('database.timelineSettings')} className="db-panel">
    <PageIconsSwitch dbId={dbId} view={view} />
    <ViewField label={t('database.timelineStart')} value={view.dateProp ?? ''} change={(id) => updateView(dbId, view.id, (v) => ({ ...v, dateProp: id || null }))}>
      <option value="">{t('database.none')}</option>{dates.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>)}
    </ViewField>
    <ViewField label={t('database.timelineEnd')} value={view.endProp ?? ''} change={(id) => updateView(dbId, view.id, (v) => {
      const next = { ...v };
      if (id) next.endProp = id;
      else delete next.endProp;
      return next;
    })}>
      <option value="">{t('database.none')}</option>{dates.map((prop) => prop.id !== view.dateProp && <option key={prop.id} value={prop.id}>{prop.name}</option>)}
    </ViewField>
    <ViewField label={t('database.zoom')} value={view.zoom ?? DEFAULT_ZOOM} change={(zoom) => updateView(dbId, view.id, (v) => ({ ...v, zoom: zoom as NonNullable<ViewDef['zoom']> }))}>
      {ZOOMS.map((zoom) => <option key={zoom} value={zoom}>{t(ZOOM_LABELS[zoom])}</option>)}
    </ViewField>
  </Popover>;
}
