import { useEffect, useRef, useState } from 'react';
import { dateKey } from '../../../core/daily';
import { aggregateFunctions, checkFormula, formatValue, isComputedProp, isReverseRelation, resultType, reverseOfProp } from '../../../core/database';
import { displayTitle } from '../../../core/model';
import type { AggregateFunction, DatabaseDef, NumberFormat, PageId, PropDef } from '../../../core/model';
import { findPagesByTitle } from '../../../core/search';
import { getState, pathOf, useWorkspace } from '../../../host/workspace';
import { toast } from '../../../host/ui';
import { parseButton } from '../../buttons/executor';
import type { ButtonDef } from '../../buttons/executor';
import { buttonEditor } from '../../editor/ButtonEditor';
import { Select } from '../Select';
import { removeProperty, setReverseShown, updateProp } from './actions';
import { t, tp } from '../../i18n';
import type { TranslationKey } from '../../i18n';

export const DATE_FORMATS = ['MMM d', 'MMM d, YYYY', 'YYYY-MM-DD', 'MM/DD/YYYY', 'DD/MM/YYYY', 'd MMM YYYY'];
export const FORMULA_RESULTS = ['text', 'number', 'checkbox', 'date'] as const;
type FormulaResult = (typeof FORMULA_RESULTS)[number];
const RESULT_LABELS: Record<FormulaResult, TranslationKey> = {
  text: 'database.resultText',
  number: 'database.resultNumber',
  checkbox: 'database.resultCheckbox',
  date: 'database.resultDate',
};

// a property whose values are days or moments, so a date format applies to them
export const showsDates = (prop: PropDef): boolean =>
  prop.type === 'date' || prop.type === 'created' || prop.type === 'edited' || (prop.type === 'formula' && prop.result === 'date');

// the expression of a formula property. it is checked as it is typed; the property is saved when the field
// loses focus or Enter is pressed, and only while the expression is valid, so a half-typed one never lands
export function FormulaEditor({ dbId, database, prop }: { dbId: PageId; database: DatabaseDef; prop: PropDef }) {
  const [draft, setDraft] = useState<string | null>(null);
  const text = draft ?? prop.formula ?? '';
  const checked = text.trim() ? checkFormula(text, database) : { ok: true as const };
  const error = 'error' in checked ? checked : null;
  const save = () => {
    if (draft === null) return;
    if (!error && draft !== (prop.formula ?? ''))
      updateProp(dbId, prop.id, (current) => {
        const { formula: _old, ...rest } = current;
        return draft.trim() ? { ...rest, formula: draft } : rest;
      });
    if (!error) setDraft(null);
  };
  return (
    <div className="field">
      <span>{t('database.formula')}</span>
      <textarea
        className={`text-input small db-formula${error ? ' is-invalid' : ''}`}
        aria-label={t('database.formula')}
        aria-invalid={error !== null}
        rows={3}
        spellCheck={false}
        value={text}
        placeholder={'prop("Name")'}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={save}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
            event.preventDefault();
            save();
          }
        }}
      />
      {error && (
        <p className="db-formula-error" role="alert">
          {t('database.formulaErrorAt', { message: error.error, at: error.at + 1 })}
        </p>
      )}
      <div className="field-inline">
        <span>{t('database.formulaResult')}</span>
        <Select<FormulaResult>
          label={t('database.formulaResult')}
          value={(prop.result as FormulaResult | undefined) ?? 'text'}
          options={FORMULA_RESULTS.map((result) => ({ value: result, label: t(RESULT_LABELS[result]) }))}
          onChange={(result) =>
            updateProp(dbId, prop.id, (current) => {
              const { dateFormat: _old, ...rest } = current;
              return { ...rest, result };
            })
          }
        />
      </div>
    </div>
  );
}

