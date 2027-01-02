import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, EyeOff, Filter, Plus, Trash2 } from 'lucide-react';
import { convertValue, filterOpsFor, freeName, optionsFromValues, PICKER_TYPES, planDatabaseSet, resultType, rowsOf, toggleShown } from '../../../core/database';
import { COLORS, type DatabaseDef, type PageId, type PropDef, type PropType, type ViewDef } from '../../../core/model';
import { reservedPropertyName } from '../../../core/vault/pageFile';
import type { Command } from '../../../host/EditorHost';
import { newId } from '../../../host/files';
import { getMirror } from '../../../host/mirror';
import { toast } from '../../../host/ui';
import { runAll } from '../../../host/workspace';
import { t } from '../../i18n';
import { colorLabel, propLabel } from '../../i18n/labels';
import { Popover } from '../Popover';
import { Select } from '../Select';
import { insertProperty, moveViewProperty, removeProperty, updateProp, updateView } from './actions';
import { ButtonFields, DateFormatField, FormulaEditor, NumberFormatField, RelationFields, RollupFields, showsDates, showsNumbers } from './PropertyFormat';
import { chipColor, DraftInput } from './PropertyValue';

function changeType(dbId: PageId, id: string, type: PropType) {
  const state = getMirror();
  const database = state.pages[dbId]?.database;
  const prop = database?.properties.find((item) => item.id === id);
  if (!database || !prop || prop.type === type) return;
  const rows = rowsOf(state, dbId);
  const values = rows.map((row) => row.properties[id] ?? null);
  const options = type === 'select' || type === 'multiSelect' ? optionsFromValues(prop, values, newId) : [];
  const next: PropDef = { id, name: prop.name, type, options };
  if (prop.description) next.description = prop.description;
  const now = Date.now();
  const plan = planDatabaseSet(state, dbId, { ...database, properties: database.properties.map((item) => item.id === id ? next : item) }, [], newId, now);
  if (!plan || !('commands' in plan)) return;
  const commands = plan.commands as Command[];
  // The database assigns IDs during the schema change; don't overwrite them with converted values.
  if (type !== 'id') rows.forEach((row, index) => commands.push({ type: 'page.setProperties', id: row.id, values: { [id]: convertValue(prop, next, values[index]!) }, now }));
  runAll(commands);
}

