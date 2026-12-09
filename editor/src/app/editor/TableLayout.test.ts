import { getSchema } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { EditorState } from '@tiptap/pm/state';
import { describe, expect, it } from 'vitest';
import type { DocNode } from '../../core/loader';
import { colwidthsToTableWidths, tableLayout, tableWidthsToColwidths } from './TableLayout';

const cell = (text: string): DocNode => ({ type: 'tableCell', content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] });
const doc: DocNode = { type: 'doc', content: [{ type: 'table', attrs: { widths: [120, 200], align: ['left', 'right'] }, content: [
  { type: 'tableRow', content: [cell('a'), cell('b')] },
  { type: 'tableRow', content: [cell('c'), cell('d')] },
] }] };

describe('table width mapping', () => {
  it('loads widths into each row and stores only table widths', () => {
    const loaded = tableWidthsToColwidths(doc);
    expect(loaded.content?.[0]?.content?.[1]?.content?.[1]?.attrs?.colwidth).toEqual([200]);
    const stored = colwidthsToTableWidths(loaded);
    expect(stored.content?.[0]?.attrs).toEqual(doc.content?.[0]?.attrs);
    expect(stored.content?.[0]?.content?.[0]?.content?.[0]?.attrs?.colwidth).toBeUndefined();
    expect(doc.content?.[0]?.content?.[0]?.content?.[0]?.attrs).toBeUndefined();
  });

  it('maps a resize transaction back to table widths without changing alignment', () => {
    const schema = getSchema([StarterKit, Table, TableRow, TableHeader, TableCell, ...tableLayout]);
    const loaded = tableWidthsToColwidths(doc);
    // The alignment attribute is registered by the table extension in the app.
    const table = schema.nodeFromJSON(loaded.content![0]);
    let state = EditorState.create({ doc: schema.nodes.doc!.create(null, table) });
    const positions: number[] = [];
    state.doc.descendants((node, pos) => { if (node.type.name === 'tableCell') positions.push(pos); });
    let tr = state.tr;
    for (const pos of [positions[1]!, positions[3]!]) {
      const node = tr.doc.nodeAt(pos)!;
      tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, colwidth: [240] });
    }
    state = state.apply(tr);
    const resized = state.doc.toJSON() as DocNode;
    resized.content![0]!.attrs!.align = ['left', 'right'];
    const stored = colwidthsToTableWidths(resized);
    expect(stored.content![0]!.attrs).toMatchObject({ widths: [120, 240], align: ['left', 'right'] });
    expect(stored.content![0]!.content![0]!.content![1]!.attrs?.colwidth).toBeUndefined();
  });

  it('handles spans and fills an unmeasured column when first resized', () => {
    const table: DocNode = { type: 'table', content: [{ type: 'tableRow', content: [
      { ...cell('wide'), attrs: { colspan: 2, colwidth: [150, 0] } }, cell('last'),
    ] }] };
    expect(colwidthsToTableWidths(table).attrs?.widths).toEqual([150, 100, 100]);
    const reloaded = tableWidthsToColwidths(colwidthsToTableWidths(table));
    expect(reloaded.content![0]!.content![0]!.attrs?.colwidth).toEqual([150, 100]);
  });

  it('stores whole positive numbers, as a fractional drag position would otherwise lose the widths comment (LAY-3)', () => {
    const table: DocNode = { type: 'table', content: [{ type: 'tableRow', content: [
      { ...cell('a'), attrs: { colwidth: [168.5] } }, { ...cell('b'), attrs: { colwidth: [0.2] } },
    ] }] };
    expect(colwidthsToTableWidths(table).attrs?.widths).toEqual([169, 1]);
  });
});