// how a date, or the time a row was made or last edited, is written. each choice is shown with today's date
export function DateFormatField({ dbId, prop }: { dbId: PageId; prop: PropDef }) {
  const sample = prop.type === 'created' || prop.type === 'edited' ? Date.now() : dateKey(new Date());
  const formats = prop.dateFormat && !DATE_FORMATS.includes(prop.dateFormat) ? [prop.dateFormat, ...DATE_FORMATS] : DATE_FORMATS;
  return (
    <div className="field">
      <span>{t('database.dateFormat')}</span>
      <Select<string>
        label={t('database.dateFormat')}
        value={prop.dateFormat ?? ''}
        options={[
          { value: '', label: t('database.dateFormatDefault') },
          ...formats.map((format) => ({ value: format, label: formatValue({ ...prop, dateFormat: format }, sample) })),
        ]}
        onChange={(format) =>
          updateProp(dbId, prop.id, (current) => {
            const { dateFormat: _old, ...rest } = current;
            return format ? { ...rest, dateFormat: format } : rest;
          })
        }
      />
    </div>
  );
}

export const CURRENCIES = ['USD', 'EUR', 'GBP', 'JPY', 'KRW', 'CNY', 'CAD', 'AUD', 'CHF', 'INR', 'BRL', 'MXN'];
export const NUMBER_FORMATS: NumberFormat[] = ['number', 'commas', 'percent', 'currency'];
const FORMAT_LABELS: Record<NumberFormat, TranslationKey> = {
  number: 'database.formatNumber',
  commas: 'database.formatCommas',
  percent: 'database.formatPercent',
  currency: 'database.formatCurrency',
};
const SAMPLE = 1234.5;

// a property whose values are numbers, so a number format applies to them
export const showsNumbers = (prop: PropDef): boolean =>
  prop.type === 'number' ||
  (prop.type === 'formula' && prop.result === 'number') ||
  (prop.type === 'rollup' && resultType(prop) === 'number');

// how a number is written: plain, with commas, as a percent or as money, and how many decimals. display only, the
// stored number never changes. each format is shown with a sample number
export function NumberFormatField({ dbId, prop }: { dbId: PageId; prop: PropDef }) {
  const format = prop.numberFormat ?? 'number';
  const currencies = prop.currency && !CURRENCIES.includes(prop.currency) ? [prop.currency, ...CURRENCIES] : CURRENCIES;
  return (
    <div className="field">
      <span>{t('database.numberFormat')}</span>
      <Select<NumberFormat>
        label={t('database.numberFormat')}
        value={format}
        options={NUMBER_FORMATS.map((item) => ({
          value: item,
          label: t(FORMAT_LABELS[item]),
          detail: formatValue({ ...prop, numberFormat: item }, SAMPLE),
        }))}
        onChange={(next) =>
          updateProp(dbId, prop.id, (current) => {
            const { numberFormat: _format, currency: _currency, ...rest } = current;
            if (next === 'number') return rest;
            return next === 'currency'
              ? { ...rest, numberFormat: next, currency: current.currency ?? 'USD' }
              : { ...rest, numberFormat: next };
          })
        }
      />
      {format === 'currency' && (
        <div className="field-inline">
          <span>{t('database.currency')}</span>
          <Select<string>
            label={t('database.currency')}
            value={prop.currency ?? 'USD'}
            options={currencies.map((code) => ({ value: code, label: code }))}
            onChange={(currency) => updateProp(dbId, prop.id, (current) => ({ ...current, currency }))}
          />
        </div>
      )}
      <div className="field-inline">
        <span>{t('database.decimals')}</span>
        <Select<string>
          label={t('database.decimals')}
          value={prop.decimals === undefined ? '' : String(prop.decimals)}
          options={[
            { value: '', label: t('database.decimalsDefault') },
            ...[0, 1, 2, 3, 4, 5, 6].map((count) => ({ value: String(count), label: String(count) })),
          ]}
          onChange={(count) =>
            updateProp(dbId, prop.id, (current) => {
              const { decimals: _decimals, ...rest } = current;
              return count === '' ? rest : { ...rest, decimals: Number(count) };
            })
          }
        />
      </div>
    </div>
  );
}

