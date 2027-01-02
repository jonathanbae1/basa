import { NumberField } from '@base-ui/react/number-field';
import { Check, Link2, Pencil, Plus, X } from 'lucide-react';
import { useContext, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react';
import { formatValue, isComputedProp, isReverseRelation, linksOf, PICKER_TYPES, resolveRelation, reverseRows, rowsOf } from '../../../core/database';
import type { CellValue } from '../../../core/database';
import { parseDateKey } from '../../../core/daily';
import { parseWikiLink } from '../../../core/markdown/parse';
import { COLORS, type ColorName, type DatabaseDef, type PageId, type PageMeta, type PropDef, type PropType, type PropValue } from '../../../core/model';
import { findPagesByTitle, foldText, resolveLinkTarget } from '../../../core/search';
import { reservedPropertyName } from '../../../core/vault/pageFile';
import { openExternal } from '../../../host/desktop';
import { newId } from '../../../host/files';
import { openPage } from '../../../host/router';
import { toast } from '../../../host/ui';
import { stepProperties, useWorkspace } from '../../../host/workspace';
import { dateLocale, t } from '../../i18n';
import { propLabel } from '../../i18n/labels';
import { PageIcon } from '../PageIcon';
import { Combobox } from '../Combobox';
import { DateField } from '../DateField';
import { Select } from '../Select';
import { CellEditor, isTruncated } from './CellEditor';
import { insertProperty, isFormulaError, runPropertyButton, setOptionValue, setRelationLink, setReverseLink, setValue, useCellValue, WrapContext } from './actions';

export function chipColor(color: string | null | undefined): ColorName {
  return COLORS.find((item) => item === color) ?? 'gray';
}

export function Chip({ option }: { option: { name: string; color: string | null | undefined } }) {
  return <span className={`chip color-${chipColor(option.color)}`}>{option.name}</span>;
}

export function ProgressBar({ value, max = 100 }: { value: number; max?: number }) {
  const share = Math.round(Math.max(0, Math.min(100, max > 0 ? value / max * 100 : 0)));
  return <span className="prop-progress" title={`${value} / ${max}`}><span className="prop-progress-track"><span className="prop-progress-fill" style={{ width: `${share}%` }} /></span><span className="prop-progress-label">{share}%</span></span>;
}

export function FormulaError({ message }: { message: string }) {
  return <span className="prop-error" title={message}>{t('database.error')}: {message}</span>;
}

const checkedIds = (value: PropValue) => Array.isArray(value) ? value : typeof value === 'string' && value !== '' ? [value] : [];
const EMPTY_DATABASE: DatabaseDef = { properties: [], views: [] };

export function formatDay(key: string): string {
  const date = parseDateKey(key);
  return date ? date.toLocaleDateString(dateLocale(), { year: 'numeric', month: 'short', day: 'numeric' }) : key;
}

export const isDateRange = (value: string) => value.includes('/');
export const dateStart = (value: string) => isDateRange(value) ? value.slice(0, value.indexOf('/')) : value;

export function formatDate(prop: PropDef, value: string): string {
  return value.split('/').map((day) => prop.dateFormat ? formatValue(prop, day) : formatDay(day)).join(' → ');
}

export const hasNumberFormat = (prop: PropDef): boolean => !!(prop.numberFormat && prop.numberFormat !== 'number') || prop.decimals !== undefined;

function Chips({ prop, selected }: { prop: PropDef; selected: string[] }) {
  return selected.map((id) => {
    const option = prop.options.find((item) => item.id === id);
    return option ? <Chip key={id} option={option} /> : null;
  });
}

// whether the value shows anything: a card or a labelled property leaves out what it would show empty
export function hasDisplay(prop: PropDef, value: CellValue): boolean {
  if (value === null || value === '') return false;
  if (isFormulaError(value)) return true;
  if (prop.type === 'select' || prop.type === 'multiSelect') return checkedIds(value).some((id) => prop.options.some((option) => option.id === id));
  if (prop.type === 'relation') return linksOf(value).length > 0;
  if (prop.type === 'checkbox' || (prop.type === 'formula' && prop.result === 'checkbox')) return value === true;
  return true;
}

// a link as a short label: the domain, then the last part of the path with its #fragment, as `github.com/…/GUIDE.md#3-setup`.
// The query and a trailing slash are left out; text that is not a web address stays as it is. `tail` is the part worth
// keeping when the chip is too narrow for all of it
export function urlChipParts(text: string): { lead: string; tail: string } {
  const raw = text.trim();
  const web = /^https?:\/\//i.test(raw);
  if (!web && /^[a-z][a-z0-9+.-]*:(?!\d+(\/|$))/i.test(raw)) return { lead: '', tail: raw };
  let url: URL;
  try {
    url = new URL(web ? raw : `https://${raw}`);
  } catch {
    return { lead: '', tail: raw };
  }
  const decode = (part: string) => { try { return decodeURIComponent(part); } catch { return part; } };
  const segments = url.pathname.split('/').filter(Boolean).map(decode);
  const host = url.host.replace(/^www\./, '');
  const fragment = url.hash.length > 1 ? `#${decode(url.hash.slice(1))}` : '';
  if (segments.length === 0) return fragment ? { lead: host, tail: fragment } : { lead: '', tail: host };
  return { lead: `${host}/${segments.length > 1 ? '…/' : ''}`, tail: `${segments.at(-1)}${fragment}` };
}

export const urlChipLabel = (text: string): string => { const { lead, tail } = urlChipParts(text); return lead + tail; };

// whether a chip with this much room (net of its icon and padding) shows the domain: the whole of it and at least `minTail` of the
// end of the address, or none of it. The domain is never cut, and only the end of the address is ever shortened
export const showsDomain = (room: number, lead: number, tail: number, minTail: number): boolean => room >= lead + Math.min(tail, minTail);

// the characters of the last part a chip must show beside the domain, and one more for the ellipsis that cuts it
const MIN_TAIL_CHARS = 12;
// measures the text of those characters; a range over them would be as narrow as the chip lets the tail be
let ruler: CanvasRenderingContext2D | undefined;

// one observer for every chip on the screen, each watching the element that bounds it (a card, a table cell)
const watched = new Map<Element, Set<() => void>>();
let observer: ResizeObserver | undefined;

function watch(element: Element, measure: () => void): () => void {
  observer ??= new ResizeObserver((entries) => entries.forEach((entry) => watched.get(entry.target)?.forEach((fn) => fn())));
  let listeners = watched.get(element);
  if (!listeners) {
    listeners = new Set();
    watched.set(element, listeners);
    observer.observe(element);
  }
  listeners.add(measure);
  return () => {
    listeners.delete(measure);
    if (listeners.size === 0) {
      watched.delete(element);
      observer?.unobserve(element);
    }
  };
}

// the link of a url property as a chip: the full address is its tooltip, and it opens outside the app. The domain shows
// when the card or cell is wide enough for it and for the start of the last part of the address (`showsDomain`)
export function UrlChip({ url }: { url: string }) {
  const { lead, tail } = urlChipParts(url);
  const chip = useRef<HTMLSpanElement>(null);
  const [domain, setDomain] = useState(true);
  useLayoutEffect(() => {
    const element = chip.current;
    const bound = element?.closest('.db-card, td, li') ?? element?.parentElement?.parentElement;
    if (!element || !bound || !lead) return;
    const measure = () => {
      const text = element.querySelector<HTMLElement>('.url-chip-text')!;
      const leadWidth = element.querySelector<HTMLElement>('.url-chip-lead')!.scrollWidth;
      const tailElement = element.querySelector<HTMLElement>('.url-chip-tail')!;
      const tailWidth = tailElement.scrollWidth;
      const style = getComputedStyle(bound);
      ruler ??= document.createElement('canvas').getContext('2d')!;
      ruler.font = getComputedStyle(tailElement).font;
      let room = bound.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - (element.clientWidth - text.clientWidth);
      // the property's name before the chip, or the edit button after it
      const parent = element.parentElement!;
      if (parent.matches('.db-card-prop, .prop-url')) {
        const inset = getComputedStyle(parent);
        room -= parseFloat(inset.paddingLeft) + parseFloat(inset.paddingRight);
        for (const sibling of parent.children) if (sibling !== element) room -= sibling.getBoundingClientRect().width + 4;
      }
      setDomain(showsDomain(room, leadWidth, tailWidth, ruler.measureText(tail.slice(0, MIN_TAIL_CHARS + 1)).width));
    };
    return watch(bound, measure);
  }, [lead, tail]);
  const open = (event: { stopPropagation(): void }) => { event.stopPropagation(); openExternal(url); };
  return <span ref={chip} role="link" tabIndex={0} className="url-chip" title={url} onClick={open}
    onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); open(e); } }}>
    <Link2 size={12} aria-hidden="true" />
    <span className="url-chip-text">{lead && <span className={`url-chip-lead${domain ? '' : ' is-off'}`} aria-hidden={domain ? undefined : true}>{lead}</span>}<span className="url-chip-tail">{tail}</span></span>
  </span>;
}

