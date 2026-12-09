// @vitest-environment happy-dom
// The layout fixture must survive an editor load and write after an edit outside the layout constructs.
import { getSchema, type JSONContent } from '@tiptap/core';
import { afterEach, describe, expect, it } from 'vitest';
import { createExtensions } from './extensions';
import { colwidthsToTableWidths, tableWidthsToColwidths } from './TableLayout';
import expected from '../../../../spec/fixtures/m4b-layout-tree/expected.json';
import { makeKit, insideBlock } from '../../bridge/testkit';
import type { Kit } from '../../bridge/testkit';
import type { DocNode } from '../../core/model';

const tree = expected.tree as unknown as DocNode;
const schema = getSchema(createExtensions({
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  onBlockMenu: () => {}, resolvePage: () => null,
}));

// Only null and schema-default attributes and empty attrs are dropped.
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

function typesOf(node: DocNode, found: string[] = []): string[] {
  found.push(node.type);
  node.content?.forEach((child) => typesOf(child, found));
  return found;
}

let kits: Kit[] = [];
function open(doc: DocNode = tree): Kit {
  const kit = makeKit(doc);
  kits.push(kit);
  return kit;
}
afterEach(() => {
  for (const kit of kits) if (!kit.editor.isDestroyed) kit.destroy();
  kits = [];
});

// the whole document as the host would store it, taken from the conflictState request the session sends
async function stored(kit: Kit): Promise<DocNode> {
  kit.ackOutcome(kit.writes.at(-1)!, 'conflict', { conflict: { file: 'Layout (conflict).md' } });
  await Promise.resolve();
  return kit.requests.at(-1)!.doc;
}

describe('Layout.md in the schema', () => {
  it('is made of the typed nodes, with rawBlock only for the audio line', () => {
    const top = tree.content!.map((node) => node.type);
    expect(top).toEqual(['columns', 'figure', 'table', 'image', 'rawBlock', 'htmlEmbed', 'paragraph']);
    const raw = tree.content!.filter((node) => node.type === 'rawBlock');
    expect(raw).toHaveLength(1);
    expect(String(raw[0]!.attrs?.text)).toMatch(/^<audio /);
    for (const type of typesOf(tree)) expect(type === 'doc' || schema.nodes[type] || schema.marks[type], type).toBeTruthy();
  });

  it('enters the schema with every attribute equal (canonical equality)', () => {
    expect(canon(schema.nodeFromJSON(tree).toJSON())).toEqual(canon(tree));
    const columns = schema.nodeFromJSON(tree).child(0);
    expect([columns.child(0).attrs.width, columns.child(1).attrs.width]).toEqual([2, 1]);
    const figure = schema.nodeFromJSON(tree).child(1);
    expect(figure.attrs.align).toBe('left');
    expect(figure.child(1).textContent).toBe('A bold caption.');
    const table = schema.nodeFromJSON(tree).child(2);
    expect(table.attrs.widths).toEqual([120, 200, 80]);
    expect(table.attrs.align).toEqual(['left', 'center', 'right']);
  });

  it('survives the load conversion of TableLayout, cell widths included', () => {
    const loaded = tableWidthsToColwidths(tree);
    const cells = loaded.content![2]!.content!.flatMap((row) => row.content!.map((cell) => cell.attrs?.colwidth));
    expect(cells).toEqual([[120], [200], [80], [120], [200], [80]]);
    expect(canon(colwidthsToTableWidths(loaded))).toEqual(canon(tree));
    expect(canon(schema.nodeFromJSON(loaded as JSONContent).toJSON())).toBeTruthy();
  });

  it('loads into the editor as it is, without a write', () => {
    const kit = open();
    expect(kit.session.phase).toBe('clean');
    expect(kit.editor.isEditable).toBe(true);
    expect(kit.session.savedBlockCount(kit.editor.state)).toBe(7);
    expect(kit.writes).toHaveLength(0);
    kit.type(6, 0, 'x');
    kit.editor.commands.deleteRange({ from: insideBlock(kit.editor, 6, 0), to: insideBlock(kit.editor, 6, 1) });
    expect(kit.session.phase).toBe('clean');
    expect(kit.flush()).toEqual({ requestId: null, dirty: false });
    expect(kit.writes).toHaveLength(0);
  });

  it('writes the same tree after an edit of the unrelated paragraph (TableLayout conversion included)', async () => {
    const kit = open();
    kit.type(6, 'This unrelated paragraph is available for editing.'.length, ' extra');
    expect(kit.flush().requestId).not.toBeNull();
    expect(kit.writes).toHaveLength(1);
    expect(kit.writes[0]!.blocks).toHaveLength(1);
    const doc = await stored(kit);
    const edited = structuredClone(tree);
    edited.content![6]!.content![0]!.text += ' extra';
    expect(canon(doc)).toEqual(canon(edited));
    expect(doc.content![2]!.attrs!.widths).toEqual([120, 200, 80]);
    expect(JSON.stringify(doc.content![2]).includes('colwidth')).toBe(false);
  });
});