// the database a relation points to, whether the other side shows there, and the limit of one link. a relation
// that is itself the other side of one has none of these: it follows its forward relation
export function RelationFields({ dbId, prop }: { dbId: PageId; prop: PropDef }) {
  const state = useWorkspace();
  const target = prop.relation?.database ? state.pages[prop.relation.database] : undefined;
  const databases = Object.entries(state.pages).filter(([, page]) => page.database && page.trashedAt === null);
  const shown = reverseOfProp(state, dbId, prop.id) !== null;
  const write = (database: PageId | null, limit: number | undefined) =>
    updateProp(dbId, prop.id, (current) => {
      const { relation: _old, ...rest } = current;
      const relation = { ...(database ? { database } : {}), ...(limit ? { limit } : {}) };
      return Object.keys(relation).length > 0 ? { ...rest, relation } : rest;
    });
  if (isReverseRelation(prop)) {
    const source = prop.relation?.database ? state.pages[prop.relation.database] : undefined;
    const forward = source?.database?.properties.find((item) => item.id === prop.relation?.reverseOf);
    return (
      <p className="muted small">
        {t('database.reverseNote', { property: forward?.name ?? '', database: source?.title ?? '' })}
      </p>
    );
  }
  return (
    <div className="field">
      <span>{t('database.relationTarget')}</span>
      <Select<string>
        label={t('database.relationTarget')}
        value={prop.relation?.database ?? ''}
        options={[
          { value: '', label: t('database.anyPage') },
          ...databases.map(([id, page]) => ({ value: id, label: page.title || t('page.untitled') })),
        ]}
        onChange={(database) => {
          const reverse = reverseOfProp(getState(), dbId, prop.id);
          if (reverse) removeProperty(reverse.dbId, reverse.prop.id);
          write(database || null, prop.relation?.limit);
        }}
      />
      {target && (
        <label className="field-inline">
          <input
            type="checkbox"
            checked={shown}
            onChange={(event) => setReverseShown(dbId, prop, event.target.checked)}
          />
          <span>{t('database.showOn', { title: target.title })}</span>
        </label>
      )}
      <label className="field-inline">
        <input
          type="checkbox"
          checked={prop.relation?.limit === 1}
          onChange={(event) => write(prop.relation?.database ?? null, event.target.checked ? 1 : undefined)}
        />
        <span>{t('database.limitOne')}</span>
      </label>
    </div>
  );
}

export const aggregateLabel = (name: AggregateFunction): string => t(`database.calc.${name}`);

// what a rollup reads: a relation of this database, a property of the database that relation leads to (or its
// title), and the calculation, only those the property's values allow
export function RollupFields({ dbId, database, prop }: { dbId: PageId; database: DatabaseDef; prop: PropDef }) {
  const state = useWorkspace();
  const rollup = prop.rollup;
  const relations = database.properties.filter((item) => item.type === 'relation' && item.id !== prop.id);
  const relation = relations.find((item) => item.id === rollup?.relation);
  const related = relation?.relation?.database ? state.pages[relation.relation.database]?.database : undefined;
  const readable = (related?.properties ?? []).filter((item) => item.type !== 'button');
  const kindOf = (property: string) => {
    const found = readable.find((item) => item.id === property);
    return found ? resultType(found) : 'title';
  };
  const functions = aggregateFunctions(rollup ? kindOf(rollup.property) : 'title');
  const write = (next: NonNullable<PropDef['rollup']>) =>
    updateProp(dbId, prop.id, (current) => ({ ...current, rollup: next }));
  if (relations.length === 0) return <p className="muted small">{t('database.rollupNoRelation')}</p>;
  return (
    <div className="field">
      <span>{t('database.rollupRelation')}</span>
      <Select<string>
        label={t('database.rollupRelation')}
        value={rollup?.relation ?? null}
        options={relations.map((item) => ({ value: item.id, label: item.name }))}
        onChange={(id) => write({ relation: id, property: 'title', function: 'countAll' })}
      />
      {rollup && relation && !related && <p className="muted small">{t('database.rollupPickDatabase')}</p>}
      {rollup && relation && (
        <>
          <div className="field-inline">
            <span>{t('database.rollupProperty')}</span>
            <Select<string>
              label={t('database.rollupProperty')}
              value={rollup.property}
              options={[
                { value: 'title', label: t('database.name') },
                ...readable.map((item) => ({ value: item.id, label: item.name })),
              ]}
              onChange={(property) => {
                const allowed = aggregateFunctions(kindOf(property));
                write({
                  ...rollup,
                  property,
                  function: allowed.includes(rollup.function) ? rollup.function : 'countAll',
                });
              }}
            />
          </div>
          <div className="field-inline">
            <span>{t('database.rollupFunction')}</span>
            <Select<AggregateFunction>
              label={t('database.rollupFunction')}
              value={rollup.function}
              options={functions.map((name) => ({ value: name, label: aggregateLabel(name) }))}
              onChange={(name) => write({ ...rollup, function: name })}
            />
          </div>
        </>
      )}
    </div>
  );
}

