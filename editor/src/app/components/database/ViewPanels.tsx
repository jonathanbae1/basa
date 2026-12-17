import type { ReactNode } from 'react';
import { DEFAULT_ZOOM, ZOOMS } from '../../../core/database';
import type { DatabaseDef, PageId, ViewDef } from '../../../core/model';
import { t, type TranslationKey } from '../../i18n';
import { Popover } from '../Popover';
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

export const ZOOM_LABELS: Record<typeof ZOOMS[number], TranslationKey> = {
  day: 'database.zoomDay', week: 'database.zoomWeek', month: 'database.zoomMonth', quarter: 'database.zoomQuarter', year: 'database.zoomYear',
};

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