export function PropertyDisplay({ prop, value }: { prop: PropDef; value: CellValue }) {
  if (!hasDisplay(prop, value)) return null;
  if (isFormulaError(value)) return <FormulaError message={value.error} />;
  if (prop.type === 'id') return <span className="prop-text prop-id">{formatValue(prop, value)}</span>;
  if (prop.type === 'url' && typeof value === 'string') return <UrlChip url={value} />;
  if (prop.type === 'select' || prop.type === 'multiSelect') return <Chips prop={prop} selected={checkedIds(value)} />;
  if (prop.type === 'relation') return <RelationChips targets={linksOf(value)} prop={prop} />;
  if (prop.type === 'checkbox' || (prop.type === 'formula' && prop.result === 'checkbox')) return value === true ? <span className="prop-check"><Check size={14} />{prop.name}</span> : null;
  if (prop.type === 'number' && prop.display === 'bar' && typeof value === 'number') return <ProgressBar value={value} max={prop.max} />;
  return <span className="prop-text">{prop.type === 'date' && typeof value === 'string' ? formatDate(prop, value) : formatValue(prop, value)}</span>;
}

// the text of a number field is shown as the plain number it holds, in the user's locale: no thousands separators, no cut at three decimals
const NUMBER_FORMAT = { useGrouping: false, maximumFractionDigits: 20 } as const;

