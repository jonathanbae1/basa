import { afterEach, describe, expect, it } from 'vitest';
import type { AggregateFunction, ColorName, FilterOp, PropType, RelativeDate, ViewType } from '../../core/model';
import { PROP_TYPES, VIEW_TYPES, COLORS } from '../../core/model';
import { aggregateFunctions } from '../../core/database';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { slashItems, turnTargets } from '../../core/loader';
import a2Additions from '../../../../spec/cases/editor/translation-key-additions.json';
import menuLabels from '../../../../spec/cases/editor/menu-label-keys.json';
import slashTexts from '../../../../spec/cases/editor/slash-texts.json';
import { dateLocale, initLocale, pickLocale, t, tp } from '.';
import { colorLabel, filterLabel, propLabel, relativeLabel, viewLabel, viewName } from './labels';
import golden from './golden.json';
import { en } from './strings';
import { ko } from './strings.ko';
import type { TranslationKey } from './types';

const key = (text: string) => text as TranslationKey;
const goldenText = golden as Record<string, string>;

describe('golden English', () => {
  it('has exactly the golden keys', () => {
    expect(Object.keys(en).sort()).toEqual(Object.keys(goldenText).sort());
  });

  it.each(Object.entries(goldenText))('%s', (name, text) => {
    expect(t(key(name))).toBe(text);
    const names = [...text.matchAll(/\{([A-Za-z]+)\}/g)].map((match) => match[1]!);
    const params = Object.fromEntries(names.map((n) => [n, `«${n}»`]));
    expect(t(key(name), params)).toBe(text.replace(/\{([A-Za-z]+)\}/g, '«$1»'));
  });

  it('has the plural pairs', () => {
    const table: Array<[string, string[]]> = [
      ['database.rows', ['0 rows', '1 row', '2 rows', '11 rows']],
      ['editor.blockWords', ['0 words', '1 word', '2 words', '11 words']],
      ['editor.blockCharacters', ['0 characters', '1 character', '2 characters', '11 characters']],
      ['database.buttonActions', ['0 actions', '1 action', '2 actions', '11 actions']],
    ];
    for (const [name, outputs] of table) {
      expect([0, 1, 2, 11].map((n) => tp(key(name), n))).toEqual(outputs);
    }
    expect([0, 1, 2, 11].map((n) => tp('database.suggestColumns', n, { names: 'A' }))).toEqual([
      'Your pages have 0 properties that are not columns yet: A.',
      'Your pages have a property that is not a column yet: A.',
      'Your pages have 2 properties that are not columns yet: A.',
      'Your pages have 11 properties that are not columns yet: A.',
    ]);
  });
});

describe('interpolation', () => {
  const open = (title: string | number) => t('database.openTitle', { title });

  it('writes values with String()', () => {
    expect(open('Page A')).toBe('Open Page A');
    expect(open(5)).toBe('Open 5');
    expect(open(0)).toBe('Open 0');
    expect(open('')).toBe('Open ');
    expect(open(1234567.891)).toBe('Open 1234567.891');
    expect(t('database.suggestColumns', { count: 3, names: 'A, B' })).toBe(
      'Your pages have 3 properties that are not columns yet: A, B.',
    );
  });

  it('leaves a placeholder without a parameter, and ignores an extra parameter', () => {
    expect(t('database.openTitle')).toBe('Open {title}');
    expect(t('database.openTitle', {})).toBe('Open {title}');
    expect(t('database.openTitle', { name: 'z' })).toBe('Open {title}');
    expect(t('database.openTitle', { title: 'A', other: 'B' })).toBe('Open A');
    expect(t('common.open', { x: 1 })).toBe('Open');
  });

  it('fills in one pass and never reads an inserted value again', () => {
    expect(open('{title}')).toBe('Open {title}');
    expect(open('{x}')).toBe('Open {x}');
    expect(open('$& $1 $$ $`')).toBe('Open $& $1 $$ $`');
    expect(open('<b>x</b>')).toBe('Open <b>x</b>');
    const names = 'Your pages have 3 properties that are not columns yet: {count}.';
    expect(t('database.suggestColumns', { count: 3, names: '{count}' })).toBe(names);
    expect(t('database.suggestColumns', { names: '{count}', count: 3 })).toBe(names);
    expect(t('database.suggestColumns', { count: '{names}', names: 'Z' })).toBe(
      'Your pages have {names} properties that are not columns yet: Z.',
    );
  });

  it('does not read inherited properties of params', () => {
    expect(t('database.openTitle', Object.create({ title: 'inherited' }))).toBe('Open {title}');
  });
});

