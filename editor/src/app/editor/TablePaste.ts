import { Extension } from '@tiptap/core';
import { Fragment, Slice, type Node as PmNode, type Schema } from '@tiptap/pm/model';
import { Plugin, TextSelection } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import type { PageId } from '../../core/model';
import { reservedPropertyName } from '../../core/loader';
import { getHost } from '../../host/EditorHost';
import { newPageId } from '../../host/files';
import { t } from '../i18n';
import { createPastePopup, type PasteMenuItem } from './PasteMenu';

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

const MAX_DATABASE_CELLS = 2000;
// Mirrors MAX_FILES in crates/core/src/starter.rs, the most files page.createFromFolder accepts.
const MAX_DATABASE_FILES = 200;
const RESERVED_KEYS = new Set([
  'title', 'icon', 'kind', 'tags', 'tag', 'database', 'cover', 'id', 'order', 'favorite', 'hidetasks', 'aliases',
]);

function rowsFromTable(table: PmNode): string[][] {
  const rows: string[][] = [];
  table.forEach((row) => {
    if (row.type.name !== 'tableRow') return;
    const cells: string[] = [];
    row.forEach((cell) => cells.push(blockText(cell)));
    rows.push(cells);
  });
  return rows;
}

function firstTable(content: Fragment): PmNode | null {
  let found: PmNode | null = null;
  content.descendants((node) => {
    if (found) return false;
    if (node.type.name === 'table') {
      found = node;
      return false;
    }
    return true;
  });
  return found;
}

function tableRangeNear(doc: PmNode, anchor: number): { from: number; to: number; node: PmNode } | null {
  const pos = Math.max(0, Math.min(anchor, doc.content.size));
  let best: { from: number; to: number; node: PmNode; distance: number } | null = null;
  doc.descendants((node, offset) => {
    if (node.type.name !== 'table') return true;
    const from = offset;
    const to = offset + node.nodeSize;
    const distance = pos < from ? from - pos : pos > to ? pos - to : 0;
    if (!best
      || distance < best.distance
      || (distance === best.distance && node.nodeSize < best.node.nodeSize)) {
      best = { from, to, node, distance };
    }
    return true;
  });
  return best;
}

function utf8Length(text: string): number {
  let bytes = 0;
  for (const char of text) {
    const code = char.codePointAt(0)!;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
  }
  return bytes;
}

function safeFileName(title: string, maxLength: number): string {
  let clean = '';
  let gap = false;
  for (const char of title) {
    const code = char.codePointAt(0)!;
    if (/\s/.test(char) || code <= 0x1f || '<>:"/\\|?*#^[]'.includes(char)) {
      gap = clean.length > 0;
      continue;
    }
    if (gap) {
      clean += ' ';
      gap = false;
    }
    clean += char;
  }
  clean = clean.replace(/^[. ]+|[. ]+$/g, '');
  let stem = clean;
  while (stem && (stem.length > maxLength || utf8Length(stem) > 240)) {
    const chars = [...stem];
    chars.pop();
    stem = chars.join('').trimEnd();
  }
  if (!stem || /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(stem)) return 'Untitled';
  return stem;
}

function uniqueStem(raw: string, used: Set<string>): string {
  const base = safeFileName(raw, 120);
  let name = base;
  for (let n = 2; used.has(name.toLowerCase()); n++) name = `${base} ${n}`;
  used.add(name.toLowerCase());
  return name;
}

function yamlString(value: string): string {
  return JSON.stringify(value);
}

interface DatabaseFiles {
  title: string;
  files: { path: string; text: string }[];
}

