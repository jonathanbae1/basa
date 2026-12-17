import { Extension } from '@tiptap/core';
import { Fragment, Slice, type Node as PmNode, type Schema } from '@tiptap/pm/model';
import { Plugin, TextSelection } from '@tiptap/pm/state';
import { t } from '../i18n';
import { createPastePopup } from './PasteMenu';

const listBlocks: Record<string, true> = { bulletList: true, orderedList: true, taskList: true };

function emptyParagraph(schema: Schema): PmNode {
  return schema.nodes.paragraph!.create();
}

function blockText(node: PmNode): string {
  return node.textBetween(0, node.content.size, ' ', '\ufffc').replace(/\s+/g, ' ').trim();
}

// Pipe tables hold one paragraph per run of text (lines joined with <br>) and lists (written as HTML);
// any other block nested in a cell is flattened to text.
function cellContent(cell: PmNode, schema: Schema): Fragment {
  const blocks: PmNode[] = [];
  let paragraphs: PmNode[] = [];
  const flush = () => {
    if (!paragraphs.length) return;
    if (paragraphs.length === 1) {
      blocks.push(paragraphs[0]!);
    } else {
      const inline: PmNode[] = [];
      paragraphs.forEach((paragraph, index) => {
        if (index > 0) inline.push(schema.nodes.hardBreak!.create());
        paragraph.forEach((child) => inline.push(child));
      });
      blocks.push(schema.nodes.paragraph!.create(null, Fragment.fromArray(inline)));
    }
    paragraphs = [];
  };
  cell.forEach((child) => {
    if (child.type.name === 'paragraph') {
      paragraphs.push(child);
      return;
    }
    if (listBlocks[child.type.name]) {
      flush();
      blocks.push(child);
      return;
    }
    const text = blockText(child);
    if (text) paragraphs.push(schema.nodes.paragraph!.create(null, schema.text(text)));
  });
  flush();
  if (!blocks.length) return Fragment.from(emptyParagraph(schema));
  return Fragment.fromArray(blocks);
}

function blankCell(schema: Schema): { content: Fragment; header: boolean } {
  return { content: Fragment.from(emptyParagraph(schema)), header: false };
}

function normalizeTable(table: PmNode, schema: Schema): PmNode {
  const rowType = schema.nodes.tableRow;
  const headerType = schema.nodes.tableHeader;
  const cellType = schema.nodes.tableCell;
  if (!rowType || !headerType || !cellType) return table;

  const grid: { content: Fragment; header: boolean }[][] = [];
  const covered = new Set<string>();
  let width = 0;

  table.forEach((row) => {
    if (row.type !== rowType) return;
    const rowIndex = grid.length;
    const line: { content: Fragment; header: boolean }[] = [];
    let column = 0;
    row.forEach((cell) => {
      while (covered.has(`${rowIndex},${column}`)) {
        line[column] = blankCell(schema);
        column++;
      }
      const colspan = Math.max(1, Math.trunc(Number(cell.attrs.colspan) || 1));
      const rowspan = Math.max(1, Math.trunc(Number(cell.attrs.rowspan) || 1));
      const content = cellContent(cell, schema);
      const header = cell.type === headerType;
      for (let i = 0; i < colspan; i++) {
        line[column + i] = i === 0 ? { content, header } : blankCell(schema);
        if (rowspan > 1) {
          for (let r = 1; r < rowspan; r++) covered.add(`${rowIndex + r},${column + i}`);
        }
      }
      column += colspan;
      width = Math.max(width, column);
    });
    while (covered.has(`${rowIndex},${column}`)) {
      line[column] = blankCell(schema);
      column++;
      width = Math.max(width, column);
    }
    grid.push(line);
  });
  if (!grid.length) return table;
  width = Math.max(width, ...grid.map((line) => line.length));

  const headerColumn = grid.length > 1
    && grid.slice(1).every((line) => line[0]?.header && line.slice(1).every((cell) => !cell?.header));
  const rows = grid.map((line, rowIndex) => rowType.create(null, Array.from({ length: width }, (_, column) => {
    const cell = line[column] ?? blankCell(schema);
    const header = rowIndex === 0 || (headerColumn && column === 0);
    return (header ? headerType : cellType).create(null, cell.content);
  })));
  return table.type.create(table.attrs, Fragment.fromArray(rows));
}