describe('unknown keys', () => {
  it('returns the key unchanged', () => {
    for (const unknown of ['nope.nothing', 'common', 'slash.items.h1', 'common.cancel.', '', '__proto__', 'toString']) {
      expect(t(key(unknown))).toBe(unknown);
      expect(t(key(unknown), { title: 'x' })).toBe(unknown);
    }
    expect(tp(key('nope.key'), 3)).toBe('nope.key');
    expect(tp(key('nope.key'), 1)).toBe('nope.key');
  });
});

describe('editor table keys', () => {
  it('matches the observed slash text and the newly required dictionary entries', () => {
    const items = slashItems();
    expect(items.map((item) => item.id)).toEqual(slashTexts.ids);
    expect(items.map((item) => t(item.titleKey))).toEqual(slashTexts.titles);
    expect(items.map((item) => t(item.descriptionKey))).toEqual(slashTexts.descriptions);
    expect(items.map((item) => t(item.keywordsKey))).toEqual(slashTexts.keywords);
    for (const { key: name, en: text } of a2Additions.keys) expect(t(key(name)), name).toBe(text);
  });

  it('resolves the menu label keys, including the colour parameters', () => {
    const slashTitles = new Set(slashItems().map((item) => item.titleKey));
    for (const entry of turnTargets()) expect(slashTitles.has(entry.titleKey)).toBe(true);
    for (const [text, label] of Object.entries(menuLabels.labels)) {
      const params = 'params' in label ? { colour: t(key(label.params.colour)) } : undefined;
      expect(t(key(label.key), params), label.key).toBe(text);
    }
  });
});

describe('plurals', () => {
  const counts = [0, 1, 2, 11, 1000, 1.5, -1, NaN];

  it('chooses the singular by count 1 alone', () => {
    expect(counts.map((n) => tp('database.rows', n))).toEqual(
      ['0 rows', '1 row', '2 rows', '11 rows', '1000 rows', '1.5 rows', '-1 rows', 'NaN rows'],
    );
    expect(counts.map((n) => tp('editor.blockWords', n))).toEqual(
      ['0 words', '1 word', '2 words', '11 words', '1000 words', '1.5 words', '-1 words', 'NaN words'],
    );
    expect(tp('database.rows', 1234567)).toBe('1234567 rows');
  });

  it('uses the base text when there is no singular key', () => {
    expect(tp('database.openTitle', 1, { title: 'X' })).toBe('Open X');
  });

  it('takes a count in params for the text but not for the choice', () => {
    expect(tp('database.rows', 1, { count: 99 })).toBe('99 row');
    expect(tp('database.rows', 2, { count: 99 })).toBe('99 rows');
  });

  it('fills the other parameters', () => {
    expect(tp('database.suggestColumns', 1, { names: 'A' })).toBe(
      'Your pages have a property that is not a column yet: A.',
    );
    expect(tp('database.suggestColumns', 3, { names: 'A, B, C' })).toBe(
      'Your pages have 3 properties that are not columns yet: A, B, C.',
    );
  });

  it('reads database.limitOne as an ordinary key', () => {
    expect(t('database.limitOne')).toBe('Limit to one page');
  });
});

describe('no host', () => {
  const previous = getHost();
  afterEach(() => setHost(previous));

  it('works with a host whose every call throws', () => {
    setHost(
      new Proxy({} as EditorHost, {
        get: () => () => {
          throw new Error('host used');
        },
      }),
    );
    expect(t('common.open')).toBe('Open');
    expect(tp('database.rows', 1)).toBe('1 row');
    expect(propLabel('text')).toBe('Text');
    expect(viewName({ name: '', type: 'board' })).toBe('Board');
    expect(dateLocale()).toBe('en');
  });

  it('writes dates the American way', () => {
    const date = new Date(2026, 11, 6, 15, 5);
    const locale = dateLocale();
    expect(date.toLocaleDateString(locale)).toBe('12/6/2026');
    expect(date.toLocaleDateString(locale, { month: 'long', year: 'numeric' })).toBe('December 2026');
    expect(date.toLocaleDateString(locale, { weekday: 'short' })).toBe('Sun');
    expect(date.toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' })).toMatch(/^Dec 6, 2026, 3:05\sPM$/);
    expect(date.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })).toMatch(/^3:05\sPM$/);
  });
});