// the number a text stands for, or none
const asNumber = (text: string): number | null => (text.trim() === '' || !Number.isFinite(Number(text)) ? null : Number(text));

export function DraftInput({ type, label, value, multiline, editable, onCommit, placeholder, className, autoFocus, onDone, style, expand }: {
  type: 'text' | 'number' | 'url'; label: string; value: string; multiline?: boolean; editable: boolean;
  onCommit(text: string): void; placeholder?: string; className?: string; autoFocus?: boolean; onDone?(): void; style?: CSSProperties;
  // a text of a table cell: it is edited in an editor that opens over the cell and grows with the text
  expand?: boolean;
}) {
  const [source, setSource] = useState(value);
  const [draft, setDraft] = useState(value);
  const [open, setOpen] = useState<[number, number] | null>(null);
  const [truncated, setTruncated] = useState(false);
  const focused = useRef(false);
  // a pointer that is down on the field: the editor opens when it is released, where the caret was put
  const pointer = useRef(false);
  // the field was given the focus back by the editor that closed: it does not open the editor again
  const quiet = useRef(false);
  const editing = useRef(false);
  const field = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
  const grows = !!expand && type === 'text';
  if (source !== value) { setSource(value); setDraft(value); }
  useLayoutEffect(() => {
    const element = field.current;
    if (element && multiline && !CSS.supports('field-sizing', 'content')) {
      element.style.height = 'auto';
      // the border is not part of the scroll height
      if (element.scrollHeight) element.style.height = `${element.scrollHeight + element.offsetHeight - element.clientHeight}px`;
    }
    if (element && grows) setTruncated(isTruncated(element));
  }, [draft, multiline, grows]);
  useLayoutEffect(() => {
    const element = field.current;
    if (!element || !grows || typeof ResizeObserver === 'undefined') return;
    return watch(element, () => setTruncated(isTruncated(element)));
  }, [grows, multiline]);
  const commit = (text: string) => {
    setDraft(value);
    if (text !== value) onCommit(text);
    onDone?.();
  };
  const close = (refocus: boolean) => {
    editing.current = false;
    setOpen(null);
    if (refocus) { quiet.current = true; field.current?.focus({ preventScroll: true }); }
  };
  const begin = (from: number, to: number) => {
    const element = field.current;
    // a text that fits is not opened for reading
    if (editing.current || !element || (!editable && !isTruncated(element))) return;
    editing.current = true;
    focused.current = false;
    setOpen([from, to]);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    // the key that confirms a composition is not a key of the field: it is `isComposing` in most engines and, in WebKit,
    // reported after the composition has ended with the key code 229
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      event.stopPropagation();
      if (draft !== value) setDraft(value);
      else if (editable) stepProperties(event.shiftKey ? 'redo' : 'undo');
    } else if (event.key === 'Enter' || event.key === 'Escape') {
      if (!editable && !open) return;
      event.preventDefault();
      event.stopPropagation();
      if (editable && event.key === 'Enter') commit(event.currentTarget.value);
      else if (editable) { setDraft(value); onDone?.(); }
      if (open) close(true);
    }
  };
  const common = {
    className: truncated ? `${className ?? ''} is-truncated` : className, title: truncated ? draft : undefined, tabIndex: open ? -1 : undefined, 'aria-label': label, placeholder, autoFocus, readOnly: !editable, value: draft, onKeyDown, style,
    onChange: (event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => setDraft(event.target.value),
    onFocus: () => {
      focused.current = true;
      // reached with the keyboard, the field opens its editor at once and selects the text, as a tab stop of a form does
      if (grows && !pointer.current && !quiet.current) begin(0, draft.length);
      quiet.current = false;
    },
    onBlur: (event: React.FocusEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      const wasFocused = focused.current;
      focused.current = false;
      pointer.current = false;
      if (editable && wasFocused) commit(event.currentTarget.value);
    },
    ...(grows ? {
      onPointerDown: () => { pointer.current = true; },
      onClick: (event: React.MouseEvent<HTMLInputElement | HTMLTextAreaElement>) => {
        pointer.current = false;
        begin(event.currentTarget.selectionStart ?? draft.length, event.currentTarget.selectionEnd ?? draft.length);
      },
    } : {}),
  };
  if (type === 'number') {
    // Base UI's number field takes the keys, the wheel and a paste, and keeps the text the person typed in the field, which
    // is what is committed, as it was with the browser's own number input; the number it shows is the stored one
    const { value: _text, onChange: _typed, ...input } = common;
    return (
      <NumberField.Root className="number-field" value={asNumber(value)} readOnly={!editable} format={NUMBER_FORMAT}>
        <NumberField.Input {...input} />
      </NumberField.Root>
    );
  }
  return <>
    {multiline ? <textarea {...common} rows={1} ref={field} /> : <input {...common} type={type} ref={field} />}
    {open && field.current && <CellEditor
      field={field.current} value={draft} label={label} placeholder={placeholder} multiline={!!multiline} readOnly={!editable} selection={open}
      onChange={setDraft} onKeyDown={onKeyDown}
      onBlur={(text) => { if (!editing.current) return; editing.current = false; setOpen(null); if (editable) commit(text); }} />}
  </>;
}

