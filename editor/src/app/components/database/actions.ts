import { createContext, useContext, useMemo } from 'react';
import {
  cellValue, cellValues, computedValues, hasComputed, planCreateDefaultRow, planCreateRow, planCreateRowFromTemplate,
  planCreateTemplate, planDatabaseSet, planInsertProperty, planMoveViewProperty, planRemoveProperty,
  planSetDefaultTemplate, planSetDescription, planSetOptionValue, planSetRelationLink, planSetReverseLink,
  planSetReverseShown, planSetValue, planTurnOn,
} from '../../../core/database';
import type { ComputedValues, Plan, SelfRelation, ShownAnchor } from '../../../core/database';
import { dateKey } from '../../../core/daily';
import type { DatabaseDef, PageId, PageMeta, PropDef, PropValue, ViewDef } from '../../../core/model';
import { resolveLinkTarget } from '../../../core/search';
import { getHost } from '../../../host/EditorHost';
import type { Command } from '../../../host/EditorHost';
import { newId } from '../../../host/files';
import { getMirror } from '../../../host/mirror';
import { openPage } from '../../../host/router';
import { toast } from '../../../host/ui';
import { runAll, useWorkspace } from '../../../host/workspace';
import { runButton } from '../../buttons/executor';
import { t } from '../../i18n';

export function databaseOf(id: PageId): DatabaseDef | null {
  return getMirror().pages[id]?.database ?? null;
}

function send(plan: Plan): boolean {
  if (plan === null) return false;
  if ('refused' in plan) {
    toast(t('database.subItemCycle'), { tone: 'error' });
    return false;
  }
  if (!plan.commands.length) return true;
  return runAll(plan.commands as Command[]).ok;
}

export function updateDatabase(id: PageId, change: (database: DatabaseDef) => DatabaseDef, addKeys: string[] = []): boolean {
  const state = getMirror();
  const database = state.pages[id]?.database;
  return database ? send(planDatabaseSet(state, id, change(database), addKeys, newId, Date.now())) : false;
}

export function updateProp(dbId: PageId, propId: string, change: (prop: PropDef) => PropDef): void {
  updateDatabase(dbId, (db) => ({ ...db, properties: db.properties.map((p) => p.id === propId ? change(p) : p) }));
}

export function updateView(dbId: PageId, viewId: string, change: (view: ViewDef) => ViewDef): void {
  updateDatabase(dbId, (db) => ({ ...db, views: db.views.map((v) => v.id === viewId ? change(v) : v) }));
}

export function addColumnsFromPages(id: PageId, keys: string[]): boolean {
  return updateDatabase(id, (db) => db, keys);
}

export function moveViewProperty(dbId: PageId, viewId: string, propId: string, anchor: ShownAnchor): boolean {
  return send(planMoveViewProperty(getMirror(), dbId, viewId, propId, anchor, newId, Date.now()));
}

export function insertProperty(dbId: PageId, prop: PropDef, anchor: ShownAnchor, viewId?: string): boolean {
  return send(planInsertProperty(getMirror(), dbId, prop, anchor, viewId, newId, Date.now()));
}

export function setDescription(dbId: PageId, text: string): boolean {
  return send(planSetDescription(getMirror(), dbId, text, newId, Date.now()));
}

export function setDefaultTemplate(dbId: PageId, templateId: PageId | null): boolean {
  return send(planSetDefaultTemplate(getMirror(), dbId, templateId, newId, Date.now()));
}

export function setValue(rowId: PageId, propId: string, value: PropValue): void {
  send(planSetValue(getMirror(), rowId, propId, value, Date.now()));
}

export function setOptionValue(dbId: PageId, rowId: PageId, propId: string, name: string, selected: string[], multi: boolean): boolean {
  return send(planSetOptionValue(getMirror(), dbId, rowId, propId, name, selected, multi, newId, Date.now()));
}

function sendCreation(plan: Plan): PageId | null {
  return plan && 'commands' in plan && send(plan) ? plan.id ?? null : null;
}

export function createRow(dbId: PageId, values: Record<string, PropValue> = {}, title = ''): PageId | null {
  return sendCreation(planCreateRow(getMirror(), dbId, values, title, newId, Date.now()));
}

