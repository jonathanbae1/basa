// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import { beforeEach, expect, it, vi } from 'vitest';
import { charts } from '../../charts/testkit';
import { BlockIds } from '../BlockSchema';
import { Callout } from '../Blocks';
import { CodeBlock } from '../Extras';

vi.mock('../../charts/echarts', async () => {
  const { fakeEcharts } = await import('../../charts/testkit');
  return fakeEcharts();
});

beforeEach(() => { charts.length = 0; });

const spec = (path: string) => readFileSync(resolve(process.cwd(), '../spec', path), 'utf8');

it('projects rich blocks without rewriting their source or treating invalid content as HTML', async () => {
  const code = 'items: [{label: Samples, value: 12}, {label: Bays, value: 3}]';
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [
      { type: 'codeBlock', attrs: { language: 'stats' }, content: [{ type: 'text', text: code }] },
      { type: 'callout', attrs: { kind: 'status', meta: 'state:at risk' }, content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'Needs you: Confirm' }] },
      ] },
      { type: 'codeBlock', attrs: { language: 'chart' }, content: [{ type: 'text', text: 'type: <img src=x>' }] },
    ] },
  });
  try {
    const start = editor.getJSON();
    const root = editor.view.dom;
    await vi.waitFor(() => expect(root.querySelectorAll('.rich-card')).toHaveLength(2));
    expect(root.querySelector('.rich-fields')?.textContent).toContain('Confirm');
    expect(root.querySelector('.rich-warning')?.textContent).toContain('chart');
    expect(root.querySelector('img')).toBeNull();
    const source = root.querySelector<HTMLElement>('.rich-source')!;
    expect(source.hidden).toBe(true);
    root.querySelector<HTMLButtonElement>('.rich-toggle')!.click();
    expect(source.hidden).toBe(false);
    expect(source.textContent).toBe(code);
    expect(editor.getJSON()).toEqual(start);
  } finally { editor.destroy(); }
});

it('draws basa- names as the same blocks, and a chart of any type as a chart', async () => {
  const compare = 'pick: A\noptions: [{name: A}, {name: B}]';
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [
      { type: 'codeBlock', attrs: { language: 'basa-stats' }, content: [{ type: 'text', text: 'items: [{label: A, value: 1}]' }] },
      { type: 'codeBlock', attrs: { language: 'compare' }, content: [{ type: 'text', text: compare }] },
      { type: 'codeBlock', attrs: { language: 'chart' }, content: [{ type: 'text', text: 'type: calendar\ndata: [{date: 2026-12-14, value: 1}]' }] },
    ] },
  });
  try {
    const root = editor.view.dom;
    await vi.waitFor(() => expect(root.querySelectorAll('.rich-card')).toHaveLength(2));
    await vi.waitFor(() => expect(root.querySelectorAll('.rich-chart')).toHaveLength(1));
    const sources = [...root.querySelectorAll<HTMLElement>('.rich-source')];
    expect(sources.map(source => source.hidden)).toEqual([true, true, true]);
    expect(root.querySelector('.rich-option[data-pick="true"]')?.textContent).toContain('A');
    expect(root.querySelector('.rich-warning')).toBeNull();
  } finally { editor.destroy(); }
});

