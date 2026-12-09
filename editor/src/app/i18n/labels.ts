// Display names of the database's closed value sets. The key of a property type, view type, colour, relative date or
// filter operator is built from its name, and tsc checks that every key it can build is in the dictionary.
import type { ColorName, FilterOp, PropType, RelativeDate, ViewDef, ViewType } from '../../core/model';
import { VIEW_LABELS } from '../../core/database';
import { t } from './index';

// the comparisons read as "after" and "before" for dates
const DATE_FILTER_SUFFIX: Partial<Record<FilterOp, 'After' | 'Before' | 'OnOrBefore' | 'OnOrAfter'>> = {
  gt: 'After',
  lt: 'Before',
  lte: 'OnOrBefore',
  gte: 'OnOrAfter',
};

const capitalize = <S extends string>(text: S) => (text.charAt(0).toUpperCase() + text.slice(1)) as Capitalize<S>;

export const propLabel = (type: PropType): string => t(`database.type${capitalize(type)}`);
export const viewLabel = (type: ViewType): string => t(`database.view${capitalize(type)}`);
export const colorLabel = (color: ColorName): string => t(`colors.${color}`);
export const relativeLabel = (relative: RelativeDate): string => t(`database.relative${capitalize(relative)}`);
export const filterLabel = (op: FilterOp, kind?: 'select' | 'date' | 'number' | 'text'): string =>
  t(`database.filter${(kind === 'date' && DATE_FILTER_SUFFIX[op]) || capitalize(op)}`);

// a view still called by its type's default name follows the label of its type
export function viewName(view: Pick<ViewDef, 'name' | 'type'>): string {
  return view.name === '' || view.name === VIEW_LABELS[view.type] ? viewLabel(view.type) : view.name;
}
