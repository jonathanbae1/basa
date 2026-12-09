import type { AggregateFunction } from '../../../core/model';
import { t } from '../../i18n';
import type { MenuEntry } from '../Menu';
import { aggregateLabel } from './PropertyFormat';

type Group = 'count' | 'percent' | 'math' | 'date';

// The family of each calculation, which is the heading it sits under in the menu. Show original is not counted, so it has none.
const FAMILY: Record<AggregateFunction, Group | null> = {
  showOriginal: null,
  countAll: 'count', countValues: 'count', countUnique: 'count', countEmpty: 'count', countNotEmpty: 'count', checked: 'count', unchecked: 'count',
  percentEmpty: 'percent', percentNotEmpty: 'percent', percentChecked: 'percent', percentUnchecked: 'percent',
  sum: 'math', average: 'math', median: 'math', min: 'math', max: 'math', range: 'math',
  earliest: 'date', latest: 'date', dateRange: 'date',
};

const HEADINGS: Record<Group, () => string> = {
  count: () => t('database.calcGroup.count'),
  percent: () => t('database.calcGroup.percent'),
  math: () => t('database.calcGroup.math'),
  date: () => t('database.calcGroup.date'),
};

// The entries of the calculation menu: None and Show original first, then each family of the functions offered under its
// heading, in the order the core lists them. A family with no function offered has no heading.
export function calcEntries(functions: AggregateFunction[], current: AggregateFunction | null, choose: (fn: AggregateFunction | null) => void): MenuEntry[] {
  const entry = (fn: AggregateFunction | null): MenuEntry => ({ label: fn ? aggregateLabel(fn) : t('database.calc.none'), checked: current === fn, onSelect: () => choose(fn) });
  const entries: MenuEntry[] = [entry(null), ...functions.filter((fn) => FAMILY[fn] === null).map(entry)];
  for (const group of Object.keys(HEADINGS) as Group[]) {
    const members = functions.filter((fn) => FAMILY[fn] === group);
    if (members.length) entries.push({ heading: HEADINGS[group]() }, ...members.map(entry));
  }
  return entries;
}