// the chart fences of the format document and of the fixture vault, each with the table the fixture's `from` names
it('previews every chart example of the format and of the fixture as a chart, never as source', async () => {
  const fences = [...(spec('FORMAT.md') + spec('fixtures/vaults/display-blocks/input/Blocks.md')).matchAll(/^(`{3,}|~{3,})(?:basa-)?chart\n([\s\S]*?)\n\1$/gm)].map(match => match[2]!);
  expect(fences.length).toBeGreaterThanOrEqual(4);
  const row = (cells: string[], header = false) => ({
    type: 'tableRow', content: cells.map(text => ({ type: header ? 'tableHeader' : 'tableCell', content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] })),
  });
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout, Table, TableRow, TableHeader, TableCell, BlockIds],
    content: { type: 'doc', content: [
      { type: 'table', attrs: { blockId: 't1' }, content: [row(['Name', 'A', 'B'], true), row(['x', '1', '2']), row(['y', '3', '4'])] },
      ...fences.map(text => ({ type: 'codeBlock', attrs: { language: 'chart' }, content: [{ type: 'text', text }] })),
    ] },
  });
  try {
    const root = editor.view.dom;
    await vi.waitFor(() => expect(root.querySelectorAll('.rich-chart')).toHaveLength(fences.length));
    await vi.waitFor(() => expect(charts).toHaveLength(fences.length));
    expect(root.querySelector('.rich-warning')).toBeNull();
    expect(root.querySelector('[data-warning]')).toBeNull();
    expect([...root.querySelectorAll<HTMLElement>('.rich-source')].map(source => source.hidden)).toEqual(fences.map(() => true));
    // the fixture's two series from the table
    expect(charts.some(chart => chart.last().series?.length === 2)).toBe(true);
  } finally { editor.destroy(); }
});

it('previews a status with a task list and Markdown body, showing open tasks as Needs-you chips', async () => {
  const task = (text: string, checked: boolean) => ({ type: 'taskItem', attrs: { checked }, content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] });
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout, TaskList, TaskItem],
    content: { type: 'doc', content: [
      { type: 'callout', attrs: { kind: 'status', meta: 'state:paused|owner:Kim|due:2026-12-24' }, title: null, content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'Next step: Sign-off' }] },
        { type: 'taskList', content: [task('Approve the budget', false), task('Book the venue', false), task('Draft the plan', true)] },
        { type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'Notes' }] },
        { type: 'paragraph', content: [{ type: 'text', text: 'Free text.' }] },
      ] },
    ] },
  });
  try {
    const root = editor.view.dom;
    await vi.waitFor(() => expect(root.querySelector('.rich-card')).not.toBeNull());
    expect(root.querySelector('.rich-warning')).toBeNull();
    expect([...root.querySelectorAll('.rich-chip')].map(chip => chip.textContent)).toEqual(['Approve the budget', 'Book the venue']);
    expect(root.querySelector('.rich-state')?.textContent).toBe('Paused');
    expect(root.querySelector('.rich-fields')?.textContent).toBe('Next stepSign-off');
    const body = root.querySelector('.rich-body')!;
    expect(body.textContent).toContain('Draft the plan');
    expect(body.textContent).toContain('Free text.');
    expect(body.textContent).not.toContain('Approve the budget');
    expect(body.querySelector('input')?.disabled).toBe(true);
  } finally { editor.destroy(); }
});

const stats = 'items:\n  - {label: Open, value: 3}\n  - {delta: 1.00, value: 2, label: Done}';

async function rewriteSetup(text: string, language = 'stats') {
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [
      { type: 'codeBlock', attrs: { language }, content: [{ type: 'text', text }] },
      { type: 'paragraph', content: [{ type: 'text', text: 'after' }] },
    ] },
  });
  const root = editor.view.dom;
  await vi.waitFor(() => expect(root.querySelector('.rich-toggle')).not.toBeNull());
  const toggle = () => root.querySelector<HTMLButtonElement>('.rich-toggle')!;
  const edit = (insert: string) => editor.view.dispatch(editor.state.tr.insertText(insert, 1));
  const text0 = () => editor.state.doc.firstChild!.textContent;
  return { editor, toggle, edit, text0, root };
}

it('takes the normal form of an edited block when the person switches back to Preview, as one undo step', async () => {
  const { editor, toggle, edit, text0 } = await rewriteSetup(stats);
  try {
    editor.commands.setTextSelection(1);
    toggle().click();
    expect(toggle().textContent).toBe('Preview');
    edit('title: Numbers\n');
    const edited = text0();
    expect(edited.startsWith('title: Numbers\n')).toBe(true);
    toggle().click();
    expect(text0()).toBe('title: Numbers\nitems: [{label: Open, value: 3}, {label: Done, value: 2, delta: 1}]');
    editor.commands.undo();
    expect(text0()).toBe(edited);
  } finally { editor.destroy(); }
});

it('writes nothing when the source was opened but not edited, or when the edited source is invalid', async () => {
  const { editor, toggle, edit, text0, root } = await rewriteSetup(stats);
  try {
    const start = editor.getJSON();
    editor.commands.setTextSelection(1);
    toggle().click();
    toggle().click();
    expect(editor.getJSON()).toEqual(start);
    toggle().click();
    edit('bogus: 1\n');
    expect(root.querySelector('.rich-warning')).not.toBeNull();
    expect(root.querySelector('.rich-toggle')).toBeNull();
    expect(text0().startsWith('bogus: 1\n')).toBe(true);
  } finally { editor.destroy(); }
});

it('leaves a block alone that changed while the person was not typing in it', async () => {
  const { editor, toggle, text0 } = await rewriteSetup(stats);
  try {
    toggle().click();
    editor.commands.setTextSelection(editor.state.doc.content.size - 1);
    editor.view.dispatch(editor.state.tr.insertText('\n# note', 1 + stats.length));
    const before = text0();
    expect(before).toContain('# note');
    toggle().click();
    expect(text0()).toBe(before);
  } finally { editor.destroy(); }
});
