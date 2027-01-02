import { Check, Columns3, Pencil, Plus, X } from 'lucide-react';
import { useRef, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import { stringify } from 'yaml';
import { isTemplateComputed, readTemplateValues } from '../../core/database';
import type { DatabaseDef, PageId, PageMeta, PropDef } from '../../core/model';
import { displayTitle } from '../../core/model';
import { inferFrontmatterType } from '../../core/properties';
import { foldText } from '../../core/search';
import { RECURRENCE_KEYS } from '../../core/recurring';
import { tagColor } from '../../core/tags';
import { dateKey } from '../../core/daily';
import { MANAGED_KEYS, findKey } from '../../core/vault/frontmatter';
import { templateForOf } from '../../host/mirror';
import { toast } from '../../host/ui';
import { run, useWorkspace } from '../../host/workspace';
import { t } from '../i18n';
import { propLabel } from '../i18n/labels';
import { Combobox } from './Combobox';
import { Popover } from './Popover';
import { isTemplatePage } from './RepeatBar';
import { Menu } from './Menu';
import type { MenuEntry } from './Menu';
import { setPropertyType, usePropertyTypes } from '../propertyTypes';
import type { ChosenType } from '../propertyTypes';
import { addColumnsFromPages } from './database/actions';
import { DraftInput, formatDay, NewProperty, PropertyInput, RelationChips } from './database/PropertyValue';
import { DateField } from './DateField';
import { PropertySettings } from './database/PropertySettings';

type Extra = Record<string, unknown>;

// the types the menu of a key offers, in order; each is one of the types of a database property
type KeyType = 'text' | 'number' | 'select' | 'multiSelect' | 'date' | 'checkbox' | 'url';
const KEY_TYPES: readonly KeyType[] = ['text', 'number', 'select', 'multiSelect', 'date', 'checkbox', 'url'];
// the types that the vault remembers for a key; the others follow from the value
const REMEMBERED: readonly KeyType[] = ['select', 'url', 'text'];

const isPlainObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const isDay = (value: unknown): value is string => typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value);
const isLink = (value: unknown): value is string => typeof value === 'string' && /^\[\[.*\]\]$/s.test(value);
const isLinkList = (value: unknown): value is string[] =>
  Array.isArray(value) && value.length > 0 && value.every((item) => isLink(item));
const isWebLink = (value: unknown): value is string =>
  typeof value === 'string' && value !== '' && inferFrontmatterType([value]) === 'url';

// the type of a key that the vault has no choice for: what its value looks like
function impliedType(value: unknown): KeyType {
  switch (typeof value) {
    case 'boolean':
      return 'checkbox';
    case 'number':
      return 'number';
    default:
      return Array.isArray(value) ? 'multiSelect' : isDay(value) ? 'date' : isWebLink(value) ? 'url' : 'text';
  }
}

// the value of a key once it is edited as `type`
function convert(value: unknown, type: KeyType): unknown {
  const text = value === null || value === undefined ? '' : Array.isArray(value) ? value.join(', ') : String(value);
  if (type === 'text' || type === 'url') return text;
  if (type === 'select') return Array.isArray(value) ? (value[0] ?? '') : text;
  if (type === 'checkbox') return value === true || value === 'true';
  if (type === 'multiSelect') {
    if (Array.isArray(value)) return value;
    if (typeof value === 'string') return value.split(',').map((part) => part.trim()).filter((part) => part !== '');
    return value === null ? [] : [String(value)];
  }
  if (type === 'date') {
    if (isDay(value)) return value;
    const parsed = new Date(String(value));
    return dateKey(Number.isNaN(parsed.getTime()) ? new Date() : parsed);
  }
  const asNumber = Number(value);
  return Number.isFinite(asNumber) ? asNumber : 0;
}

// what a number field stores for its text: the number when the text is one that survives as a number, else the text
function numberOrText(text: string): number | string {
  const parsed = Number(text);
  const survives = text.trim() !== '' && Number.isFinite(parsed) && Math.abs(parsed) <= Number.MAX_SAFE_INTEGER && !Object.is(parsed, -0);
  return survives ? parsed : text;
}

// the picker for the values of a list key, or the one value of a select key: the values it has, each of which a click
// takes away, and a row that adds what was typed
const chipClass = (name: string, value: string) =>
  name.toLowerCase() === 'tags' ? 'chip tag-chip' : `chip color-${tagColor(value)}`;