describe('keys built from a value exist', () => {
  const exists = (name: string) => expect(t(key(name))).not.toBe(name);

  it('has the heading and toggle heading titles', () => {
    for (const level of [1, 2, 3, 4, 5, 6]) {
      exists(`slash.items.h${level}.title`);
      exists(`slash.items.toggleH${level}.title`);
    }
  });

  it('has the titles of the block menu heading', () => {
    for (const id of ['text', 'bullet', 'ordered', 'task', 'quote', 'code', 'divider', 'callout', 'image', 'file', 'table', 'math', 'toc', 'toggle']) {
      exists(`slash.items.${id}.title`);
    }
  });

  it('has a calculation name for every aggregate function', () => {
    const functions = new Set<AggregateFunction>();
    for (const type of [...PROP_TYPES, 'title' as const]) aggregateFunctions(type).forEach((fn) => functions.add(fn));
    expect(functions.size).toBe(21);
    for (const fn of functions) exists(`database.calc.${fn}`);
  });

  it('has a label for every value of every closed set', () => {
    // the whole types (PROP_TYPES lists only the types a user can add), checked by tsc to be complete
    const propTypes = Object.keys({
      text: 0, number: 0, select: 0, multiSelect: 0, date: 0, checkbox: 0, url: 0, relation: 0,
      formula: 0, created: 0, edited: 0, rollup: 0, button: 0, id: 0,
    } satisfies Record<PropType, 0>) as PropType[];
    const viewTypes = Object.keys({
      table: 0, board: 0, calendar: 0, list: 0, gallery: 0, chart: 0, timeline: 0,
    } satisfies Record<ViewType, 0>) as ViewType[];
    const colors = Object.keys({
      gray: 0, brown: 0, orange: 0, yellow: 0, green: 0, blue: 0, purple: 0, pink: 0, red: 0,
    } satisfies Record<ColorName, 0>) as ColorName[];
    for (const type of [...propTypes, ...PROP_TYPES]) expect(propLabel(type)).not.toMatch(/^database\./);
    for (const type of [...viewTypes, ...VIEW_TYPES]) expect(viewLabel(type)).not.toMatch(/^database\./);
    for (const color of [...colors, ...COLORS]) expect(colorLabel(color)).not.toMatch(/^colors\./);
  });
});

describe('label tables', () => {
  it('propLabel', () => {
    const expected: Record<PropType, string> = {
      text: 'Text',
      number: 'Number',
      select: 'Select',
      multiSelect: 'Multi-select',
      date: 'Date',
      checkbox: 'Checkbox',
      url: 'Link',
      relation: 'Relation',
      formula: 'Formula',
      created: 'Created time',
      id: 'ID',
      edited: 'Last edited time',
      rollup: 'Rollup',
      button: 'Button',
    };
    for (const [type, text] of Object.entries(expected)) expect(propLabel(type as PropType)).toBe(text);
  });

  it('viewLabel and colorLabel', () => {
    expect(VIEW_TYPES.map(viewLabel)).toEqual(['Table', 'Board', 'Calendar', 'List', 'Gallery', 'Chart', 'Timeline']);
    expect(COLORS.map(colorLabel)).toEqual(['Grey', 'Brown', 'Orange', 'Yellow', 'Green', 'Blue', 'Purple', 'Pink', 'Red']);
  });

  it('relativeLabel', () => {
    const expected: Record<RelativeDate, string> = {
      today: 'Today',
      tomorrow: 'Tomorrow',
      yesterday: 'Yesterday',
      weekAgo: 'One week ago',
      weekAhead: 'One week from now',
      monthAgo: 'One month ago',
      monthAhead: 'One month from now',
    };
    for (const [relative, text] of Object.entries(expected)) expect(relativeLabel(relative as RelativeDate)).toBe(text);
  });

  it('filterLabel changes only four operators, and only for dates', () => {
    const plain: Record<FilterOp, string> = {
      contains: 'contains',
      notContains: 'does not contain',
      is: 'is',
      isNot: 'is not',
      empty: 'is empty',
      notEmpty: 'is not empty',
      gt: 'is greater than',
      lt: 'is less than',
      lte: 'is less than or equal to',
      gte: 'is greater than or equal to',
      checked: 'is checked',
      unchecked: 'is not checked',
    };
    const date: Partial<Record<FilterOp, string>> = {
      gt: 'is after',
      lt: 'is before',
      lte: 'is on or before',
      gte: 'is on or after',
    };
    for (const [op, text] of Object.entries(plain)) {
      for (const kind of [undefined, 'select', 'number', 'text'] as const) expect(filterLabel(op as FilterOp, kind)).toBe(text);
      expect(filterLabel(op as FilterOp, 'date')).toBe(date[op as FilterOp] ?? text);
    }
  });

  it('viewName follows the label of its type only for an empty or default name', () => {
    for (const type of VIEW_TYPES) {
      const label = viewLabel(type);
      expect(viewName({ name: '', type })).toBe(label);
      expect(viewName({ name: label, type })).toBe(label);
      expect(viewName({ name: 'My view', type })).toBe('My view');
      expect(viewName({ name: '  ', type })).toBe('  ');
      expect(viewName({ name: type, type })).toBe(type);
      const other = type === 'board' ? 'Table' : 'Board';
      expect(viewName({ name: other, type })).toBe(other);
    }
  });
});

