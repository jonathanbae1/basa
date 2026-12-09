import type { Node as ProseMirrorNode } from '@tiptap/pm/model';
import { TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state';
import { TableMap, findTable, moveTableRow, moveTableColumn, addRow, addColumn, removeRow, removeColumn } from '@tiptap/pm/tables';

export interface TableShape { rows: number; columns: number; headerColumn: boolean; merged: boolean }

function context(state: EditorState, tablePos: number) {
  const table = state.doc.nodeAt(tablePos);
  if (!table || table.type.spec.tableRole !== 'table') return null;
  const map = TableMap.get(table);
  const headerColumn = map.height > 1 && Array.from({ length: map.height - 1 }, (_, i) =>
    table.nodeAt(map.map[(i + 1) * map.width]!)?.type.spec.tableRole === 'header_cell').every(Boolean);
  const merged = new Set(map.map).size !== map.map.length;
  return { table, map, tableStart: tablePos + 1, headerColumn, merged, left: 0, right: map.width, top: 0, bottom: map.height };
}

export function tableShape(state: EditorState, tablePos: number): TableShape | null {
  const ctx = context(state, tablePos);
  return ctx && { rows: ctx.map.height, columns: ctx.map.width, headerColumn: ctx.headerColumn, merged: ctx.merged };
}

export function cellAt(state: EditorState, pos: number): { tablePos: number; row: number; column: number } | null {
  if (pos < 0 || pos > state.doc.content.size) return null;
  const $pos = state.doc.resolve(pos);
  const found = findTable($pos);
  if (!found) return null;
  for (let depth = $pos.depth; depth > 0; depth--) {
    const role = $pos.node(depth).type.spec.tableRole;
    if (role === 'cell' || role === 'header_cell') {
      const rect = TableMap.get(found.node).findCell($pos.before(depth) - found.start);
      return { tablePos: found.pos, row: rect.top, column: rect.left };
    }
  }
  return null;
}

function valid(index: number, end: number): boolean {
  return Number.isInteger(index) && index >= 0 && index < end;
}

function finish(tr: Transaction, tablePos: number, headerColumn: boolean, row: number, column: number, order?: (number | null)[]): Transaction {
  let table = tr.doc.nodeAt(tablePos)!;
  let map = TableMap.get(table);
  let widths: number[] | null = null;
  if (order) {
    const oldAlign = table.attrs.align as unknown;
    const oldWidths = table.attrs.widths as unknown;
    const align = Array.isArray(oldAlign) ? order.map((i) => i == null ? null : oldAlign[i] ?? null) : oldAlign;
    widths = Array.isArray(oldWidths) ? order.map((i) => {
      const value = i == null ? 100 : oldWidths[i];
      return typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.max(1, Math.round(value)) : 100;
    }) : null;
    tr.setNodeMarkup(tablePos, undefined, { ...table.attrs, align, widths: widths ?? oldWidths });
    table = tr.doc.nodeAt(tablePos)!;
    map = TableMap.get(table);
  }
  const seen = new Set<number>();
  for (let r = 0; r < map.height; r++) for (let c = 0; c < map.width; c++) {
    const offset = map.map[r * map.width + c]!;
    if (seen.has(offset)) continue;
    seen.add(offset);
    const cell = table.nodeAt(offset)!;
    const type = r === 0 || (headerColumn && c === 0) ? tr.doc.type.schema.nodes.tableHeader! : tr.doc.type.schema.nodes.tableCell!;
    const colwidth = widths ? widths.slice(c, c + cell.attrs.colspan) : cell.attrs.colwidth;
    if (cell.type !== type || (widths && JSON.stringify(cell.attrs.colwidth) !== JSON.stringify(colwidth))) {
      tr.setNodeMarkup(tablePos + 1 + offset, type, { ...cell.attrs, colwidth });
    }
  }
  table = tr.doc.nodeAt(tablePos)!;
  map = TableMap.get(table);
  const offset = map.map[Math.min(row, map.height - 1) * map.width + Math.min(column, map.width - 1)]!;
  tr.setSelection(TextSelection.near(tr.doc.resolve(tablePos + 1 + offset + 1), 1));
  return tr;
}

function columnOrder(count: number): (number | null)[] { return Array.from({ length: count }, (_, i) => i); }

export function insertRow(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || !valid(index, ctx.map.height + 1)) return null;
  return finish(addRow(state.tr, ctx, index), tablePos, ctx.headerColumn, index, 0);
}