function buildDatabaseFiles(pageTitle: string, rows: string[][]): DatabaseFiles {
  const title = `${pageTitle.trim() || t('page.untitled')} table`;
  const root = safeFileName(title, 120);
  const width = rows.reduce((largest, row) => Math.max(largest, row.length), 0);
  const header = rows[0] ?? [];
  const usedProps = new Set<string>();
  const props: { id: string; name: string }[] = [];
  for (let column = 1; column < width; column++) {
    let base = (header[column] ?? '').trim() || `Column ${column + 1}`;
    base = base.slice(0, 200);
    const taken = (name: string) =>
      usedProps.has(name.toLowerCase()) || RESERVED_KEYS.has(name.toLowerCase()) || reservedPropertyName(name);
    let name = base;
    if (taken(name)) {
      let n = 2;
      while (taken(`${base} ${n}`)) n++;
      name = `${base} ${n}`;
    }
    usedProps.add(name.toLowerCase());
    props.push({ id: `p${column}`, name });
  }

  const rootLines = ['---', 'kind: "database"', 'database:'];
  if (props.length) {
    rootLines.push('  properties:');
    for (const prop of props) {
      rootLines.push(`    - {id: ${yamlString(prop.id)}, name: ${yamlString(prop.name)}, type: "text"}`);
    }
  } else {
    rootLines.push('  properties: []');
  }
  rootLines.push('  views:', '    - {id: "table", name: "Table", type: "table"}', '---', '');
  const files = [{ path: `${root}.md`, text: rootLines.join('\n') }];

  const usedRows = new Set<string>();
  for (const row of rows.slice(1)) {
    const rawTitle = (row[0] ?? '').trim();
    const stem = uniqueStem(rawTitle || 'Untitled', usedRows);
    const lines = ['---'];
    if (rawTitle && rawTitle !== stem) lines.push(`title: ${yamlString(rawTitle)}`);
    for (let column = 1; column < width; column++) {
      const prop = props[column - 1];
      if (!prop) continue;
      lines.push(`${yamlString(prop.name)}: ${yamlString(row[column] ?? '')}`);
    }
    lines.push('---', '');
    files.push({ path: `${root}/${stem}.md`, text: lines.join('\n') });
  }
  return { title, files };
}

export interface TablePasteOptions {
  currentPage(): { id: PageId; title: string } | null;
}

function replaceTableWithLink(view: EditorView, range: { from: number; to: number }, id: PageId, label: string): void {
  const { schema } = view.state;
  const chip = schema.nodes.pageLink?.create({ id, label, anchor: null });
  const paragraph = schema.nodes.paragraph;
  if (!chip || !paragraph) return;
  view.dispatch(view.state.tr.replaceWith(range.from, range.to, paragraph.create(null, chip)).scrollIntoView());
}

function pasteSlice(view: EditorView, slice: Slice, from: number): number {
  const tr = view.state.tr;
  const single = slice.openStart === 0 && slice.openEnd === 0 && slice.content.childCount === 1
    ? slice.content.firstChild
    : null;
  if (single) tr.replaceSelectionWith(single, false);
  else tr.replaceSelection(slice);
  tr.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste');
  view.dispatch(tr);
  return tr.mapping.map(from, -1);
}