export function RelationChips({ targets, prop }: { targets: string[]; prop?: PropDef }) {
  const state = useWorkspace();
  return targets.map((target, index) => {
    const result = prop && !isReverseRelation(prop) ? resolveRelation(state, prop, target) : null;
    const text = target.startsWith('[[') && target.endsWith(']]') ? parseWikiLink(target.slice(2, -2), false).target : target;
    const id = result ? (result.status === 'page' ? result.id : null) : state.pages[text]?.id ?? resolveLinkTarget(state, text);
    const page = id ? state.pages[id] : undefined;
    const ambiguous = result?.status === 'ambiguous';
    const label = page ? t('database.openTitle', { title: page.title }) : t(ambiguous ? 'database.relationAmbiguous' : 'database.doesNotExist', { target });
    return <span key={`${index}:${target}`} role="link" tabIndex={0} className={`relation-chip${page ? '' : ' is-missing'}${ambiguous ? ' is-ambiguous' : ''}`} data-page-id={page?.id} title={label}
      onClick={page ? (e) => { e.stopPropagation(); openPage(page.id); } : undefined}
      onKeyDown={page ? (e) => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); openPage(page.id); } } : undefined}>
      {page && <PageIcon page={page} />}{page ? page.title : target}
    </span>;
  });
}

