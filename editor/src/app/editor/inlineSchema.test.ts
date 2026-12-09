// @vitest-environment happy-dom
import { getSchema } from '@tiptap/core';
import { DOMParser, DOMSerializer } from '@tiptap/pm/model';
import { describe, expect, it } from 'vitest';
import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { createExtensions } from './extensions';

const schema = getSchema(createExtensions({
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  onBlockMenu: () => {}, resolvePage: () => null,
}));

type Tree = { type?: string; attrs?: Record<string, unknown>; content?: Tree[]; marks?: Tree[] };
function inlineParts(tree: Tree): unknown[] {
  const result: unknown[] = [];
  if (tree.type === 'htmlInline' || tree.type === 'footnoteRef') result.push({ type: tree.type, attrs: tree.attrs });
  if (tree.type === 'link') result.push({ type: tree.type, attrs: Object.fromEntries(
    ['title', 'ref', 'shortcut'].filter((key) => tree.attrs?.[key] != null).map((key) => [key, tree.attrs?.[key]]),
  ) });
  for (const child of [...(tree.content ?? []), ...(tree.marks ?? [])]) result.push(...inlineParts(child));
  return result;
}

const fixtures = resolve(process.cwd(), '../spec/fixtures/e2');
describe('inline schema', () => {
  for (const name of readdirSync(fixtures)) {
    const path = resolve(fixtures, name, 'expected.json');
    let doc: Tree;
    try { doc = JSON.parse(readFileSync(path, 'utf8')) as Tree; } catch { continue; }
    if (inlineParts(doc).length === 0) continue;
    it(`preserves inline nodes and link attributes in ${name}`, () => {
      expect(inlineParts(schema.nodeFromJSON(doc).toJSON() as Tree)).toEqual(inlineParts(doc));
    });
  }

  it('round trips marked inline atoms and link attributes through clipboard HTML safely', () => {
    const original = schema.nodeFromJSON({ type: 'doc', content: [{ type: 'paragraph', content: [
      { type: 'htmlInline', attrs: { html: '<img src=x onerror=alert(1)>' }, marks: [{ type: 'bold' }] },
      { type: 'footnoteRef', attrs: { label: 'note' }, marks: [{ type: 'italic' }] },
      { type: 'text', text: 'link', marks: [{ type: 'link', attrs: { href: '/x', title: 'title', ref: '', shortcut: true } }] },
    ] }] });
    const container = document.createElement('div');
    container.append(DOMSerializer.fromSchema(schema).serializeFragment(original.content));
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('[data-e2-html-inline]')?.textContent).toBe('<img src=x onerror=alert(1)>');
    expect(container.querySelector('sup')?.textContent).toBe('note');
    expect(DOMParser.fromSchema(schema).parse(container).toJSON()).toEqual(original.toJSON());
  });
});
