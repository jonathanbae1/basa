import { getSchema } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { EditorState, type Transaction } from '@tiptap/pm/state';
import { history, undo } from '@tiptap/pm/history';
import { describe, expect, it } from 'vitest';
import { blockSchema } from './BlockSchema';
import { tableLayout } from './TableLayout';
import { tableShape, cellAt, insertRow, insertColumn, moveRow, moveColumn, duplicateRow, duplicateColumn, deleteRow, deleteColumn, setHeaderColumn } from './tableCommands';

const schema = getSchema([StarterKit, Table, TableRow, TableHeader, TableCell, ...tableLayout, ...blockSchema]);
function makeState(rows = 3, columns = 3, headerColumn = false, merged = false): EditorState {
  const content = Array.from({ length: rows }, (_, r) => ({ type: 'tableRow', content: Array.from({ length: columns - (merged && r === 0 ? 1 : 0) }, (_, c) => ({
    type: r === 0 || (headerColumn && c === 0) ? 'tableHeader' : 'tableCell',
    attrs: { ...(merged && r === 0 && c === 0 ? { colspan: 2 } : {}), colwidth: merged && r === 0 && c === 0 ? [120, 200] : [[120, 200, 90][c] ?? 100] },
    content: [{ type: 'paragraph', content: [{ type: 'text', text: `${r}${c}` }] }],
  })) }));
  const table = schema.nodeFromJSON({ type: 'table', attrs: { align: ['left', null, 'right'].slice(0, columns), widths: [120, 200, 90].slice(0, columns) }, content });
  return EditorState.create({ doc: schema.nodes.doc!.create(null, table), plugins: [history()] });
}
function cells(state: EditorState): string[][] {
  const table = state.doc.child(0);
  return Array.from({ length: table.childCount }, (_, r) => Array.from({ length: table.child(r).childCount }, (_, c) => table.child(r).child(c).textContent));
}
function assertHeaders(state: EditorState, headerColumn: boolean) {
  const table = state.doc.child(0);
  for (let r = 0; r < table.childCount; r++) for (let c = 0; c < table.child(r).childCount; c++) {
    expect(table.child(r).child(c).type.name).toBe(r === 0 || (headerColumn && c === 0) ? 'tableHeader' : 'tableCell');
  }
}
function apply(state: EditorState, tr: Transaction | null): EditorState {
  expect(tr).not.toBeNull();
  return state.apply(tr!);
}