// `expand`: the cell is a cell of a table, whose text opens in an editor over the cell
interface CellProps { dbId: PageId; prop: PropDef; row: PageMeta; editable: boolean; expand?: boolean }

function OptionCell({ dbId, prop, row, editable, label, value }: CellProps & { label: string; value: PropValue }) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const [query, setQuery] = useState('');
  const multi = prop.type === 'multiSelect';
  const selected = checkedIds(value);
  const text = query.trim();
  const needle = foldText(text);
  const exact = prop.options.find((option) => option.name.toLowerCase() === text.toLowerCase());
  const close = () => { setAnchor(null); setQuery(''); };
  const pick = (id: string) => {
    const on = selected.includes(id);
    const next = on ? selected.filter((item) => item !== id) : [...selected, id];
    setValue(row.id, prop.id, multi ? (next.length ? next : null) : on ? null : id);
    if (!multi) close();
    else setQuery('');
  };
  const create = () => {
    if (!text) return;
    if (exact) { pick(exact.id); return; }
    if (setOptionValue(dbId, row.id, prop.id, text, selected, multi)) {
      if (multi) setQuery('');
      else close();
    }
  };
  return <>
    <button className="prop-select" type="button" aria-label={label} disabled={!editable} onClick={(e) => setAnchor(e.currentTarget)}>
      {selected.some((id) => prop.options.some((o) => o.id === id)) ? <Chips prop={prop} selected={selected} /> : <span className="prop-empty">{t('database.empty')}</span>}
    </button>
    {anchor && editable && <Combobox<PropDef['options'][number]>
      anchor={anchor} onClose={close} label={t('database.chooseAria', { name: prop.name })} className="option-picker"
      inputLabel={t('database.option')} placeholder={t('database.findOrCreateOption')} query={query} onQuery={setQuery}
      items={prop.options.filter((option) => foldText(option.name).includes(needle))} itemKey={(option) => option.id} itemLabel={(option) => option.name}
      isSelected={(option) => selected.includes(option.id)} onToggle={(option) => pick(option.id)} onEnter={create}
      renderItem={(option) => <><Chip option={option} />{selected.includes(option.id) && <Check className="option-check" size={14} />}</>}
      listClassName="option-list" itemClassName="option-row"
      after={(text && !exact) || selected.length > 0 ? <div className="option-after">
        {text && !exact && <button className="option-row" type="button" onClick={create}><Plus size={14} />{t('database.create')}<Chip option={{ name: text, color: 'gray' }} /></button>}
        {selected.length > 0 && <button className="option-row muted" type="button" onClick={() => {
          setValue(row.id, prop.id, null);
          if (!multi) close();
        }}><X size={14} />{t('database.clear')}</button>}
      </div> : null} />}
  </>;
}