export const TablePaste = Extension.create<TablePasteOptions>({
  name: 'tablePaste',
  addOptions() {
    return { currentPage: () => null };
  },
  addProseMirrorPlugins() {
    const menu = createPastePopup();
    const { currentPage } = this.options;

    function showTableMenu(
      view: EditorView,
      rows: string[][],
      pastedDoc: PmNode,
      tableAction: () => void,
      replaceLink: (id: PageId, label: string) => void,
      keepText: boolean,
    ) {
      const items: PasteMenuItem[] = [
        { label: t('editor.pasteTable'), run: tableAction },
      ];
      const cells = rows.reduce((count, row) => count + row.length, 0);
      // One root database file plus one file per data row.
      const files = rows.length;
      if (cells <= MAX_DATABASE_CELLS && files <= MAX_DATABASE_FILES) {
        items.push({
          label: t('editor.pasteDatabase'),
          run() {
            if (!view.state.doc.eq(pastedDoc)) return;
            const page = currentPage();
            if (!page) return;
            const built = buildDatabaseFiles(page.title, rows);
            const id = newPageId();
            const result = getHost().execute([{
              type: 'page.createFromFolder',
              id,
              parentId: page.id,
              now: Date.now(),
              files: built.files,
              title: built.title,
              literal: true,
            }]);
            if (!result.ok) return;
            replaceLink(id, built.title);
          },
        });
      }
      if (keepText) items.push({ label: t('editor.pasteKeepText'), run() {} });
      menu.show(view, items);
    }

    return [new Plugin({
      props: {
        transformPasted(slice, view) {
          const content = transformTables(slice.content, view.state.schema);
          return content === slice.content ? slice : new Slice(content, slice.openStart, slice.openEnd);
        },
        handlePaste(view, event, slice) {
          menu.close();
          const clipboard = event.clipboardData;
          if (!clipboard) return false;
          const { selection } = view.state;
          const { $from } = selection;
          const inCode = $from.parent.type.spec.code
            || (view.state.storedMarks ?? $from.marks()).some((mark) => mark.type.spec.code);

          if (clipboard.getData('text/html')) {
            if (inCode) return false;
            const pasted = firstTable(slice.content);
            if (!pasted) return false;
            const from = selection.from;
            const anchor = pasteSlice(view, slice, from);
            const range = tableRangeNear(view.state.doc, anchor);
            if (!range) return true;
            const rows = rowsFromTable(range.node);
            const pastedDoc = view.state.doc;
            showTableMenu(view, rows, pastedDoc, () => {}, (id, label) => {
              replaceTableWithLink(view, range, id, label);
            }, false);
            return true;
          }

          const text = clipboard.getData('text/plain');
          if (!text || inCode) return false;

          const tsv = parseTsv(text);
          if (tsv) {
            const table = tableFromRows(view.state.schema, tsv);
            if (!table) return false;
            const from = selection.from;
            const tr = view.state.tr.replaceSelection(new Slice(Fragment.from(table), 0, 0)).scrollIntoView();
            view.dispatch(tr);
            const anchor = tr.mapping.map(from, -1);
            const range = tableRangeNear(view.state.doc, anchor);
            if (!range) return true;
            const pastedDoc = view.state.doc;
            showTableMenu(view, tsv, pastedDoc, () => {}, (id, label) => {
              replaceTableWithLink(view, range, id, label);
            }, false);
            return true;
          }

          const csv = parseCsv(text);
          if (!csv) return false;
          const table = tableFromRows(view.state.schema, csv);
          if (!table) return false;

          const { from, to } = selection;
          const inserted = view.state.tr.replaceSelection(slice);
          view.dispatch(inserted.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'));
          const pastedDoc = view.state.doc;
          showTableMenu(view, csv, pastedDoc, () => {
            if (!view.state.doc.eq(inserted.doc)) return;
            const tr = view.state.tr;
            for (let i = inserted.steps.length - 1; i >= 0; i--) {
              tr.step(inserted.steps[i]!.invert(inserted.docs[i]!));
            }
            tr.setSelection(TextSelection.create(tr.doc, from, to));
            tr.replaceSelection(new Slice(Fragment.from(table), 0, 0));
            view.dispatch(tr.scrollIntoView());
          }, (id, label) => {
            if (!view.state.doc.eq(inserted.doc)) return;
            const chip = view.state.schema.nodes.pageLink?.create({ id, label, anchor: null });
            if (!chip) return;
            const tr = view.state.tr;
            for (let i = inserted.steps.length - 1; i >= 0; i--) {
              tr.step(inserted.steps[i]!.invert(inserted.docs[i]!));
            }
            tr.setSelection(TextSelection.create(tr.doc, from, to));
            const $at = tr.doc.resolve(from);
            if ($at.parent.inlineContent) tr.replaceSelectionWith(chip);
            else tr.replaceWith(from, to, view.state.schema.nodes.paragraph!.create(null, chip));
            view.dispatch(tr.scrollIntoView());
          }, true);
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
