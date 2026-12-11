import { getSchema, type JSONContent } from '@tiptap/core';
import { Schema } from '@tiptap/pm/model';
import { describe, expect, it } from 'vitest';
import { createExtensions } from './extensions';
import corpus from './schema-corpus.json';

// These callbacks affect editor views and commands, not the schema.
const schema = getSchema(createExtensions({
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  onBlockMenu: () => {}, resolvePage: () => null,
}));

function canon(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canon);
  if (value === null || typeof value !== 'object') return value;
  const item = value as Record<string, unknown>;
  const type = typeof item.type === 'string' ? item.type : '';
  const defaults = (schema.nodes[type] ?? schema.marks[type])?.spec.attrs ?? {};
  return Object.fromEntries(Object.entries(item).flatMap(([key, child]) => {
    if (key === 'content' && Array.isArray(child) && child.length === 0) return [];
    if (key === 'attrs' && child && typeof child === 'object' && !Array.isArray(child)) {
      const attrs = Object.fromEntries(Object.entries(child).filter(([k, v]) =>
        v !== null && (!Object.hasOwn(defaults, k) || JSON.stringify(v) !== JSON.stringify(defaults[k]!.default)),
      ).map(([k, v]) => [k, canon(v)]));
      return Object.keys(attrs).length ? [[key, attrs]] : [];
    }
    return [[key, canon(child)]];
  }));
}

function roundTrip(doc: JSONContent, target = schema) {
  return canon(target.nodeFromJSON(doc).toJSON());
}

describe('fixture round trips', () => {
  for (const { name, doc } of corpus) {
    it(name, () => expect(roundTrip(doc)).toEqual(canon(doc)));
  }
});

type Control = { type: string; attr?: string; mark?: boolean };
function withoutControl({ type, attr, mark }: Control): Schema {
  let { nodes, marks } = schema.spec;
  if (mark) {
    const spec = marks.get(type);
    if (!spec) throw new Error(`Missing schema type ${type}`);
    if (attr) {
      const attrs = { ...spec.attrs };
      delete attrs[attr];
      marks = marks.update(type, { ...spec, attrs });
    } else marks = marks.remove(type);
  } else {
    const spec = nodes.get(type);
    if (!spec) throw new Error(`Missing schema type ${type}`);
    if (attr) {
      const attrs = { ...spec.attrs };
      delete attrs[attr];
      nodes = nodes.update(type, { ...spec, attrs });
    } else nodes = nodes.remove(type);
  }
  return new Schema({ nodes, marks, topNode: schema.spec.topNode });
}

// Controls require a corpus tree for each node type; layout attributes are covered by blockSchema.test.ts.
const corpusTypes = new Set<string>();
JSON.stringify(corpus, (key, value) => { if (key === 'type' && typeof value === 'string') corpusTypes.add(value); return value; });
const blockTypes = Object.values(schema.nodes)
  .filter((node) => node.isBlock && node.name !== 'doc' && corpusTypes.has(node.name))
  .map((node) => node.name);
const controls: Control[] = [
  { type: 'htmlInline' }, { type: 'footnoteRef' },
  ...['title', 'ref', 'shortcut'].flatMap((attr) => [
    { type: 'link', attr, mark: true }, { type: 'image', attr },
  ]),
  { type: 'table', attr: 'align' }, { type: 'taskItem', attr: 'state' }, { type: 'taskList', attr: 'checklist' },
  { type: 'doc', attr: 'definitions' },
  ...blockTypes.map((type) => ({ type, attr: 'blockId' })),
];
const schemaHasE2 = controls.every(({ type, attr, mark }) => {
  const spec = (mark ? schema.marks[type] : schema.nodes[type])?.spec;
  return !!spec && (!attr || Object.hasOwn(spec.attrs ?? {}, attr));
});

describe.skipIf(!schemaHasE2)('negative controls', () => {
  for (const control of controls) {
    it(`${control.type}${control.attr ? `.${control.attr}` : ''} is required`, () => {
      const reduced = withoutControl(control);
      const probes = corpus.flatMap(({ doc }) => {
        const probe = structuredClone(doc) as JSONContent;
        function markTarget(value: unknown): boolean {
          if (!value || typeof value !== 'object') return false;
          if (Array.isArray(value)) return value.some(markTarget);
          const item = value as Record<string, unknown>;
          if (item.type === control.type) {
            if (control.attr) {
              const sample = control.attr === 'shortcut' ? true
                : control.attr === 'align' ? ['left']
                : control.attr === 'definitions' ? [{ kind: 'link', label: 'x', source: '[x]: /x' }]
                : 'es3-probe';
              item.attrs = { ...(item.attrs as object), [control.attr]: sample };
            }
            return true;
          }
          return Object.values(item).some(markTarget);
        }
        return markTarget(probe) ? [probe] : [];
      });
      expect(probes.length).toBeGreaterThan(0);
      expect(probes.some((doc) => {
        let original: unknown;
        try { original = roundTrip(doc); } catch { return false; }
        try { return JSON.stringify(roundTrip(doc, reduced)) !== JSON.stringify(original); }
        catch { return true; }
      })).toBe(true);
    });
  }
});