export function insertColumn(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || !valid(index, ctx.map.width + 1)) return null;
  const order = columnOrder(ctx.map.width); order.splice(index, 0, null);
  return finish(addColumn(state.tr, ctx, index), tablePos, ctx.headerColumn, 0, index, order);
}

export function moveRow(state: EditorState, tablePos: number, from: number, to: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.merged || !valid(from, ctx.map.height) || !valid(to, ctx.map.height) || from === to) return null;
  let result: Transaction | null = null;
  // The table helpers inspect the selection as well as their explicit position.
  const selected = state.apply(state.tr.setSelection(TextSelection.near(state.doc.resolve(tablePos + 1 + ctx.map.map[0]! + 1))));
  moveTableRow({ from, to, select: false, pos: tablePos + 2 })(selected, (tr) => { result = tr; });
  return result && finish(result, tablePos, ctx.headerColumn, to, 0);
}

export function moveColumn(state: EditorState, tablePos: number, from: number, to: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.merged || !valid(from, ctx.map.width) || !valid(to, ctx.map.width) || from === to) return null;
  let result: Transaction | null = null;
  const selected = state.apply(state.tr.setSelection(TextSelection.near(state.doc.resolve(tablePos + 1 + ctx.map.map[0]! + 1))));
  moveTableColumn({ from, to, select: false, pos: tablePos + 2 })(selected, (tr) => { result = tr; });
  const order = columnOrder(ctx.map.width); order.splice(to, 0, order.splice(from, 1)[0]!);
  return result && finish(result, tablePos, ctx.headerColumn, 0, to, order);
}

export function duplicateRow(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.merged || !valid(index, ctx.map.height)) return null;
  const tr = addRow(state.tr, ctx, index + 1);
  const table = tr.doc.nodeAt(tablePos)!;
  let rowPos = tablePos + 1;
  for (let i = 0; i <= index; i++) rowPos += table.child(i).nodeSize;
  tr.replaceWith(rowPos, rowPos + table.child(index + 1).nodeSize, ctx.table.child(index));
  return finish(tr, tablePos, ctx.headerColumn, index + 1, 0);
}

export function duplicateColumn(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.merged || !valid(index, ctx.map.width)) return null;
  const tr = addColumn(state.tr, ctx, index + 1);
  const table = tr.doc.nodeAt(tablePos)!;
  const map = TableMap.get(table);
  for (let row = map.height - 1; row >= 0; row--) {
    const source = ctx.table.nodeAt(ctx.map.map[row * ctx.map.width + index]!) as ProseMirrorNode;
    const pos = tablePos + 1 + map.map[row * map.width + index + 1]!;
    tr.replaceWith(pos, pos + tr.doc.nodeAt(pos)!.nodeSize, source);
  }
  const order = columnOrder(ctx.map.width); order.splice(index + 1, 0, index);
  return finish(tr, tablePos, ctx.headerColumn, 0, index + 1, order);
}

export function deleteRow(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.map.height === 1 || !valid(index, ctx.map.height)) return null;
  const tr = state.tr; removeRow(tr, ctx, index);
  return finish(tr, tablePos, ctx.headerColumn, index, 0);
}

export function deleteColumn(state: EditorState, tablePos: number, index: number): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.map.width === 1 || !valid(index, ctx.map.width)) return null;
  const tr = state.tr; removeColumn(tr, ctx, index);
  const order = columnOrder(ctx.map.width); order.splice(index, 1);
  return finish(tr, tablePos, ctx.headerColumn, 0, index, order);
}

export function setHeaderColumn(state: EditorState, tablePos: number, on: boolean): Transaction | null {
  const ctx = context(state, tablePos);
  if (!ctx || ctx.headerColumn === on) return null;
  return finish(state.tr, tablePos, on, 0, 0);
}
