import { Plus, X } from 'lucide-react';
import { filterOpsFor, resultType, TITLE_PROP } from '../../../core/database';
import type { DatabaseDef, FilterOp, FilterRule, PageId, PropType, RelativeDate, ViewDef } from '../../../core/model';
import { newId } from '../../../host/files';
import { t } from '../../i18n';
import { filterLabel, relativeLabel } from '../../i18n/labels';
import { DateField } from '../DateField';
import { Popover } from '../Popover';
import { updateView } from './actions';
import { formatDay } from './PropertyValue';

export const RELATIVE_DATES: RelativeDate[] = ['today', 'tomorrow', 'yesterday', 'weekAgo', 'weekAhead', 'monthAgo', 'monthAhead'];
export type ValueKind = 'select' | 'date' | 'number' | 'text';
export type FilterType = PropType | 'title';

export function filterType(database: DatabaseDef, propId: string): FilterType {
  const prop = database.properties.find((item) => item.id === propId);
  return prop ? resultType(prop) : 'title';
}

export function valueKind(type: FilterType): ValueKind {
  if (type === 'select' || type === 'multiSelect') return 'select';
  if (type === 'date' || type === 'created' || type === 'edited') return 'date';
  return type === 'number' ? 'number' : 'text';
}

export const needsValue = (op: FilterOp) => op !== 'empty' && op !== 'notEmpty' && op !== 'checked' && op !== 'unchecked';

export function patchRule(rule: FilterRule, patch: Partial<FilterRule>): FilterRule {
  const next = { ...rule, ...patch };
  if (next.relative === undefined) delete next.relative;
  return next;
}

export function FilterPanel({ dbId, database, view, anchor, onClose }: { dbId: PageId; database: DatabaseDef; view: ViewDef; anchor: HTMLElement; onClose: () => void }) {
  const { filters } = view;
  const match = t('database.matchRows');
  const update = (change: (current: ViewDef) => ViewDef) => updateView(dbId, view.id, change);
  const revise = (id: string, patch: Partial<FilterRule>) => update((v) => ({ ...v, filters: v.filters.map((r) => r.id === id ? patchRule(r, patch) : r) }));
  return <Popover className="db-panel" anchor={anchor} onClose={onClose} label={t('database.filters')}>
    {filters.length === 0 && <p className="muted small">{t('database.noFilters')}</p>}
    {filters.length > 1 && <div className="field"><span>{match}</span><div className="segmented" role="radiogroup" aria-label={match}>
      {(['and', 'or'] as const).map((mode) => {
        const active = (view.filterMode ?? 'and') === mode;
        return <button key={mode} type="button" role="radio" aria-checked={active} className={active ? 'is-active' : undefined} onClick={() => update((v) => ({ ...v, filterMode: mode }))}>{t(mode === 'and' ? 'database.allOf' : 'database.anyOf')}</button>;
      })}
    </div></div>}
    {filters.map((rule) => {
      const type = filterType(database, rule.prop);
      const kind = valueKind(type);
      const ops = filterOpsFor(type);
      const options = database.properties.find((prop) => prop.id === rule.prop)?.options ?? [];
      const patch = (change: Partial<FilterRule>) => revise(rule.id, change);
      const label = t('database.value');
      return <div className="db-rule" key={rule.id}>
        <select className="text-input small" aria-label={t('database.property')} value={rule.prop} onChange={(event) => {
          const prop = event.target.value;
          patch({ prop, op: filterOpsFor(filterType(database, prop))[0] ?? 'contains', value: null, relative: undefined });
        }}><option value={TITLE_PROP}>{t('database.name')}</option>{database.properties.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>)}</select>
        <select className="text-input small" aria-label={t('database.condition')} value={rule.op} onChange={(event) => patch({ op: event.target.value as FilterOp })}>
          {ops.map((op) => <option key={op} value={op}>{filterLabel(op, kind)}</option>)}
        </select>
        {needsValue(rule.op) && kind === 'date' && <select className="text-input small" aria-label={t('database.dateKind')} value={rule.relative ?? 'exact'} onChange={(event) => {
          const relative = event.target.value;
          patch({ relative: relative === 'exact' ? undefined : relative as RelativeDate, value: null });
        }}><option value="exact">{t('database.exactDate')}</option>{RELATIVE_DATES.map((date) => <option key={date} value={date}>{relativeLabel(date)}</option>)}</select>}
        {needsValue(rule.op) && !rule.relative && (kind === 'select'
          ? <select className="text-input small" aria-label={label} value={String(rule.value ?? '')} onChange={(e) => patch({ value: e.target.value || null })}>
            <option value="">{t('database.choose')}</option>{options.map((option) => <option key={option.id} value={option.id}>{option.name}</option>)}
          </select>
          : kind === 'date'
            ? <DateField className="text-input small filter-date" label={label} day={String(rule.value ?? '')} display={rule.value ? formatDay(String(rule.value)) : ''} placeholder={t('database.choose')} editable
              onPick={(day) => patch({ value: day || null })} onClear={() => patch({ value: null })} />
            : <input className="text-input small" type={kind} aria-label={label} value={String(rule.value ?? '')} onChange={(e) => {
              const text = e.target.value;
              patch({ value: kind === 'number' ? (text ? Number(text) : null) : text });
            }} />)}
        <button className="icon-button tiny" type="button" aria-label={t('database.removeFilter')} onClick={() => update((v) => ({ ...v, filters: v.filters.filter((item) => item.id !== rule.id) }))}><X size={14} /></button>
      </div>;
    })}
    <button className="link-button" type="button" onClick={() => update((v) => ({ ...v, filters: [...v.filters, { id: newId(), prop: TITLE_PROP, op: 'contains', value: '' }] }))}><Plus size={14} /> {t('database.addAFilter')}</button>
  </Popover>;
}