export function PropertySettings({ dbId, database, prop, view, visible, anchor, onClose, onFilter, onInserted }: {
  dbId: PageId; database: DatabaseDef; prop: PropDef; view?: ViewDef; visible?: PropDef[];
  anchor: HTMLElement; onClose(): void; onFilter?(): void; onInserted?(id: string): void;
}) {
  const update = (change: (current: PropDef) => PropDef) => updateProp(dbId, prop.id, change);
  const index = visible?.findIndex((item) => item.id === prop.id) ?? -1;
  const insert = (side: 'before' | 'after') => {
    const id = newId();
    const name = freeName(database, t('database.untitledProperty'));
    if (insertProperty(dbId, { id, name, type: 'text', options: [] }, { id: prop.id, side }, view?.id)) {
      onClose();
      onInserted?.(id);
    }
  };
  const move = (side: 'before' | 'after') => {
    if (!view) return;
    const other = visible?.[index + (side === 'before' ? -1 : 1)];
    if (other && moveViewProperty(dbId, view.id, prop.id, { id: other.id, side })) onClose();
  };
  return <Popover anchor={anchor} onClose={onClose} className="db-panel" label={t('database.propertyAria', { name: prop.name })}>
    <label className="field"><span>{t('database.name')}</span><DraftInput type="text" className="text-input small" label={t('page.propertyNamePlaceholder')} placeholder={t('database.empty')} value={prop.name} editable onCommit={(text) => {
      const name = text.trim();
      if (!name || reservedPropertyName(name) || database.properties.some((item) => item.id !== prop.id && item.name.toLowerCase() === name.toLowerCase())) {
        toast(t('toasts.propNameEmptyOrUsed'), { tone: 'error' });
      } else if (name !== prop.name) update((item) => ({ ...item, name }));
    }} /></label>
    <div className="field"><span>{t('database.type')}</span>
      <Select label={t('database.type')} value={prop.type} options={PICKER_TYPES.map((type) => ({ value: type, label: propLabel(type) }))} onChange={(type) => changeType(dbId, prop.id, type)} />
    </div>
    <label className="field"><span>{t('database.description')}</span><DraftInput type="text" multiline className="text-input small" label={t('database.propertyDescription')} placeholder={t('database.addDescription')} value={prop.description ?? ''} editable onCommit={(text) => {
      const description = text.trim();
      if (description === (prop.description ?? '')) return;
      update((item) => { const next = { ...item }; if (description) next.description = description; else delete next.description; return next; });
    }} /></label>
    {prop.type === 'id' && <label className="field"><span>{t('database.idPrefix')}</span>
      <DraftInput type="text" className="text-input small" label={t('database.idPrefix')} value={prop.prefix ?? ''} editable onCommit={(text) => {
        const prefix = text.trim();
        if (prefix !== (prop.prefix ?? '')) update((item) => ({ ...item, prefix: prefix || undefined }));
      }} />
    </label>}
    {prop.type === 'formula' && <FormulaEditor dbId={dbId} database={database} prop={prop} />}
    {showsDates(prop) && <DateFormatField dbId={dbId} prop={prop} />}
    {showsNumbers(prop) && <NumberFormatField dbId={dbId} prop={prop} />}
    {prop.type === 'number' && <>
      <div className="field"><span>{t('database.showAs')}</span><div className="segmented" role="radiogroup" aria-label={t('database.showAs')}>
        {(['number', 'bar'] as const).map((variant) => {
          const on = (prop.display ?? 'number') === variant;
          return <button type="button" role="radio" key={variant} className={on ? 'is-active' : undefined} aria-checked={on} onClick={() => update((item) => {
            const next = { ...item };
            if (variant === 'bar') next.display = 'bar';
            else { delete next.display; delete next.max; }
            return next;
          })}>{t(variant === 'bar' ? 'database.progressBar' : 'database.typeNumber')}</button>;
        })}
      </div></div>
      {prop.display === 'bar' && <label className="field-inline"><span>{t('database.outOf')}</span><DraftInput type="number" className="text-input small" label={t('database.outOf')} editable value={String(prop.max ?? 100)} onCommit={(text) => {
        const max = Number(text);
        if (Number.isFinite(max) && max > 0) update((item) => ({ ...item, max }));
      }} /></label>}
    </>}
    {prop.type === 'relation' && <RelationFields dbId={dbId} prop={prop} />}
    {prop.type === 'rollup' && <RollupFields dbId={dbId} database={database} prop={prop} />}
    {prop.type === 'button' && <ButtonFields dbId={dbId} database={database} prop={prop} />}
    {(prop.type === 'select' || prop.type === 'multiSelect') && prop.options.length > 0 && <ul className="db-prop-list">
      {prop.options.map((option) => <li key={option.id}>
        <DraftInput label={t('database.optionName')} type="text" className="text-input small" placeholder={t('database.empty')} value={option.name} editable onCommit={(text) => {
          const name = text.trim();
          if (name) update((item) => ({ ...item, options: item.options.map((o) => o.id === option.id ? { ...o, name } : o) }));
        }} />
        <Select label={t('editor.colour')} value={chipColor(option.color)} options={COLORS.map((color) => ({ value: color, label: colorLabel(color) }))} onChange={(color) => update((item) => ({ ...item, options: item.options.map((o) => o.id === option.id ? { ...o, color } : o) }))} />
        <button className="icon-button tiny" type="button" aria-label={t('database.deleteOptionAria', { name: option.name })} onClick={() => update((item) => ({ ...item, options: item.options.filter((o) => o.id !== option.id) }))}><Trash2 size={14} /></button>
      </li>)}
    </ul>}
    <div className="popover-actions">
      {view && visible && <>
        <button className="button small" type="button" onClick={() => { updateView(dbId, view.id, (v) => ({ ...v, sorts: [{ prop: prop.id, dir: 'asc' }] })); onClose(); }}><ArrowUp size={14} /> {t('database.sortAscending')}</button>
        <button className="button small" type="button" onClick={() => { updateView(dbId, view.id, (v) => ({ ...v, sorts: [{ prop: prop.id, dir: 'desc' }] })); onClose(); }}><ArrowDown size={14} /> {t('database.sortDescending')}</button>
        {onFilter && filterOpsFor(resultType(prop)).length > 0 && <button className="button small" type="button" onClick={() => {
          const op = filterOpsFor(resultType(prop))[0]!;
          updateView(dbId, view.id, (v) => ({ ...v, filters: [...v.filters, { id: newId(), prop: prop.id, op, value: null }] }));
          onClose(); onFilter();
        }}><Filter size={14} /> {t('database.filterBy')}</button>}
        <button className="button small" type="button" onClick={() => insert('before')}><Plus size={14} /> {t('database.insertLeft')}</button>
        <button className="button small" type="button" onClick={() => insert('after')}><Plus size={14} /> {t('database.insertRight')}</button>
        <button className="button small" type="button" disabled={index <= 0} onClick={() => move('before')}><ArrowLeft size={14} /> {t('database.moveLeft')}</button>
        <button className="button small" type="button" disabled={index >= visible.length - 1} onClick={() => move('after')}><ArrowRight size={14} /> {t('database.moveRight')}</button>
        <button className="button small" type="button" onClick={() => { updateView(dbId, view.id, (v) => toggleShown(database, v, prop.id)); onClose(); }}><EyeOff size={14} /> {t('database.hide')}</button>
      </>}
      <button className="button small danger" type="button" onClick={() => { if (removeProperty(dbId, prop.id)) onClose(); }}><Trash2 size={14} /> {t('common.delete')}</button>
    </div>
  </Popover>;
}