function ValuePicker({
  name,
  values,
  multiple,
  anchor,
  onChange,
  onClose,
}: {
  name: string;
  values: string[];
  multiple: boolean;
  anchor: HTMLElement;
  onChange: (next: string[]) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState('');
  const typed = draft.trim();
  const found = values.filter((value) => value.toLowerCase().includes(typed.toLowerCase()));
  const addable = typed !== '' && !values.includes(typed);
  const toggle = (value: string) => onChange(values.filter((item) => item !== value));
  const add = () => {
    onChange(multiple ? [...values, typed] : [typed]);
    setDraft('');
  };
  const first = () => {
    const existing = found[0];
    if (existing !== undefined) toggle(existing);
    else if (addable) add();
  };
  return (
    <Combobox<string>
      anchor={anchor} onClose={onClose} label={t('database.chooseAria', { name })} className="option-picker"
      inputLabel={t('database.option')} placeholder={values.length === 0 ? t('database.createOption') : t('database.findOrCreateOption')}
      query={draft} onQuery={setDraft}
      items={found} itemKey={(value) => value} itemLabel={(value) => value}
      isSelected={() => true} onToggle={toggle} onEnter={first}
      renderItem={(value) => (
        <>
          <span className={chipClass(name, value)}>{value}</span>
          <Check className="option-check" size={14} strokeWidth={2} />
        </>
      )}
      listClassName="option-list" itemClassName="option-row"
      after={addable ? (
        <div className="option-after">
          <button type="button" className="option-row" onClick={add}>
            <Plus size={14} strokeWidth={2} />
            {t('database.create')}
            <span className={chipClass(name, typed)}>{typed}</span>
          </button>
        </div>
      ) : null}
    />
  );
}

const Chips = ({ name, items }: { name: string; items: string[] }) =>
  items.length === 0 ? (
    <span className="prop-empty">{t('database.empty')}</span>
  ) : (
    <>
      {items.map((item, index) => (
        <span key={index} className={chipClass(name, item)}>
          {item}
        </span>
      ))}
    </>
  );

// the control for the value of a key of the page that no database property holds
function ExtraValue({
  page,
  name,
  editable,
  chosen,
}: {
  page: PageMeta;
  name: string;
  editable: boolean;
  chosen: ChosenType | undefined;
}) {
  const value = page.extra[name];
  const label = t('properties.valueOf', { key: name, title: displayTitle(page) });
  const [picker, setPicker] = useState<HTMLElement | null>(null);
  const [editingLink, setEditingLink] = useState(false);
  const write = (next: unknown) => run({ type: 'page.setFields', id: page.id, extra: { ...page.extra, [name]: next }, now: Date.now() });

  if (isPlainObject(value)) {
    return (
      <code className="prop-yaml" title={t('properties.editAsMarkdownHint')}>
        {stringify(value).trim()}
      </code>
    );
  }
  if (isLink(value) || isLinkList(value)) {
    const targets = (Array.isArray(value) ? value : [value]).map((link) => link.slice(2, -2));
    return (
      <span className="prop-select prop-links" role="button" tabIndex={0} aria-label={label}>
        <RelationChips targets={targets} />
      </span>
    );
  }
  const chipsOf = (): string[] => (Array.isArray(value) ? value.map(String) : value === null || value === '' || value === undefined ? [] : [String(value)]);
  if (Array.isArray(value) || (chosen === 'select' && !isDay(value) && typeof value !== 'boolean' && typeof value !== 'number')) {
    const multiple = Array.isArray(value);
    return (
      <>
        <button type="button" className="prop-select" aria-label={label} disabled={!editable} onClick={(event) => setPicker(event.currentTarget)}>
          <Chips name={name} items={chipsOf()} />
        </button>
        {picker && (
          <ValuePicker
            name={name}
            values={chipsOf()}
            multiple={multiple}
            anchor={picker}
            onChange={(next) => write(multiple ? next : (next[0] ?? ''))}
            onClose={() => setPicker(null)}
          />
        )}
      </>
    );
  }
  if (typeof value === 'boolean') {
    return <input className="prop-checkbox" type="checkbox" aria-label={label} checked={value} disabled={!editable} onChange={() => write(!value)} />;
  }
  if (typeof value === 'number') {
    return (
      <DraftInput
        type="number"
        className="prop-input"
        label={label}
        value={String(value)}
        editable={editable}
        placeholder={editable ? t('database.empty') : ''}
        onCommit={(text) => write(numberOrText(text))}
      />
    );
  }
  if (isDay(value)) {
    return <DateField label={label} day={value} display={formatDay(value)} editable={editable} onPick={write} onClear={() => write('')} />;
  }
  if (typeof value === 'string' && value !== '' && !editingLink && (chosen === 'url' || (chosen === undefined && isWebLink(value)))) {
    return (
      <span className="prop-url">
        <a href={value}>{value.replace(/^https?:\/\//, '')}</a>
        {editable && (
          <button type="button" className="icon-button tiny" aria-label={t('properties.editLink')} title={t('properties.editLink')} onClick={() => setEditingLink(true)}>
            <Pencil size={12} strokeWidth={2} />
          </button>
        )}
      </span>
    );
  }
  return (
    <DraftInput
      className="prop-input"
      type="text"
      label={label}
      value={value === null || value === undefined ? '' : String(value)}
      editable={editable}
      placeholder={editable ? t('database.empty') : ''}
      onCommit={write}
      onDone={editingLink ? () => setEditingLink(false) : undefined}
    />
  );
}

// when a recording started, in milliseconds: the meeting list reads it to order the notes
const MEETING_STARTED_KEY = 'meetingStartedMs';

// the keys of the page's frontmatter that are not shown beside the values: the start time of a meeting note, those a
// template of repeating pages keeps for the scheduler, and on a template of a database, the keys that are properties
// and the link to the database
function hiddenKeys(page: PageMeta, repeating: boolean, shownAsProperties: Extra | null): Set<string> {
  const hidden = new Set<string>([MEETING_STARTED_KEY]);
  if (repeating) {
    for (const name of RECURRENCE_KEYS) {
      const key = findKey(page.extra, name);
      if (key !== undefined) hidden.add(key);
    }
  }
  if (shownAsProperties) {
    for (const key of Object.keys(page.extra)) if (!(key in shownAsProperties) || key === 'templateFor') hidden.add(key);
  }
  return hidden;
}

// The properties under the title of a page: the values of the database a row belongs to, the keys of the frontmatter
// that no property holds, and the way to add one.
// a small icon button at the end of a row
function RowAction({ label, hint, onClick, children }: { label: string; hint: string; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" title={hint} aria-label={label} className="icon-button tiny" onClick={onClick}>
      {children}
    </button>
  );
}

interface PagePropertiesProps {
  page: PageMeta;
  editable: boolean;
  database: { id: PageId; database: DatabaseDef } | null;
  adding: boolean;
  onAdded: () => void;
}

export function PageProperties({ page, database, editable, adding, onAdded }: PagePropertiesProps) {
  const state = useWorkspace();
  const types = usePropertyTypes();
  const [typeMenu, setTypeMenu] = useState<{ name: string; anchor: HTMLElement } | null>(null);
  const [panel, setPanel] = useState<{ prop: PropDef; anchor: HTMLElement } | null>(null);
  const [newColumn, setNewColumn] = useState<HTMLElement | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const nameField = useRef<HTMLInputElement>(null);

  const isTemplateOfDatabase = database !== null && templateForOf(page) === database.id;
  const templateValues = isTemplateOfDatabase ? readTemplateValues(database.database, page.extra) : null;
  const rowProps: PropDef[] = !database
    ? []
    : templateValues
      ? templateValues.database.properties.filter((prop) => !isTemplateComputed(prop))
      : database.database.properties;
  const row: PageMeta = templateValues ? { ...page, properties: templateValues.properties } : page;

  const hidden = hiddenKeys(page, isTemplatePage(state, page), templateValues ? templateValues.extra : null);
  const extraNames = Object.keys(page.extra).filter((key) => !hidden.has(key));
  const showForm = adding || formOpen;
  if (rowProps.length === 0 && extraNames.length === 0 && !showForm && !(editable && database)) return null;

  const writeExtra = (extra: Extra) => run({ type: 'page.setFields', id: page.id, extra, now: Date.now() });
  const removeKey = (name: string) => {
    const { [name]: _gone, ...rest } = page.extra;
    writeExtra(rest);
  };

  const changeType = (name: string, to: KeyType) => {
    if (writeExtra({ ...page.extra, [name]: convert(page.extra[name], to) }).ok) {
      void setPropertyType(name, REMEMBERED.includes(to) ? (to as ChosenType) : null);
    }
  };

  const typeEntries = (name: string): MenuEntry[] => {
    const current: KeyType = types[name] ?? impliedType(page.extra[name]);
    return [
      { heading: t('properties.type') },
      ...KEY_TYPES.map((type) => ({
        label: propLabel(type),
        checked: type === current,
        onSelect: () => {
          if (type !== current) changeType(name, type);
        },
      })),
      { separator: true },
      { label: t('properties.remove'), danger: true, onSelect: () => removeKey(name) },
    ];
  };

  const addKey = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = (nameField.current?.value ?? '').trim();
    if (name === '') return;
    if (MANAGED_KEYS.has(name)) {
      toast(t('toasts.propNameUsed', { name }), { tone: 'error' });
      return;
    }
    const lower = foldText(name);
    const taken = findKey(page.extra, name) !== undefined || (database?.database.properties.some((prop) => foldText(prop.name) === lower) ?? false);
    if (taken) {
      toast(t('toasts.pageHasProp', { name }), { tone: 'error' });
      return;
    }
    if (writeExtra({ ...page.extra, [name]: '' }).ok) {
      setFormOpen(false);
      onAdded();
    }
  };

  const closeForm = () => {
    setFormOpen(false);
    onAdded();
  };

  return (
    <section aria-label={t('properties.properties')} className="row-props">
      {database &&
        rowProps.map((prop) => (
          <div key={prop.id} className="row-prop">
            {editable ? (
              <button
                title={t('properties.editProperty')}
                type="button"
                onClick={(event) => setPanel({ anchor: event.currentTarget, prop })}
                className="row-prop-name row-prop-button"
              >
                {prop.name}
              </button>
            ) : (
              <span className="row-prop-name">{prop.name}</span>
            )}
            <span className="row-prop-value">
              <PropertyInput row={row} prop={prop} dbId={database.id} editable={editable} />
            </span>
          </div>
        ))}
      {extraNames.map((name) => (
        <div key={name} className="row-prop is-extra">
          {editable ? (
            <button type="button" className="row-prop-name row-prop-button" title={name} onClick={(event) => setTypeMenu({ name, anchor: event.currentTarget })}>
              {name}
            </button>
          ) : (
            <span className="row-prop-name" title={name}>
              {name}
            </span>
          )}
          <span className="row-prop-value">
            <ExtraValue page={page} name={name} editable={editable} chosen={types[name]} />
          </span>
          {editable && (
            <span className="row-prop-actions">
              {database && (
                <RowAction
                  label={t('properties.makeColumnAria', { key: name })}
                  hint={t('properties.makeColumn')}
                  onClick={() => addColumnsFromPages(database.id, [name])}
                >
                  <Columns3 size={13} strokeWidth={2} />
                </RowAction>
              )}
              <RowAction label={t('properties.removeAria', { key: name })} hint={t('properties.remove')} onClick={() => removeKey(name)}>
                <X size={13} strokeWidth={2} />
              </RowAction>
            </span>
          )}
        </div>
      ))}
      {showForm ? (
        <form onSubmit={addKey} className="row-prop row-prop-new">
          <input
            autoFocus
            ref={nameField}
            name="name"
            aria-label={t('page.newPropertyNameAria')}
            placeholder={t('page.propertyNamePlaceholder')}
            className="prop-input row-prop-name-input"
            onBlur={(event) => event.currentTarget.value.trim() === '' && closeForm()}
            onKeyDown={(event) => event.key === 'Escape' && closeForm()}
          />
          <span className="muted small">{t('page.pressEnterToAdd')}</span>
        </form>
      ) : (
        editable && (
          <button
            type="button"
            onClick={(event) => (database ? setNewColumn(event.currentTarget) : setFormOpen(true))}
            className="link-button row-prop-add"
          >
            <Plus size={13} strokeWidth={2} />
            {t('page.addAProperty')}
          </button>
        )
      )}
      {typeMenu && (
        <Menu anchor={typeMenu.anchor} entries={typeEntries(typeMenu.name)} onClose={() => setTypeMenu(null)} placement="bottom-start" label={t('properties.editProperty')} />
      )}
      {panel && database && (
        <PropertySettings dbId={database.id} database={database.database} prop={panel.prop} anchor={panel.anchor} onClose={() => setPanel(null)} />
      )}
      {newColumn && database && (
        <Popover anchor={newColumn} onClose={() => setNewColumn(null)} label={t('properties.newProperty')} className="db-panel">
          <NewProperty dbId={database.id} database={database.database} onDone={() => setNewColumn(null)} />
        </Popover>
      )}
    </section>
  );
}
