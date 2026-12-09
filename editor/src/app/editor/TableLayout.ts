import { Extension } from '@tiptap/core';
import type { DocNode } from '../../core/loader';

// The Markdown tree stores widths on the table; ProseMirror's resize plugin uses cells.
function mapTables(node: DocNode, direction: 'load' | 'store'): DocNode {
  const content = node.content?.map((child) => mapTables(child, direction));
  if (node.type !== 'table' || !content) return { ...node, ...(content ? { content } : {}) };

  const widths = Array.isArray(node.attrs?.widths) ? node.attrs.widths as number[] : null;
  const occupied: number[] = [];
  const measured: number[] = [];
  let hasWidth = false;
  const rows = content.map((row) => {
    let column = 0;
    const cells = row.content?.map((cell) => {
      while ((occupied[column] ?? 0) > 0) column++;
      const colspan = Math.max(1, Number(cell.attrs?.colspan) || 1);
      const rowspan = Math.max(1, Number(cell.attrs?.rowspan) || 1);
      const cellWidths = Array.isArray(cell.attrs?.colwidth) ? cell.attrs.colwidth as number[] : null;
      for (let i = 0; i < colspan; i++) {
        occupied[column + i] = rowspan;
        const width = cellWidths?.[i];
        if (typeof width === 'number' && width > 0) {
          measured[column + i] = width;
          hasWidth = true;
        }
      }
      const attrs = { ...cell.attrs };
      if (direction === 'load' && widths) attrs.colwidth = widths.slice(column, column + colspan);
      if (direction === 'store') delete attrs.colwidth;
      column += colspan;
      return { ...cell, attrs };
    });
    for (let i = 0; i < occupied.length; i++) occupied[i] = Math.max(0, (occupied[i] ?? 0) - 1);
    return { ...row, ...(cells ? { content: cells } : {}) };
  });
  const attrs = { ...node.attrs };
  if (direction === 'store' && hasWidth) {
    const count = Math.max(occupied.length, widths?.length ?? 0);
    // LAY-3 stores positive whole numbers: a drag with a fractional pointer position would otherwise make the
    // core drop the whole widths comment
    attrs.widths = Array.from({ length: count }, (_, i) => Math.max(1, Math.round(measured[i] || widths?.[i] || 100)));
  }
  return { ...node, attrs, content: rows };
}

/** Convert a persisted document to the cell widths expected by the editor. */
export function tableWidthsToColwidths(doc: DocNode): DocNode {
  return mapTables(doc, 'load');
}

/** Convert editor cell widths back to the persisted table representation. */
export function colwidthsToTableWidths(doc: DocNode): DocNode {
  return mapTables(doc, 'store');
}

const TableWidths = Extension.create({
  name: 'tableWidths',
  addGlobalAttributes() {
    return [{ types: ['table'], attributes: { widths: { default: null, rendered: false } } }];
  },
});

export const tableLayout = [TableWidths];
