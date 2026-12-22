import { parseWikiLink } from '../../core/markdown/parse';
import type { PropDef, PropValue } from '../../core/model';
import type { Command, Result } from '../../host/EditorHost';
import { newPageId } from '../../host/files';

export type ButtonAction =
  | { do: 'add'; into: string; template?: string; values?: Record<string, PropValue>; open?: boolean }
  | { do: 'set'; values: Record<string, PropValue> }
  | { do: 'insert'; markdown: string }
  | { do: 'open'; page: string };
export type ButtonDef = { label: string; actions: ButtonAction[] };

const object = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
const link = (v: unknown): v is string => typeof v === 'string' && /^\[\[[^\[\]]+\]\]$/.test(v) && !!v.slice(2, -2).trim();
const values = (v: unknown): v is Record<string, PropValue> => object(v) && Object.values(v).every(x => x === null || typeof x === 'string' || typeof x === 'boolean' || (typeof x === 'number' && Number.isFinite(x)) || (Array.isArray(x) && x.every(s => typeof s === 'string')));
const keys = (v: Record<string, unknown>, allowed: string[]) => Object.keys(v).every(k => allowed.includes(k));
export function parseButton(value: unknown): ButtonDef | null {
  if (!object(value) || !keys(value, ['label', 'actions']) || typeof value.label !== 'string' || !Array.isArray(value.actions)) return null;
  for (const a of value.actions) {
    if (!object(a)) return null;
    switch (a.do) {
      case 'add': if (!keys(a, ['do', 'into', 'template', 'values', 'open']) || !link(a.into) || (a.template !== undefined && !link(a.template)) || (a.values !== undefined && !values(a.values)) || (a.open !== undefined && typeof a.open !== 'boolean')) return null; break;
      case 'set': if (!keys(a, ['do', 'values']) || !values(a.values)) return null; break;
      case 'insert': if (!keys(a, ['do', 'markdown']) || typeof a.markdown !== 'string') return null; break;
      case 'open': if (!keys(a, ['do', 'page']) || !link(a.page)) return null; break;
      default: return null;
    }
  }
  return value as ButtonDef;
}

export interface ButtonContext {
  resolve(target: string): string | null;
  execute(commands: Command[]): Promise<Result<void>>;
  // `anchor` is the heading or the block the link names in the page
  open(id: string, anchor: string | null): void;
  insert(markdown: string): void;
  propertiesOf(databaseId: string): readonly PropDef[] | null;
  row?: { id: string; databaseId: string; values: Record<string, PropValue> };
  now?: () => Date;
}

export async function runButton(input: unknown, context: ButtonContext): Promise<Result<void>> {
  const button = parseButton(input);
  if (!button) return { ok: false, error: 'Invalid button definition' };
  const resolve = (text: string) => {
    const { target, anchor } = parseWikiLink(text.slice(2, -2), false);
    const id = context.resolve(target);
    if (!id) throw new Error(`Page not found: ${text}`);
    return { id, anchor };
  };
  const resolveValues = (databaseId: string, input: Record<string, PropValue>, date: Date, current: Record<string, PropValue> = {}): Record<string, PropValue> => {
    const properties = context.propertiesOf(databaseId) ?? [];
    const result: Record<string, PropValue> = {};
    for (const [key, value] of Object.entries(input)) {
      const prop = properties.find(item => item.id === key)
        ?? properties.find(item => item.name.toLowerCase() === key.toLowerCase());
      if (!prop) throw new Error(`Unknown property: ${key}`);
      if (['formula', 'created', 'edited', 'rollup', 'button'].includes(prop.type) || (prop.type === 'relation' && prop.relation?.reverseOf)) {
        throw new Error(`Property ${key} is computed`);
      }
      if (value === '@today') {
        if (prop.type !== 'date') throw new Error(`Property ${key} is not a date`);
        result[prop.id] = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
      } else if (value === '@toggle') {
        if (prop.type !== 'checkbox') throw new Error(`Property ${key} is not a checkbox`);
        result[prop.id] = !current[prop.id];
      } else if ((prop.type === 'select' || prop.type === 'multiSelect') && value !== null) {
        const optionId = (name: string): string => {
          const option = prop.options.find(item => item.id === name)
            ?? prop.options.find(item => item.name.toLowerCase() === name.toLowerCase());
          if (!option) throw new Error(`Unknown option "${name}" for property ${key}`);
          return option.id;
        };
        if (prop.type === 'select' && typeof value === 'string') result[prop.id] = optionId(value);
        else if (prop.type === 'multiSelect' && Array.isArray(value)) result[prop.id] = value.map(optionId);
        else throw new Error(`Invalid option value ${JSON.stringify(value)} for property ${key}`);
      } else result[prop.id] = value;
    }
    return result;
  };
  for (let i = 0; i < button.actions.length; i++) {
    const a = button.actions[i]!;
    try {
      const date = context.now?.() ?? new Date();
      const execute = async (command: Command) => {
        const result = await context.execute([command]);
        if (!result.ok) throw new Error(result.error);
      };
      switch (a.do) {
        case 'add': {
          const parentId = resolve(a.into).id;
          const values = a.values ? resolveValues(parentId, a.values, date) : undefined;
          const id = newPageId();
          if (a.template) {
            await execute({ type: 'page.createFromTemplate', id, parentId, templateId: resolve(a.template).id, now: date.getTime(), tzOffsetMinutes: -date.getTimezoneOffset() });
            if (values) await execute({ type: 'page.setProperties', id, values, now: date.getTime() });
          } else await execute({ type: 'page.create', id, parentId, now: date.getTime(), properties: values });
          if (a.open) context.open(id, null);
          break;
        }
        case 'set': {
          if (!context.row) throw new Error('Set requires a row button');
          const result = resolveValues(context.row.databaseId, a.values, date, context.row.values);
          await execute({ type: 'page.setProperties', id: context.row.id, values: result, now: date.getTime() });
          Object.assign(context.row.values, result);
          break;
        }
        case 'insert': context.insert(a.markdown); break;
        case 'open': {
          const { id, anchor } = resolve(a.page);
          context.open(id, anchor);
          break;
        }
      }
    } catch (error) {
      return { ok: false, error: `Action ${i + 1} (${a.do}) failed: ${error instanceof Error ? error.message : String(error)}` };
    }
  }
  return { ok: true, value: undefined };
}