function transformTables(fragment: Fragment, schema: Schema): Fragment {
  let changed = false;
  const children: PmNode[] = [];
  fragment.forEach((node) => {
    if (node.type.name === 'table') {
      const next = normalizeTable(node, schema);
      changed ||= next !== node;
      children.push(next);
      return;
    }
    if (node.content.size) {
      const content = transformTables(node.content, schema);
      if (content !== node.content) {
        changed = true;
        children.push(node.copy(content));
        return;
      }
    }
    children.push(node);
  });
  return changed ? Fragment.fromArray(children) : fragment;
}

function tableFromRows(schema: Schema, rows: string[][]): PmNode | null {
  const { table, tableRow, tableHeader, tableCell, paragraph } = schema.nodes;
  if (!table || !tableRow || !tableHeader || !tableCell || !paragraph) return null;
  const makeCell = (value: string, header: boolean) => {
    const content = value ? paragraph.create(null, schema.text(value)) : paragraph.create();
    return (header ? tableHeader : tableCell).create(null, content);
  };
  return table.create(null, rows.map((row, index) => tableRow.create(null, row.map((value) => makeCell(value, index === 0)))));
}

function textLines(text: string): string[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  if (lines.length && lines[lines.length - 1] === '') lines.pop();
  return lines;
}

export function parseTsv(text: string): string[][] | null {
  const rows = textLines(text);
  if (rows.length < 2) return null;
  const columns = rows[0]!.split('\t').length;
  if (columns < 2) return null;
  if (!rows.every((row) => row.split('\t').length === columns)) return null;
  return rows.map((row) => row.split('\t'));
}

export function parseCsvLine(line: string): string[] {
  const fields: string[] = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    const char = line[i]!;
    if (quoted) {
      if (char === '"') {
        if (line[i + 1] === '"') {
          field += '"';
          i++;
        } else quoted = false;
      } else field += char;
    } else if (char === '"') quoted = true;
    else if (char === ',') {
      fields.push(field);
      field = '';
    } else field += char;
  }
  fields.push(field);
  return fields;
}

export function parseCsv(text: string): string[][] | null {
  const rows = textLines(text);
  if (rows.length < 2) return null;
  const parsed = rows.map(parseCsvLine);
  const columns = parsed[0]!.length;
  if (columns < 2) return null;
  if (!parsed.every((row) => row.length === columns)) return null;
  return parsed;
}

export const TablePaste = Extension.create({
  name: 'tablePaste',
  addProseMirrorPlugins() {
    const menu = createPastePopup();
    return [new Plugin({
      props: {
        transformPasted(slice, view) {
          const content = transformTables(slice.content, view.state.schema);
          return content === slice.content ? slice : new Slice(content, slice.openStart, slice.openEnd);
        },
        handlePaste(view, event, slice) {
          menu.close();
          const clipboard = event.clipboardData;
          if (!clipboard || clipboard.getData('text/html')) return false;
          const text = clipboard.getData('text/plain');
          if (!text) return false;
          const { selection } = view.state;
          const { $from } = selection;
          if ($from.parent.type.spec.code
            || (view.state.storedMarks ?? $from.marks()).some((mark) => mark.type.spec.code)) return false;

          const tsv = parseTsv(text);
          if (tsv) {
            const table = tableFromRows(view.state.schema, tsv);
            if (!table) return false;
            view.dispatch(view.state.tr.replaceSelection(new Slice(Fragment.from(table), 0, 0)).scrollIntoView());
            return true;
          }

          const csv = parseCsv(text);
          if (!csv) return false;
          const table = tableFromRows(view.state.schema, csv);
          if (!table) return false;

          const { from, to } = selection;
          const inserted = view.state.tr.replaceSelection(slice);
          view.dispatch(inserted.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'));
          menu.show(view, [
            {
              label: t('editor.pasteTable'),
              run() {
                if (!view.state.doc.eq(inserted.doc)) return;
                const tr = view.state.tr;
                for (let i = inserted.steps.length - 1; i >= 0; i--) {
                  tr.step(inserted.steps[i]!.invert(inserted.docs[i]!));
                }
                tr.setSelection(TextSelection.create(tr.doc, from, to));
                tr.replaceSelection(new Slice(Fragment.from(table), 0, 0));
                view.dispatch(tr.scrollIntoView());
              },
            },
            { label: t('editor.pasteKeepText'), run() {} },
          ]);
          return true;
        },
        handleKeyDown(_view, event) {
          return menu.keyDown(event);
        },
      },
      view: () => ({
        update(view, previous) {
          if (previous.selection !== view.state.selection || previous.doc !== view.state.doc) menu.close();
        },
        destroy: menu.close,
      }),
    })];
  },
});