describe('table commands', () => {
  it('reports shape and the cell at a position', () => {
    const state = makeState();
    expect(tableShape(state, 0)).toEqual({ rows: 3, columns: 3, headerColumn: false, merged: false });
    expect(tableShape(state, 1)).toBeNull();
    expect(cellAt(state, 4)).toEqual({ tablePos: 0, row: 0, column: 0 });
    expect(cellAt(state, 0)).toBeNull();
  });

  it('inserts, moves, duplicates and deletes rows with the caret in the affected row', () => {
    const state = makeState();
    const inserted = apply(state, insertRow(state, 0, 1));
    expect(cells(inserted)).toEqual([['00', '01', '02'], ['', '', ''], ['10', '11', '12'], ['20', '21', '22']]);
    expect(cellAt(inserted, inserted.selection.from)).toMatchObject({ row: 1, column: 0 });
    const moved = apply(state, moveRow(state, 0, 1, 2));
    expect(cells(moved)).toEqual([['00', '01', '02'], ['20', '21', '22'], ['10', '11', '12']]);
    expect(cellAt(moved, moved.selection.from)).toMatchObject({ row: 2, column: 0 });
    const duplicated = apply(state, duplicateRow(state, 0, 1));
    expect(cells(duplicated)).toEqual([['00', '01', '02'], ['10', '11', '12'], ['10', '11', '12'], ['20', '21', '22']]);
    expect(cellAt(duplicated, duplicated.selection.from)).toMatchObject({ row: 2, column: 0 });
    const deleted = apply(state, deleteRow(state, 0, 1));
    expect(cells(deleted)).toEqual([['00', '01', '02'], ['20', '21', '22']]);
    expect(cellAt(deleted, deleted.selection.from)).toMatchObject({ row: 1, column: 0 });
    for (const result of [inserted, moved, duplicated, deleted]) assertHeaders(result, false);
  });

  it.each([false, true])('keeps header column %s on row swaps, including two rows', (headerColumn) => {
    for (const rows of [2, 3]) {
      const state = makeState(rows, 3, headerColumn);
      const result = apply(state, moveRow(state, 0, 1, 0));
      expect(cells(result)[0]).toEqual(['10', '11', '12']);
      assertHeaders(result, headerColumn);
      expect(tableShape(result, 0)?.headerColumn).toBe(headerColumn);
    }
  });

  it('sets and clears the header column', () => {
    const state = makeState();
    const on = apply(state, setHeaderColumn(state, 0, true));
    assertHeaders(on, true);
    const off = apply(on, setHeaderColumn(on, 0, false));
    assertHeaders(off, false);
  });

  it.each([
    ['insert', insertColumn, [1], ['left', null, null, 'right'], [120, 100, 200, 90], ['00', '', '01', '02'], 1],
    ['move', moveColumn, [0, 2], [null, 'right', 'left'], [200, 90, 120], ['01', '02', '00'], 2],
    ['duplicate', duplicateColumn, [1], ['left', null, null, 'right'], [120, 200, 200, 90], ['00', '01', '01', '02'], 2],
    ['delete', deleteColumn, [0], [null, 'right'], [200, 90], ['01', '02'], 0],
  ] as const)('%s column remaps alignment, widths, cells and caret', (_name, command, args, align, widths, firstRow, column) => {
    const state = makeState(3, 3, true);
    const tr = args.length === 2 ? moveColumn(state, 0, args[0], args[1]) : command(state, 0, args[0], 0);
    const result = apply(state, tr);
    const table = result.doc.child(0);
    expect(table.attrs.align).toEqual(align);
    expect(table.attrs.widths).toEqual(widths);
    expect(cells(result)[0]).toEqual(firstRow);
    for (let r = 0; r < table.childCount; r++) for (let c = 0; c < table.child(r).childCount; c++) expect(table.child(r).child(c).attrs.colwidth).toEqual([widths[c]]);
    assertHeaders(result, true);
    expect(cellAt(result, result.selection.from)).toMatchObject({ row: 0, column });
  });

  it('preserves absent widths', () => {
    const state = makeState();
    const table = state.doc.child(0);
    const without = state.apply(state.tr.setNodeMarkup(0, undefined, { ...table.attrs, widths: null }));
    expect(apply(without, insertColumn(without, 0, 1)).doc.child(0).attrs.widths).toBeNull();
  });

  it('refuses the only row or column and refuses moving or duplicating merged cells', () => {
    const row = makeState(1, 3);
    const column = makeState(3, 1);
    expect(deleteRow(row, 0, 0)).toBeNull();
    expect(deleteColumn(column, 0, 0)).toBeNull();
    const merged = makeState(3, 3, false, true);
    expect(tableShape(merged, 0)?.merged).toBe(true);
    expect(moveRow(merged, 0, 0, 1)).toBeNull();
    expect(moveColumn(merged, 0, 0, 1)).toBeNull();
    expect(duplicateRow(merged, 0, 0)).toBeNull();
    expect(duplicateColumn(merged, 0, 0)).toBeNull();
    expect(insertRow(merged, 0, 1)).not.toBeNull();
    expect(insertColumn(merged, 0, 1)).not.toBeNull();
    expect(deleteRow(merged, 0, 1)).not.toBeNull();
    expect(deleteColumn(merged, 0, 1)).not.toBeNull();
  });

  it('undoes each operation in one step', () => {
    const operations = [
      (s: EditorState) => insertRow(s, 0, 1), (s: EditorState) => insertColumn(s, 0, 1),
      (s: EditorState) => moveRow(s, 0, 1, 0), (s: EditorState) => moveColumn(s, 0, 0, 2),
      (s: EditorState) => duplicateRow(s, 0, 1), (s: EditorState) => duplicateColumn(s, 0, 1),
      (s: EditorState) => deleteRow(s, 0, 1), (s: EditorState) => deleteColumn(s, 0, 1),
      (s: EditorState) => setHeaderColumn(s, 0, true),
    ];
    for (const operation of operations) {
      const state = makeState();
      const changed = apply(state, operation(state));
      let restored = changed;
      expect(undo(changed, (tr) => { restored = changed.apply(tr); })).toBe(true);
      expect(restored.doc.eq(state.doc)).toBe(true);
    }
  });
});