function RelationCell({ dbId, prop, row, editable, label, value }: CellProps & { label: string; value: PropValue }) {
  const state = useWorkspace();
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const [query, setQuery] = useState('');
  const reverse = isReverseRelation(prop);
  const source = prop.relation?.database;
  const forward = reverse && source ? state.pages[source]?.database?.properties.find((p) => p.id === prop.relation?.reverseOf) : undefined;
  const backwards = reverse && forward && source ? reverseRows(state, source, forward, row.id) : null;
  const links = backwards ? backwards.map((page) => page.id) : linksOf(value);
  const search = t('database.searchPages');
  const needle = foldText(query.trim());
  const constrained = source && (source === dbId && (prop.id === state.pages[dbId]?.database?.subItems || forward?.id === state.pages[dbId]?.database?.subItems));
  const candidates = anchor ? (source ? rowsOf(state, source) : findPagesByTitle(state, query)).filter((page) => !(constrained && page.id === row.id) && foldText(page.title).includes(needle)) : [];
  const selected = new Set<PageId>();
  if (anchor) for (const link of links) {
    if (reverse) selected.add(link);
    else {
      const result = resolveRelation(state, prop, link);
      if (result.status === 'page') selected.add(result.id);
    }
  }
  return <>
    <button className="prop-select" type="button" aria-label={label} disabled={!editable} onClick={(e) => setAnchor(e.currentTarget)}>
      {links.length ? <RelationChips targets={links} prop={prop} /> : <span className="prop-empty">{t('database.empty')}</span>}
    </button>
    {anchor && editable && <Combobox<PageMeta>
      anchor={anchor} onClose={() => { setAnchor(null); setQuery(''); }} label={t('database.relate', { title: row.title })} className="db-panel relation-picker"
      inputLabel={search} placeholder={search} query={query} onQuery={setQuery}
      items={candidates} itemKey={(page) => page.id} itemLabel={(page) => page.title}
      isSelected={(page) => selected.has(page.id)}
      onToggle={(page) => {
        const accepted = reverse ? setReverseLink(row.id, prop, page.id, !selected.has(page.id)) : setRelationLink(dbId, row.id, prop, page.id, !selected.has(page.id));
        if (accepted) setQuery('');
      }}
      renderItem={(page) => <><PageIcon page={page} /><span>{page.title || t('page.untitled')}</span>{selected.has(page.id) && <Check className="option-check" size={14} />}</>}
      empty={<p className="muted small">{t('database.noPagesMatch')}</p>}
      listClassName="relation-list" itemClassName="relation-option" />}
  </>;
}

