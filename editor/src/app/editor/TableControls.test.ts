// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, expect, it, vi } from 'vitest';
import { TableControls, type TableMenuRequest } from './TableControls';

const buttons = '.table-grip, .table-add';
let editor: Editor;

function mount() {
  const host = document.body.appendChild(document.createElement('div'));
  const menus: TableMenuRequest[] = [];
  editor = new Editor({
    element: host,
    extensions: [StarterKit, Table.configure({ resizable: true }), TableRow, TableCell, TableHeader,
      TableControls.configure({ onMenu: request => menus.push(request) })],
    content: '<p>Plain page</p>',
  });
  expect(host.querySelector(buttons)).toBeNull();
  editor.commands.insertTable({ rows: 2, cols: 2, withHeaderRow: true });
  return { host, menus };
}

afterEach(() => {
  if (editor && !editor.isDestroyed) editor.destroy();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

it('mounts on the first editable hover, follows the cell and removes the controls on teardown', () => {
  const { host, menus } = mount();
  const hover = (selector: string) => host.querySelector(selector)!.dispatchEvent(new MouseEvent('mousemove', { bubbles: true }));
  editor.setEditable(false);
  hover('td');
  expect(host.querySelector(buttons)).toBeNull();
  editor.setEditable(true);
  hover('td:last-child');
  const row = host.querySelector<HTMLButtonElement>('.table-grip-row.is-visible')!;
  row.click();
  expect(menus[0]).toMatchObject({ axis: 'row', index: 1 });
  hover('th:first-child');
  host.querySelector<HTMLButtonElement>('.table-grip-column.is-visible')!.click();
  expect(menus[1]).toMatchObject({ axis: 'column', index: 0 });
  expect(host.querySelector('.table-grip-row')).toBe(row);
  expect(host.querySelectorAll(buttons)).toHaveLength(4);
  host.querySelector<HTMLButtonElement>('.table-add-row')!.click();
  expect(host.querySelectorAll('tr')).toHaveLength(3);
  hover('td');
  host.querySelector<HTMLButtonElement>('.table-add-column')!.click();
  expect(host.querySelectorAll('tr:first-child th')).toHaveLength(3);
  editor.destroy();
  expect(host.querySelector(buttons)).toBeNull();
});

it('shows controls for the first touch caret in a table and hides them when it leaves', () => {
  const { host, menus } = mount();
  const match = window.matchMedia.bind(window);
  vi.spyOn(window, 'matchMedia').mockImplementation(query => match(query === '(pointer: coarse)' ? 'all' : query));
  const position = editor.view.posAtDOM(host.querySelector('td p')!, 0);
  editor.commands.setTextSelection(position);
  host.querySelector<HTMLButtonElement>('.table-grip-row.is-visible')!.click();
  expect(menus[0]).toMatchObject({ axis: 'row', index: 1 });
  editor.commands.setTextSelection(editor.view.posAtDOM(host.querySelector('.tiptap > p')!, 0));
  expect(host.querySelector('.table-grip.is-visible')).toBeNull();
});