describe('Korean', () => {
  const korean = ko as Record<string, string>;
  const english = en as Record<string, string>;
  const placeholders = (text: string) => [...text.matchAll(/\{([A-Za-z]+)\}/g)].map((match) => match[1]!).sort();
  afterEach(() => initLocale(['en']));

  it('has exactly the keys of the English table', () => {
    expect(Object.keys(korean).sort()).toEqual(Object.keys(english).sort());
  });

  it.each(Object.keys(english))('%s keeps the placeholders of the English text', (name) => {
    expect(placeholders(korean[name]!), name).toEqual(placeholders(english[name]!));
    expect(korean[name]!.trim(), name).not.toBe('');
  });

  it('is chosen from the languages the host reports, in order, and falls back to English', () => {
    expect(pickLocale(['ko'])).toBe('ko');
    expect(pickLocale(['ko-KR', 'en-US'])).toBe('ko');
    expect(pickLocale(['ja', 'ko-KR', 'en'])).toBe('ko');
    expect(pickLocale(['en-US', 'ko'])).toBe('en');
    expect(pickLocale(['fr-FR', 'de'])).toBe('en');
    expect(pickLocale([])).toBe('en');
  });

  it('keeps the most recent language when a lazy load and a switch back overlap', async () => {
    await Promise.all([initLocale(['ko']), initLocale(['en'])]);
    expect(t('database.viewCalendar')).toBe('Calendar');
    expect(dateLocale()).toBe('en');
  });

  it('answers t, tp and dateLocale in Korean once chosen', async () => {
    await initLocale(['ko-KR']);
    expect(t('common.open')).toBe('열기');
    expect(t('database.openTitle', { title: 'A' })).toBe('A 열기');
    expect(tp('database.rows', 3)).toBe('행 3개');
    expect(tp('database.suggestColumns', 1, { names: 'A' })).toBe('아직 열이 아닌 속성이 1개 있습니다: A.');
    expect(dateLocale()).toBe('ko');
    expect(new Date(2026, 11, 6).toLocaleDateString(dateLocale(), { weekday: 'long' })).toBe('일요일');
    expect(propLabel('multiSelect')).toBe('다중 선택');
    expect(t(key('nope.nothing'))).toBe('nope.nothing');
  });

  it('reads a key the Korean table lacks from the English one, and its singular from the same language', async () => {
    await initLocale(['ko']);
    const saved = korean['database.rows']!;
    delete korean['database.rows'];
    try {
      expect(t('database.rows', { count: 2 })).toBe('2 rows');
      expect(tp('database.rows', 1)).toBe('1 row');
    } finally {
      korean['database.rows'] = saved;
    }
    expect(tp('database.rows', 1)).toBe('행 1개');
  });
});