describe('the layout edits of the scenario, in the editor', () => {
  it('a resized table column is written as the table widths of the core tree', () => {
    const kit = open();
    const { doc } = kit.editor.state;
    let tablePos = 0;
    for (let i = 0; i < 2; i++) tablePos += doc.child(i).nodeSize;
    const tr = kit.editor.state.tr;
    doc.child(2).descendants((node, pos) => {
      if (node.type.name === 'tableHeader' && node.attrs.colwidth?.[0] === 120) tr.setNodeMarkup(tablePos + 1 + pos, undefined, { ...node.attrs, colwidth: [170] });
      if (node.type.name === 'tableCell' && node.attrs.colwidth?.[0] === 120) tr.setNodeMarkup(tablePos + 1 + pos, undefined, { ...node.attrs, colwidth: [170] });
    });
    kit.editor.view.dispatch(tr);
    expect(kit.flush().requestId).not.toBeNull();
    const block = kit.writes[0]!.blocks[0]!;
    expect(block.node.type).toBe('table');
    expect(block.node.attrs).toMatchObject({ widths: [170, 200, 80] });
    expect(canon(block.node)).toEqual(canon({ ...tree.content![2]!, attrs: { ...tree.content![2]!.attrs, widths: [170, 200, 80] } }));
  });

  it('right alignment and a bold word in the caption are written as one figure block', () => {
    const kit = open();
    const figure = kit.editor.state.doc.child(1);
    const pos = kit.editor.state.doc.child(0).nodeSize + 1 + figure.child(0).nodeSize + 1;
    const end = pos + figure.child(1).content.size;
    expect(kit.editor.commands.setTextSelection(end)).toBe(true);
    expect(kit.editor.commands.setImageAlign('right')).toBe(true);
    kit.editor.commands.insertContent(' ');
    kit.editor.commands.toggleBold();
    kit.editor.commands.insertContent('added');
    kit.editor.commands.toggleBold();
    expect(kit.flush().requestId).not.toBeNull();
    const block = kit.writes[0]!.blocks[0]!;
    expect(block.node.type).toBe('figure');
    expect(block.node.attrs?.align).toBe('right');
    const caption = block.node.content![1]!.content!;
    // the shape `layout_edits_change_only_their_own_constructs` writes (crates/core/tests/writeback_tree.rs)
    expect(caption).toEqual([
      { type: 'text', text: 'A ' },
      { type: 'text', marks: [{ type: 'bold' }], text: 'bold' },
      { type: 'text', text: ' caption. ' },
      { type: 'text', marks: [{ type: 'bold' }], text: 'added' },
    ]);
  });

  it('a resized column is written as the column widths of the core tree', () => {
    const kit = open();
    const columns = kit.editor.state.doc.child(0);
    const tr = kit.editor.state.tr;
    tr.setNodeMarkup(1, undefined, { ...columns.child(0).attrs, width: 2.5 });
    tr.setNodeMarkup(1 + columns.child(0).nodeSize, undefined, { ...columns.child(1).attrs, width: 0.5 });
    kit.editor.view.dispatch(tr);
    expect(kit.flush().requestId).not.toBeNull();
    const written = kit.writes[0]!.blocks[0]!.node;
    expect(written.type).toBe('columns');
    expect(written.content!.map((column) => column.attrs?.width)).toEqual([2.5, 0.5]);
  });
});