export function createRowFromTemplate(dbId: PageId, templateId: PageId, values: Record<string, PropValue> = {}): PageId | null {
  return sendCreation(planCreateRowFromTemplate(getMirror(), dbId, templateId, values, newId, Date.now(), -new Date().getTimezoneOffset()));
}

export function createDefaultRow(dbId: PageId, values: Record<string, PropValue> = {}): PageId | null {
  return sendCreation(planCreateDefaultRow(getMirror(), dbId, values, newId, Date.now(), -new Date().getTimezoneOffset()));
}

export function createTemplate(dbId: PageId): PageId | null {
  return sendCreation(planCreateTemplate(getMirror(), dbId, newId, Date.now()));
}

export function newRowAndOpen(dbId: PageId, values?: Record<string, PropValue>): void {
  const id = createDefaultRow(dbId, values);
  if (id !== null) openPage(id);
}

export function turnOn(dbId: PageId, key: SelfRelation): boolean {
  return send(planTurnOn(getMirror(), dbId, key, newId, Date.now()));
}

export function removeProperty(dbId: PageId, propId: string): boolean {
  return send(planRemoveProperty(getMirror(), dbId, propId, newId, Date.now()));
}

export function setReverseShown(dbId: PageId, prop: PropDef, shown: boolean): boolean {
  // The planner fills the source database title from the same snapshot as the commands.
  return send(planSetReverseShown(getMirror(), dbId, prop, shown, t('database.relatedTo', { title: '{title}' }), newId, Date.now()));
}

// Link pickers clear their input after any valid plan, even if the host refused the write.
function sendLink(plan: Plan): boolean {
  send(plan);
  return plan !== null && 'commands' in plan;
}

export function setRelationLink(dbId: PageId, rowId: PageId, prop: PropDef, targetId: PageId, on: boolean): boolean {
  return sendLink(planSetRelationLink(getMirror(), dbId, rowId, prop, targetId, on, Date.now()));
}

export function setReverseLink(rowId: PageId, reverse: PropDef, sourceRowId: PageId, on: boolean): boolean {
  return sendLink(planSetReverseLink(getMirror(), rowId, reverse, sourceRowId, on, Date.now()));
}

export async function runPropertyButton(dbId: PageId, prop: PropDef, rowId: PageId, editable: boolean): Promise<boolean> {
  if (!editable) return false;
  const row = getMirror().pages[rowId];
  if (!row) return false;
  const result = await runButton(prop.button, {
    resolve: (target) => resolveLinkTarget(getMirror(), target),
    execute: (commands) => getHost().executeAcknowledged(commands),
    propertiesOf: (id) => databaseOf(id)?.properties ?? null,
    open: (id, anchor) => openPage(id, null, anchor),
    insert: () => { throw new Error(t('database.buttonNoInsert')); },
    row: { id: rowId, databaseId: dbId, values: { ...row.properties } },
  });
  if (result.ok) return true;
  toast(result.error, { tone: 'error' });
  return false;
}

export const ViewCells = createContext<ComputedValues | null>(null);
export const WrapContext = createContext(false);

export const isFormulaError = (value: unknown): value is { error: string } =>
  typeof value === 'object' && value !== null && 'error' in value;

// Resolve the visible rectangle in one core call. Passing the whole formula
// result through the WASM boundary for each cell made wide views quadratic.
export function useViewCells(database: DatabaseDef, rows: PageMeta[], props: PropDef[] | null, today: string) {
  const state = useWorkspace();
  return useMemo(() => {
    if (!rows.length || !props?.length) return null;
    const shown = { ...database, properties: props };
    const computed = hasComputed(shown)
      ? computedValues({ state, databaseId: rows[0]!.parentId ?? '' }, database, rows, today)
      : null;
    return cellValues(shown, rows, computed);
  }, [state, database, rows, props, today]);
}

export function useCellValue(database: DatabaseDef, prop: PropDef, row: PageMeta) {
  const cells = useContext(ViewCells)?.[row.id];
  const state = useWorkspace();
  return useMemo(() => {
    if (cells && Object.hasOwn(cells, prop.id)) return cells[prop.id]!;
    // The property panel of a single page has no enclosing database view.
    const values = hasComputed(database)
      ? computedValues({ state, databaseId: row.parentId ?? '' }, database, [row], dateKey(new Date()))
      : null;
    return cellValue(prop, row, values);
  }, [cells, database, prop, row, state]);
}