export type ButtonCheck = { ok: true; button: ButtonDef } | { ok: false; error: string };

// the property of the database a `set` key names: an exact id first, then a name ignoring case, the order in which
// the button executor resolves it when the button runs
const propertyNamed = (database: DatabaseDef, key: string): PropDef | undefined =>
  database.properties.find((item) => item.id === key) ??
  database.properties.find((item) => item.name.toLowerCase() === key.toLowerCase());

// whether a property button can be saved: only what a property button can do. `set` names properties of the
// database (the stored keys stay as typed, names that survive a copy of the database), a computed property cannot
// be set, `@today` needs a date and `@toggle` a checkbox, and `insert` is for the block
export function checkButton(button: ButtonDef, database: DatabaseDef): ButtonCheck {
  for (const action of button.actions) {
    if (action.do === 'insert') return { ok: false, error: t('database.buttonNoInsert') };
    if (action.do !== 'set') continue;
    for (const [key, value] of Object.entries(action.values)) {
      const prop = propertyNamed(database, key);
      if (!prop) return { ok: false, error: t('database.buttonUnknownProp', { name: key }) };
      if (isComputedProp(prop)) return { ok: false, error: t('database.buttonComputedProp', { name: prop.name }) };
      if ((value === '@today' && prop.type !== 'date') || (value === '@toggle' && prop.type !== 'checkbox'))
        return { ok: false, error: t('database.buttonBadValue', { value: String(value), name: prop.name }) };
    }
  }
  return { ok: true, button };
}

// the label and actions of a property button, edited with the editor of the button block. it offers `set` for the
// row's own properties besides `add` and `open`, and not `insert`, which writes below a block
export function ButtonFields({ dbId, database, prop }: { dbId: PageId; database: DatabaseDef; prop: PropDef }) {
  const [opened, setOpened] = useState<ButtonDef | null>(null);
  const host = useRef<HTMLDivElement>(null);
  const button = parseButton(prop.button);
  useEffect(() => {
    if (!opened || !host.current) return;
    const panel = buttonEditor(
      opened,
      (query) =>
        findPagesByTitle(getState(), query, 200).flatMap((page) => {
          const path = pathOf(page.id);
          return path ? [{ id: page.id, title: displayTitle(page), path }] : [];
        }),
      (saved) => {
        const checked = checkButton(saved, database);
        if (!checked.ok) {
          toast(checked.error, { tone: 'error' });
          setOpened(saved);
          return;
        }
        updateProp(dbId, prop.id, (current) => ({ ...current, button: checked.button }));
        setOpened(null);
      },
    );
    panel.querySelector('select[aria-label="Action type"] option[value="insert"]')?.remove();
    // the editor takes itself away on Cancel, so the field goes back to its summary
    panel.addEventListener('click', (event) => {
      if ((event.target as HTMLElement).closest('button')?.textContent === 'Cancel') setOpened(null);
    });
    host.current.replaceChildren(panel);
    return () => panel.remove();
    // opened once per click of Edit, a property that changes while it is open is not read again
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [opened]);
  return (
    <div className="field">
      <span>{t('database.typeButton')}</span>
      {opened ? (
        <div ref={host} className="db-button-editor" />
      ) : (
        <div className="field-inline">
          <span>
            {button
              ? `${button.label} · ${tp('database.buttonActions', button.actions.length)}`
              : t('database.buttonInvalid')}
          </span>
          <button
            type="button"
            className="button small"
            onClick={() => setOpened(button ?? { label: t('database.typeButton'), actions: [] })}
          >
            {t('database.editButton')}
          </button>
        </div>
      )}
    </div>
  );
}
