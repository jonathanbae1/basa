// @vitest-environment happy-dom
import { Editor, getSchema, type JSONContent } from '@tiptap/core';
import { afterEach, describe, expect, it } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { docToMarkdown } from '../../core/markdown/serialize';
import type { DocNode } from '../../core/model';
import { createExtensions } from './extensions';

const options = {
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  onBlockMenu: () => {}, resolvePage: () => null,
};
const schema = getSchema(createExtensions(options));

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

const editors: Editor[] = [];
function mount(content: JSONContent | string = '<p></p>'): Editor {
  const editor = new Editor({ element: document.body.appendChild(document.createElement('div')), extensions: createExtensions(options), content });
  editors.push(editor);
  return editor;
}

afterEach(() => {
  for (const editor of editors.splice(0)) {
    editor.view.dom.parentElement?.remove();
    editor.destroy();
  }
  document.body.replaceChildren();
});

function paste(editor: Editor, clipboard: { text?: string; html?: string }): Event {
  const payload: Record<string, string> = { 'text/plain': clipboard.text ?? '', 'text/html': clipboard.html ?? '' };
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', {
    value: { types: Object.keys(payload), files: [], getData: (type: string) => payload[type] ?? '' },
  });
  editor.view.dom.dispatchEvent(event);
  return event;
}

function press(editor: Editor, key: string) {
  editor.view.dom.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
}

function tableIn(node: unknown): JSONContent | undefined {
  if (!node || typeof node !== 'object') return undefined;
  const item = node as JSONContent;
  if (item.type === 'table') return item;
  for (const child of item.content ?? []) {
    const found = tableIn(child);
    if (found) return found;
  }
  return undefined;
}

function saved(editor: Editor): string {
  return docToMarkdown(editor.getJSON() as DocNode, { titleOf: () => null });
}

function roundTrip(editor: Editor): { markdown: string; table: JSONContent } {
  const markdown = saved(editor);
  const table = tableIn(editor.getJSON());
  expect(table).toBeDefined();
  const parsed = markdownToDoc(markdown) as DocNode;
  const parsedTable = tableIn(parsed);
  expect(parsedTable).toBeDefined();
  expect(canon(parsedTable)).toEqual(canon(table));
  expect(docToMarkdown(parsed, { titleOf: () => null })).toBe(markdown);
  return { markdown, table: table! };
}

const cellTypes = (table: JSONContent) =>
  (table.content ?? []).map((row) => (row.content ?? []).map((cell) => cell.type));

describe('pasting HTML tables', () => {
  it('reads a Google Sheets copy whose first row is <td> as a pipe table with a header row', () => {
    const editor = mount();
    const html = `<google-sheets-html-origin><meta charset="utf-8"><table xmlns="http://www.w3.org/1999/xhtml" cellspacing="0" cellpadding="0" dir="ltr" border="1" style="table-layout:fixed;font-size:10pt;font-family:Arial;width:0px;border-collapse:collapse;border:none"><colgroup><col width="100"/><col width="100"/></colgroup><tbody><tr style="height:21px"><td style="font-weight:bold">Name</td><td style="font-weight:bold">Score</td></tr><tr><td>Ada</td><td>10</td></tr><tr><td>Grace</td><td>20</td></tr></tbody></table></google-sheets-html-origin>`;
    paste(editor, { html, text: 'Name\tScore\nAda\t10\nGrace\t20' });
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| **Name** | **Score** |\n| --- | --- |\n| Ada | 10 |\n| Grace | 20 |');
    expect(cellTypes(table)).toEqual([['tableHeader', 'tableHeader'], ['tableCell', 'tableCell'], ['tableCell', 'tableCell']]);
  });

  it('reads an Excel copy whose cells carry layout styles as a pipe table', () => {
    const editor = mount();
    const html = `<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel" xmlns="http://www.w3.org/TR/REC-html40"><head><meta http-equiv="Content-Type" content="text/html; charset=utf-8"></head><body><table border=0 cellpadding=0 cellspacing=0 width=128 style='border-collapse:collapse;width:96pt'><col width=64 span=2 style='width:48pt'><tr height=15><td height=15 width=64 style='height:11.25pt;width:48pt'>Item</td><td width=64 style='width:48pt'>Qty</td></tr><tr height=15><td height=15>Pen</td><td>3</td></tr><tr height=15><td height=15>Book</td><td>7</td></tr></table></body></html>`;
    paste(editor, { html });
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| Item | Qty |\n| --- | --- |\n| Pen | 3 |\n| Book | 7 |');
    expect(cellTypes(table)[0]).toEqual(['tableHeader', 'tableHeader']);
  });

  it('splits colspan and rowspan cells into empty cells and keeps <th> cells as the header', () => {
    const editor = mount();
    const html = '<table><thead><tr><th>Item</th><th colspan="2">Details</th></tr></thead><tbody><tr><td rowspan="2">A</td><td>x</td><td>y</td></tr><tr><td>z</td><td>w</td></tr></tbody></table>';
    paste(editor, { html });
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| Item | Details |  |\n| --- | --- | --- |\n| A | x | y |\n|  | z | w |');
    expect(cellTypes(table)).toEqual([
      ['tableHeader', 'tableHeader', 'tableHeader'],
      ['tableCell', 'tableCell', 'tableCell'],
      ['tableCell', 'tableCell', 'tableCell'],
    ]);
    expect(tableIn(editor.getJSON())).toBeDefined();
  });

  it('flattens nested block content in a cell to text', () => {
    const editor = mount();
    const html = '<table><tr><th>Head</th></tr><tr><td><blockquote><p>quoted line</p></blockquote><h2>Heading</h2></td></tr></table>';
    paste(editor, { html });
    const { table } = roundTrip(editor);
    const bodyCell = table.content![1]!.content![0]!;
    expect(JSON.stringify(bodyCell)).not.toContain('blockquote');
    expect(JSON.stringify(bodyCell)).not.toContain('heading');
    expect(bodyCell.content?.[0]?.content?.[0]?.text).toContain('quoted line');
  });

  it('keeps a list inside a cell as a list that round-trips', () => {
    const editor = mount();
    const html = '<table><tr><th>Head</th></tr><tr><td><ul><li>one</li><li>two</li></ul></td></tr></table>';
    paste(editor, { html });
    const { table } = roundTrip(editor);
    expect(table.content![1]!.content![0]!.content![0]!.type).toBe('bulletList');
  });
});

