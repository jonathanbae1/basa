import { Eye, EyeOff, GripVertical, Plus } from 'lucide-react';
import { useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import { hiddenProps, shownProps, toggleShown, type ShownAnchor } from '../../../core/database';
import type { DatabaseDef, PageId, ViewDef } from '../../../core/model';
import { t } from '../../i18n';
import { propLabel } from '../../i18n/labels';
import { addColumnsFromPages, moveViewProperty, updateView } from './actions';
import { dropGap, trackDrag } from './drag';
import { Popover } from '../Popover';
import { NewProperty } from './PropertyValue';

export function PropertiesPanel({ dbId, database, view, editable, unclaimed, anchor, onClose }: { dbId: PageId; database: DatabaseDef; view: ViewDef; editable: boolean; unclaimed: string[]; anchor: HTMLElement; onClose: () => void }) {
  const shown = shownProps(database, view);
  const hidden = hiddenProps(database, view);
  const list = useRef<HTMLUListElement>(null);
  const [drag, setDrag] = useState<{ id: string; target?: ShownAnchor } | null>(null);
  const shownLabel = t('database.shownInView');
  const hiddenLabel = t('database.hiddenInView');
  const dragLabel = t('database.dragToReorder');
  const toggle = (id: string) => updateView(dbId, view.id, (current) => toggleShown(database, current, id));
  const dragFrom = (event: PointerEvent<HTMLButtonElement>, id: string) => {
    const items = [...list.current!.querySelectorAll<HTMLElement>('li[data-prop-id]')];
    let target: ShownAnchor | undefined;
    trackDrag(event, 'y', {
      start: () => setDrag({ id }),
      move: (_, y) => {
        const { beside, side } = dropGap(items, y, 'y');
        const next = beside?.dataset.propId;
        target = next ? { id: next, side } : undefined;
        setDrag({ id, target });
      },
      end: (commit) => { setDrag(null); if (commit && target && id !== target.id) moveViewProperty(dbId, view.id, id, target); },
    });
  };
  return <Popover anchor={anchor} onClose={onClose} className="db-panel" label={t('database.properties')}>
    <p className="db-panel-heading">{shownLabel}</p>
    <ul className="db-prop-list" aria-label={shownLabel} ref={list}>
      {shown.map((prop, i) => <li key={prop.id} data-prop-id={prop.id} className={drag?.id === prop.id ? 'is-dragging' : drag?.target?.id === prop.id ? `is-drop-${drag.target.side}` : undefined}>
        <button className="icon-button tiny db-prop-grip" type="button" aria-label={dragLabel} title={dragLabel} disabled={!editable} onPointerDown={(e) => dragFrom(e, prop.id)} onKeyDown={(e) => {
          if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
          e.preventDefault();
          const down = e.key === 'ArrowDown';
          const other = shown[i + (down ? 1 : -1)];
          if (other) moveViewProperty(dbId, view.id, prop.id, { id: other.id, side: down ? 'after' : 'before' });
        }}><GripVertical size={14} /></button>
        <span className="db-prop-name">{prop.name}</span><span className="muted small">{propLabel(prop.type)}</span>
        <button className="icon-button tiny" type="button" aria-label={t('database.hideProp', { name: prop.name })} disabled={!editable} onClick={() => toggle(prop.id)}><EyeOff size={14} /></button>
      </li>)}
    </ul>
    {hidden.length > 0 && <><p className="db-panel-heading">{hiddenLabel}</p><ul className="db-prop-list" aria-label={hiddenLabel}>
      {hidden.map((prop) => <li key={prop.id} data-hidden-prop-id={prop.id}><span className="db-prop-name">{prop.name}</span><span className="muted small">{propLabel(prop.type)}</span>
        <button className="icon-button tiny" type="button" disabled={!editable} aria-label={t('database.showProp', { name: prop.name })} onClick={() => toggle(prop.id)}><Eye size={14} /></button>
      </li>)}
    </ul></>}
    {editable && <NewProperty dbId={dbId} database={database} />}
    {unclaimed.length > 0 && <><p className="db-panel-heading">{t('database.inYourPages')}</p><ul className="db-prop-list">
      {unclaimed.map((key) => <li key={key}><span className="db-prop-name">{key}</span>
        <button className="icon-button tiny" type="button" disabled={!editable} aria-label={t('database.addColumnAria', { key })} title={t('database.addAsAColumn')} onClick={() => addColumnsFromPages(dbId, [key])}><Plus size={14} /></button>
      </li>)}
    </ul><button className="button small" type="button" disabled={!editable} onClick={() => addColumnsFromPages(dbId, unclaimed)}>{t('database.addAllAsColumns')}</button></>}
  </Popover>;
}