export function PropertyInput(props: CellProps) {
  const { dbId, row, prop, editable, expand } = props;
  const state = useWorkspace();
  const database = state.pages[dbId]?.database ?? EMPTY_DATABASE;
  const value = useCellValue(database, prop, row);
  const wrap = useContext(WrapContext);
  const [active, setActive] = useState(false);
  const label = t('properties.valueOf', { key: prop.name, title: row.title || t('page.untitled') });
  const text = isFormulaError(value) || value === null ? '' : String(value);
  const write = (next: PropValue) => setValue(row.id, prop.id, next);
  if (prop.type === 'button') {
    const name = typeof prop.button?.label === 'string' ? prop.button.label : prop.name;
    return <button className="button small prop-button" type="button" disabled={!editable || !prop.button} title={!prop.button ? t('database.buttonInvalid') : undefined} aria-label={t('database.runButton', { name, title: row.title })} onClick={() => void runPropertyButton(dbId, prop, row.id, editable)}>{name}</button>;
  }
  if (prop.type === 'relation') return <RelationCell {...props} label={label} value={isFormulaError(value) ? null : value} />;
  if (prop.type === 'id') return <span className="prop-computed" aria-label={label}><PropertyDisplay prop={prop} value={value} /></span>;
  if (isComputedProp(prop)) return <span className="prop-computed" aria-label={label}>
    {isFormulaError(value) ? <FormulaError message={value.error} /> : prop.type === 'formula' && prop.result === 'checkbox'
      ? <input className="prop-checkbox" aria-label={label} type="checkbox" disabled readOnly checked={value === true} />
      : <span className="prop-text">{formatValue(prop, value)}</span>}
  </span>;
  if (prop.type === 'select' || prop.type === 'multiSelect') return <OptionCell {...props} label={label} value={isFormulaError(value) ? null : value} />;
  if (prop.type === 'checkbox') return <input className="prop-checkbox" aria-label={label} type="checkbox" disabled={!editable} checked={value === true} onChange={(e) => write(e.target.checked)} />;
  if (prop.type === 'date') return <DateField label={label} day={dateStart(text)} display={text ? formatDate(prop, text) : ''} editable={editable} onPick={write} onClear={() => write(null)} />;
  const number = prop.type === 'number';
  if (number && prop.display !== 'bar' && text && hasNumberFormat(prop) && !active) return <button className="prop-date-text" type="button" aria-label={label} disabled={!editable} onClick={() => setActive(true)}>{formatValue(prop, value as PropValue)}</button>;
  const input = <DraftInput type={number ? 'number' : prop.type === 'url' ? 'url' : 'text'} label={label} value={text} editable={editable} multiline={wrap && !number} expand={expand} className="prop-input" placeholder={editable ? t('database.empty') : ''}
    autoFocus={active} onDone={active ? () => setActive(false) : undefined} onCommit={(next) => write(number ? (next !== '' && Number.isFinite(Number(next)) ? Number(next) : null) : next || null)} />;
  if (prop.type === 'url' && text && !active) return <span className="prop-url"><UrlChip url={text} />{editable && <button className="icon-button tiny" type="button" aria-label={t('properties.editLink')} title={t('properties.editLink')} onClick={() => setActive(true)}><Pencil size={12} strokeWidth={2} /></button>}</span>;
  if (prop.type === 'url') return <span className="prop-url">{input}</span>;
  if (number && prop.display === 'bar') return <span className="prop-progress-edit">{typeof value === 'number' && <ProgressBar value={value} max={prop.max} />}{input}</span>;
  return input;
}

export function NewProperty({ dbId, database, onDone }: { dbId: PageId; database: DatabaseDef; onDone?: () => void }) {
  const [name, setName] = useState('');
  const [type, setType] = useState<PropType>('text');
  const [prefix, setPrefix] = useState('');
  return <form className="db-rule" onSubmit={(e) => {
    e.preventDefault();
    const clean = name.trim();
    if (!clean) return;
    if (reservedPropertyName(clean) || database.properties.some((prop) => prop.name.toLowerCase() === clean.toLowerCase())) {
      toast(t('toasts.propNameDuplicate', { name: clean }), { tone: 'error' });
      return;
    }
    const prop: PropDef = { id: newId(), name: clean, type, options: [] };
    if (type === 'id' && prefix.trim()) prop.prefix = prefix.trim();
    if (insertProperty(dbId, prop, { id: '', side: 'after' })) {
      setName('');
      setPrefix('');
      onDone?.();
    }
  }}>
    <input className="text-input small" aria-label={t('page.newPropertyNameAria')} placeholder={t('database.newProperty')} value={name} onChange={(e) => setName(e.target.value)} />
    <Select label={t('database.type')} value={type} options={PICKER_TYPES.map((item) => ({ value: item, label: propLabel(item) }))} onChange={setType} />
    {type === 'id' && <input className="text-input small" aria-label={t('database.idPrefix')} placeholder={t('database.idPrefix')} value={prefix} onChange={(e) => setPrefix(e.target.value)} />}
    <button className="button small" type="submit" disabled={!name.trim()}>{t('common.add')}</button>
  </form>;
}