describe('pasting tab-separated text', () => {
  it('pastes TSV as a table with the first line as header', () => {
    const editor = mount();
    paste(editor, { text: 'Name\tAge\nAnn\t30\nBo\t31' });
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| Name | Age |\n| --- | --- |\n| Ann | 30 |\n| Bo | 31 |');
    expect(cellTypes(table)).toEqual([['tableHeader', 'tableHeader'], ['tableCell', 'tableCell'], ['tableCell', 'tableCell']]);
    expect(document.querySelector('.paste-menu')).toBeNull();
  });

  it('leaves ragged TSV and a single line with tabs as text', () => {
    for (const text of ['a\tb\n1\t2\t3', 'a\tb']) {
      const editor = mount();
      paste(editor, { text });
      expect(tableIn(editor.getJSON())).toBeUndefined();
      expect(editor.getText()).toContain('a\tb');
    }
  });

  it('does not turn TSV into a table inside a code block', () => {
    const editor = mount('<pre><code></code></pre>');
    paste(editor, { text: 'a\tb\n1\t2' });
    expect(tableIn(editor.getJSON())).toBeUndefined();
    expect(editor.getText()).toContain('a\tb');
  });
});

describe('pasting comma-separated text', () => {
  it('offers Table and Keep text, and Enter turns quoted CSV into a table', () => {
    const editor = mount();
    paste(editor, { text: 'name,note\n"Doe, Jane","She said ""hi"""' });
    const items = [...document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')].map((item) => item.textContent);
    expect(items).toEqual(['Table', 'Keep text']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
    press(editor, 'Enter');
    expect(document.querySelector('.paste-menu')).toBeNull();
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| name | note |\n| --- | --- |\n| Doe, Jane | She said "hi" |');
    expect(table.content![1]!.content![0]!.content![0]!.content?.[0]?.text).toBe('Doe, Jane');
  });

  it('keeps the text on Escape', () => {
    const editor = mount();
    paste(editor, { text: 'a,b\n1,2' });
    expect(document.querySelector('.paste-menu')).not.toBeNull();
    press(editor, 'Escape');
    expect(document.querySelector('.paste-menu')).toBeNull();
    expect(tableIn(editor.getJSON())).toBeUndefined();
    expect(editor.getText()).toContain('a,b');
    expect(editor.getText()).toContain('1,2');
  });

  it('keeps the text when Keep text is chosen', () => {
    const editor = mount();
    paste(editor, { text: 'a,b\n1,2' });
    document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')[1]!.click();
    expect(document.querySelector('.paste-menu')).toBeNull();
    expect(tableIn(editor.getJSON())).toBeUndefined();
    expect(editor.getText()).toContain('a,b');
  });

  it('shows no menu for ragged CSV or prose with commas', () => {
    for (const text of ['a,b\n1,2,3', 'Hello, world\nThis line has no commas']) {
      const editor = mount();
      paste(editor, { text });
      expect(document.querySelector('.paste-menu')).toBeNull();
      expect(tableIn(editor.getJSON())).toBeUndefined();
      expect(editor.getText().replace(/\s+/g, ' ')).toContain(text.split('\n')[0]!);
    }
  });

  it('prefers HTML when the clipboard has both HTML and CSV text', () => {
    const editor = mount();
    paste(editor, { html: '<p>plain <strong>HTML</strong></p>', text: 'a,b\n1,2' });
    expect(document.querySelector('.paste-menu')).toBeNull();
    expect(tableIn(editor.getJSON())).toBeUndefined();
    expect(editor.getText()).toBe('plain HTML');
  });
});
