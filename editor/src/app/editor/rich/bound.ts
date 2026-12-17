import { dateKey } from '../../../core/daily';
import { parseWikiLink } from '../../../core/markdown/parse';
import { resolveLinkTarget } from '../../../core/search';
import { calcValues, cellValues, computedValues, formatValue, hasComputed, rowsOf, TITLE_PROP, visibleRows } from '../../../core/database';
import type { AggregateFunction, PageId } from '../../../core/model';
import { getMirror } from '../../../host/mirror';
import { openPage } from '../../../host/router';

// What the cards read from a saved database view: the mirror gives the view and its rows, the core computes.

// A wiki link (`[[Page|alias]]`, `[[Page#heading]]`) as the parts it was written with, and the page it names (null when
// no page has that name).
export function readWikiLink(value: string) {
  const link = parseWikiLink(value.slice(2, -2), false);
  return { link, id: resolveLinkTarget(getMirror(), link.target) };
}

// Opens the page a wiki link names; a name that matches no page opens nothing.
export function openWikiLink(value: string): void {
  const { link, id } = readWikiLink(value);
  if (id) openPage(id, null, link.anchor);
}

function scopeOf(databaseId: PageId, viewId: string) {
  const state = getMirror();
  const db = state.pages[databaseId]?.database;
  const view = db?.views.find(v => v.id === viewId);
  if (!db || !view) return null;
  return { state, db, view, today: dateKey(new Date()), context: { state, databaseId } };
}

// The text a table footer shows for `calc` over the rows the view keeps, or null when the view, the property or the
// calculation is not available.
export function calcText(from: { database: PageId; view: string; calc: string; property?: string }): string | null {
  const scope = scopeOf(from.database, from.view);
  if (!scope) return null;
  const key = from.property ?? TITLE_PROP;
  const view = { ...scope.view, calcs: { [key]: from.calc as AggregateFunction } };
  const cell = calcValues(scope.context, scope.db, view, rowsOf(scope.state, from.database), scope.today)[key];
  return cell && !cell.error ? cell.text : null;
}

export type BoundEvent = { date: string; label: string; page: PageId };

// A date cell as the timeline writes a date: a day, or `start..end` for a range. Anything else is not a day.
function dayOf(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const [start, end] = value.split('/').map(part => /^\d{4}-\d{2}-\d{2}/.exec(part)?.[0]);
  if (!start) return null;
  return end && end !== start ? `${start}..${end}` : start;
}

// The rows of the view in the view's order, each with its date and label; rows without a day are left out. Null when
// the view or one of the properties is not available.
export function timelineEvents(from: { database: PageId; view: string; date: string; label: string }): BoundEvent[] | null {
  const scope = scopeOf(from.database, from.view);
  const date = scope?.db.properties.find(p => p.id === from.date);
  const label = scope?.db.properties.find(p => p.id === from.label);
  if (!scope || !date || (!label && from.label !== TITLE_PROP)) return null;
  const rows = visibleRows(rowsOf(scope.state, from.database), scope.view, scope.db, scope.today, scope.context);
  const computed = hasComputed(scope.db) ? computedValues(scope.context, scope.db, rows, scope.today) : null;
  const cells = cellValues({ ...scope.db, properties: label ? [date, label] : [date] }, rows, computed);
  const events: BoundEvent[] = [];
  for (const row of rows) {
    const day = dayOf(cells[row.id]?.[date.id]);
    if (!day) continue;
    const raw = label ? cells[row.id]?.[label.id] : row.title;
    const failed = raw != null && typeof raw === 'object' && 'error' in raw;
    const text = label && !failed ? formatValue(label, raw ?? null) : row.title;
    events.push({ date: day, label: text.trim() || row.title, page: row.id });
  }
  return events;
}
