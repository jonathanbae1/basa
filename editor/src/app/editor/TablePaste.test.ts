// @vitest-environment happy-dom
import { Editor, getSchema, type JSONContent } from '@tiptap/core';
import { parse as parseYaml } from 'yaml';
import { afterEach, describe, expect, it, vi, type Mock } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { docToMarkdown } from '../../core/markdown/serialize';
import type { DocNode } from '../../core/model';
import { getHost, setHost, type Command, type EditorHost, type Result } from '../../host/EditorHost';
import { createExtensions } from './extensions';

const options = {
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  currentPage: () => ({ id: 'current', title: 'Reading' }),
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

const baseHost = getHost();
let hostMock: { execute: Mock<(commands: Command[]) => Result<void>> } | null = null;

function mockHost() {
  const execute = vi.fn((_commands: Command[]): Result<void> => ({ ok: true, value: undefined }));
  hostMock = { execute };
  setHost(hostMock as unknown as EditorHost);
  return hostMock;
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
  if (hostMock) {
    setHost(baseHost);
    hostMock = null;
  }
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

const menuItems = () =>
  [...document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')].map((item) => item.textContent);

function frontmatter(text: string): Record<string, unknown> {
  const match = /^---\n([\s\S]*?)\n---\n/.exec(text);
  expect(match).not.toBeNull();
  return parseYaml(match![1]!) as Record<string, unknown>;
}

function nodeOfType(node: unknown, type: string): JSONContent | undefined {
  if (!node || typeof node !== 'object') return undefined;
  const item = node as JSONContent;
  if (item.type === type) return item;
  for (const child of item.content ?? []) {
    const found = nodeOfType(child, type);
    if (found) return found;
  }
  return undefined;
}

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

describe('pasting into a code block', () => {
  it('keeps the text and its line breaks as they are, even when it reads as Markdown', () => {
    const editor = mount({ type: 'doc', content: [{ type: 'codeBlock', attrs: { language: 'chart' } }] });
    editor.commands.setTextSelection(1);
    const yaml = 'type: calendar\ntitle: Writing days\ndata:\n  - {date: 2026-12-01, value: 2}\n  - {date: 2026-12-15, value: 4}';
    paste(editor, { text: yaml });
    expect(editor.getJSON().content).toEqual([{ type: 'codeBlock', attrs: expect.objectContaining({ language: 'chart' }), content: [{ type: 'text', text: yaml }] }]);
  });
});

describe('pasting tab-separated text', () => {
  it('pastes TSV as a table with the first line as header', () => {
    const editor = mount();
    paste(editor, { text: 'Name\tAge\nAnn\t30\nBo\t31' });
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| Name | Age |\n| --- | --- |\n| Ann | 30 |\n| Bo | 31 |');
    expect(cellTypes(table)).toEqual([['tableHeader', 'tableHeader'], ['tableCell', 'tableCell'], ['tableCell', 'tableCell']]);
    expect(menuItems()).toEqual(['Table', 'Database']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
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
  it('offers Table, Database and Keep text, and Enter turns quoted CSV into a table', () => {
    const editor = mount();
    paste(editor, { text: 'name,note\n"Doe, Jane","She said ""hi"""' });
    expect(menuItems()).toEqual(['Table', 'Database', 'Keep text']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
    press(editor, 'Enter');
    expect(document.querySelector('.paste-menu')).toBeNull();
    const { markdown, table } = roundTrip(editor);
    expect(markdown).toContain('| name | note |\n| --- | --- |\n| Doe, Jane | She said "hi" |');
    expect(table.content![1]!.content![0]!.content![0]!.content?.[0]?.text).toBe('Doe, Jane');
  });

  it('moves the highlight up to the last choice with ArrowUp', () => {
    const editor = mount();
    paste(editor, { text: 'a,b\n1,2' });
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
    press(editor, 'ArrowUp');
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Keep text');
    press(editor, 'ArrowUp');
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Database');
    press(editor, 'ArrowDown');
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Keep text');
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
    document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')[2]!.click();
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

describe('making a database from a pasted table', () => {
  it('offers Table, Database and, for CSV, Keep text under the cap, with Table first', () => {
    const html = mount();
    paste(html, { html: '<table><tr><th>Name</th><th>Score</th></tr><tr><td>Ada</td><td>10</td></tr></table>' });
    expect(menuItems()).toEqual(['Table', 'Database']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
    press(html, 'Enter');
    expect(document.querySelector('.paste-menu')).toBeNull();
    expect(tableIn(html.getJSON())).toBeDefined();

    const tsv = mount();
    paste(tsv, { text: 'Name\tScore\nAda\t10' });
    expect(menuItems()).toEqual(['Table', 'Database']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
    press(tsv, 'Escape');

    const csv = mount();
    paste(csv, { text: 'name,score\nAda,10' });
    expect(menuItems()).toEqual(['Table', 'Database', 'Keep text']);
    expect(document.querySelector('.paste-menu .is-active')?.textContent).toBe('Table');
  });

  it('offers Database at 2,000 cells and not over it while within the file cap', () => {
    const columns = (count: number) => Array.from({ length: count }, (_, index) => `c${index}`).join('\t');
    const exact = [columns(10)];
    for (let i = 0; i < 199; i++) exact.push(Array.from({ length: 10 }, (_, index) => `r${i}v${index}`).join('\t'));
    const under = mount();
    paste(under, { text: exact.join('\n') });
    expect(menuItems()).toEqual(['Table', 'Database']);
    press(under, 'Escape');

    const wide = [columns(11)];
    for (let i = 0; i < 199; i++) wide.push(Array.from({ length: 11 }, (_, index) => `r${i}v${index}`).join('\t'));
    const over = mount();
    paste(over, { text: wide.join('\n') });
    expect(menuItems()).toEqual(['Table']);
  });

  it('does not offer Database for 200 data rows, over the starter file cap', () => {
    const rows = ['name,score'];
    for (let i = 0; i < 200; i++) rows.push(`row${i},${i}`);
    const editor = mount();
    paste(editor, { text: rows.join('\n') });
    expect(menuItems()).toEqual(['Table', 'Keep text']);
  });

  it('creates one folder of files with two text properties and four rows, then links the database', () => {
    const { execute } = mockHost();
    const editor = mount();
    paste(editor, {
      text: 'Project\tOwner\tStatus\nAlpha\tAda\tDone\nBeta\tBo\tOpen\nGamma\tCy\tOpen\nDelta\tDi\tDone',
    });
    document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')[1]!.click();

    expect(execute).toHaveBeenCalledTimes(1);
    const commands = execute.mock.calls[0]![0];
    expect(commands).toHaveLength(1);
    const command = commands[0] as Extract<Command, { type: 'page.createFromFolder' }>;
    expect(command.type).toBe('page.createFromFolder');
    expect(command.parentId).toBe('current');
    expect(command.title).toBe('Reading table');
    expect(command.literal).toBe(true);
    expect(command.files).toHaveLength(5);

    const root = command.files[0]!;
    expect(root.path).toBe('Reading table.md');
    const data = frontmatter(root.text);
    expect(data.kind).toBe('database');
    const database = data.database as {
      properties: Array<{ id: string; name: string; type: string }>;
      views: Array<{ name: string; type: string }>;
    };
    expect(database.properties.map((prop) => [prop.name, prop.type])).toEqual([['Owner', 'text'], ['Status', 'text']]);
    expect(database.properties.every((prop) => /^[A-Za-z0-9_-]+$/.test(prop.id))).toBe(true);
    expect(database.views[0]!.type).toBe('table');

    const rows = command.files.slice(1);
    expect(rows.map((file) => file.path)).toEqual([
      'Reading table/Alpha.md',
      'Reading table/Beta.md',
      'Reading table/Gamma.md',
      'Reading table/Delta.md',
    ]);
    expect(frontmatter(rows[0]!.text)).toMatchObject({ Owner: 'Ada', Status: 'Done' });
    expect(frontmatter(rows[3]!.text)).toMatchObject({ Owner: 'Di', Status: 'Done' });

    expect(tableIn(editor.getJSON())).toBeUndefined();
    const link = nodeOfType(editor.getJSON(), 'pageLink');
    expect(link?.attrs).toMatchObject({ id: command.id, label: 'Reading table' });
  });

  it('turns pasted CSV into a linked database instead of leaving the text', () => {
    const { execute } = mockHost();
    const editor = mount();
    paste(editor, { text: 'name,score\nAda,10\nBo,20' });
    document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')[1]!.click();
    expect(execute).toHaveBeenCalledTimes(1);
    const command = execute.mock.calls[0]![0][0] as Extract<Command, { type: 'page.createFromFolder' }>;
    expect(command.files.map((file) => file.path)).toEqual([
      'Reading table.md',
      'Reading table/Ada.md',
      'Reading table/Bo.md',
    ]);
    expect(frontmatter(command.files[1]!.text)).toMatchObject({ score: '10' });
    expect(tableIn(editor.getJSON())).toBeUndefined();
    expect(nodeOfType(editor.getJSON(), 'pageLink')?.attrs).toMatchObject({ id: command.id });
    expect(editor.getText()).not.toContain('name,score');
  });

  it('keeps row titles that contain path characters, quotes or placeholders distinct and literal', () => {
    const { execute } = mockHost();
    const editor = mount();
    paste(editor, {
      text: 'Name\tValue\nA/B "C" {{date}}\tone\nA/B "C" {{date}}\ttwo\n\tthree\nAda\tfour\nada\tfive',
    });
    document.querySelectorAll<HTMLButtonElement>('.paste-menu .menu-item')[1]!.click();
    const command = execute.mock.calls[0]![0][0] as Extract<Command, { type: 'page.createFromFolder' }>;
    expect(command.literal).toBe(true);
    const rows = command.files.slice(1);
    expect(rows.map((file) => file.path)).toEqual([
      'Reading table/A B C {{date}}.md',
      'Reading table/A B C {{date}} 2.md',
      'Reading table/Untitled.md',
      'Reading table/Ada.md',
      'Reading table/ada 2.md',
    ]);
    expect(new Set(rows.map((file) => file.path.toLowerCase())).size).toBe(rows.length);
    for (const file of rows) {
      const parts = file.path.split('/');
      expect(parts).toHaveLength(2);
      expect(parts[1]).toMatch(/\.md$/);
      expect(parts[1]).not.toMatch(/[\\/:*?"<>|]/);
    }
    const first = frontmatter(rows[0]!.text);
    expect(first).toMatchObject({ title: 'A/B "C" {{date}}', Value: 'one' });
    expect(rows[0]!.text).toContain('{{date}}');
    expect(frontmatter(rows[1]!.text)).toMatchObject({ title: 'A/B "C" {{date}}', Value: 'two' });
    expect(frontmatter(rows[2]!.text)).toMatchObject({ Value: 'three' });
  });
});
