// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { getHost } from '../../../host/EditorHost';
import { charts } from '../../charts/testkit';
import { Callout } from '../Blocks';
import { CodeBlock } from '../Extras';

vi.mock('../../charts/echarts', async () => {
  const { fakeEcharts } = await import('../../charts/testkit');
  return fakeEcharts();
});

const fixtures = [...readFileSync(resolve(process.cwd(), '../spec/cases/ui/Widgets.md'), 'utf8').matchAll(/^(`{3,}|~{3,})(?:basa-)?ui\n([\s\S]*?)\n\1$/gm)].map(match => match[2]!);

let editor: Editor;
beforeEach(() => { charts.length = 0; });
afterEach(() => { editor.destroy(); vi.restoreAllMocks(); });

async function open(source: string, language = 'ui') {
  editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [
      { type: 'codeBlock', attrs: { language }, content: [{ type: 'text', text: source }] },
      { type: 'paragraph', content: [{ type: 'text', text: 'After' }] },
    ] },
  });
  document.body.append(editor.view.dom);
  await vi.waitFor(() => expect(editor.view.dom.querySelector('.rich-widget, .rich-warning')).not.toBeNull());
  return editor.view.dom;
}
const saved = () => JSON.parse(editor.state.doc.firstChild!.textContent);
const body = (components: { id: string; [property: string]: unknown }[], data: unknown) => JSON.stringify({
  title: 'Test', catalog: 'basa.basic@1', components: [{ id: 'root', component: 'Column', children: components.map(item => item.id) }, ...components], data,
});
function type(control: HTMLInputElement, value: string) {
  control.value = value;
  control.dispatchEvent(new Event('input', { bubbles: true }));
}
const leave = (control: HTMLElement) => control.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));

it('draws every fixture as a widget and leaves its text as written', async () => {
  expect(fixtures.length).toBeGreaterThanOrEqual(4);
  for (const source of fixtures) {
    const root = await open(source);
    expect(root.querySelector('.rich-warning')).toBeNull();
    expect(root.querySelector('.rich-widget')).not.toBeNull();
    for (const control of root.querySelectorAll<HTMLInputElement>('.rich-widget :is(input, textarea)')) {
      expect(control.labels?.length || control.getAttribute('aria-label')).toBeTruthy();
    }
    expect(editor.state.doc.firstChild!.textContent).toBe(source);
    editor.destroy();
  }
});

it('shows a calculation while a value is typed, and writes the value as one step that undo takes back', async () => {
  const root = await open(fixtures[0]!);
  const before = editor.state.doc.firstChild!.textContent;
  const total = root.querySelector<HTMLInputElement>('input[type="number"]')!;
  const each = () => root.querySelector('.rich-number')!.textContent;
  const shown = each();
  type(total, '400');
  expect(each()).not.toBe(shown);
  expect(editor.state.doc.firstChild!.textContent).toBe(before);
  leave(total);
  expect(saved().data.total).toBe(400);
  expect(saved().summary).toContain('400');
  // the control is the one that was typed in, not a new one
  expect(root.querySelector('input[type="number"]')).toBe(total);
  editor.commands.undo();
  expect(editor.state.doc.firstChild!.textContent).toBe(before);
  expect(each()).toBe(shown);
  expect(total.value).toBe(String(saved().data.total));
});

it('writes what was typed before the button pressed next runs', async () => {
  const root = await open(body([
    { id: 'name', component: 'TextField', label: 'Name', value: { '@path': '/name' } },
    { id: 'say', component: 'Button', child: 'say-text', actions: [{ do: 'setData', values: { '/copy': { '@path': '/name' }, '/name': '' } }] },
    { id: 'copy', component: 'Text', text: { '@path': '/copy' } },
  ], { name: '', copy: '' }).replace('"components":[', '"components":[{"id":"say-text","component":"Text","text":"Copy"},'));
  const name = root.querySelector<HTMLInputElement>('input')!;
  type(name, '한글 이름');
  root.querySelector<HTMLButtonElement>('.rich-press')!.click();
  expect(saved().data).toEqual({ name: '', copy: '한글 이름' });
  expect(name.value).toBe('');
  expect(root.querySelector('p.rich-text')?.textContent).toBe('한글 이름');
});

it('keeps the form when an action on another page fails, and inserts after the block when one works', async () => {
  const source = (actions: unknown[]) => body([
    { id: 'go', component: 'Button', child: 'go-text', actions: [...actions, { do: 'setData', values: { '/note': '' } }] },
  ], { note: 'Kept' }).replace('"components":[', '"components":[{"id":"go-text","component":"Text","text":"Go"},');
  const toast = vi.spyOn(getHost(), 'toast').mockImplementation(() => undefined as never);
  let root = await open(source([{ do: 'open', page: '[[No such page]]' }]));
  root.querySelector<HTMLButtonElement>('.rich-press')!.click();
  await vi.waitFor(() => expect(toast).toHaveBeenCalled());
  expect(saved().data.note).toBe('Kept');
  editor.destroy();
  root = await open(source([{ do: 'insert', markdown: { '@path': '/note' } }]));
  root.querySelector<HTMLButtonElement>('.rich-press')!.click();
  await vi.waitFor(() => expect(saved().data.note).toBe(''));
  expect(editor.state.doc.child(1).textContent).toBe('Kept');
  expect(editor.state.doc.child(2).textContent).toBe('After');
});

const form = (extra: unknown[], data: unknown) => body([
  { id: 'name', component: 'TextField', label: 'Name', variant: 'longText', value: { '@path': '/name' } },
  { id: 'go', component: 'Button', child: 'go-text', actions: [{ do: 'insert', markdown: 'Added' }, ...extra] },
], data).replace('"components":[', '"components":[{"id":"go-text","component":"Text","text":"Go"},');

it('runs nothing when the block could not hold what the button writes in it', async () => {
  const name = 'x'.repeat(9000);
  const source = form([{ do: 'setData', values: { '/copy': { '@path': '/name' } } }], { name, copy: '' });
  const root = await open(source);
  root.querySelector<HTMLButtonElement>('.rich-press')!.click();
  await new Promise(done => setTimeout(done));
  expect(editor.state.doc.childCount).toBe(2);
  expect(editor.state.doc.firstChild!.textContent).toBe(source);
  expect(root.querySelector('.rich-grid-note')!.textContent).not.toBe('');
});

it('keeps what is typed while a button is at work', async () => {
  const root = await open(form([{ do: 'setData', values: { '/name': '', '/copy': { '@path': '/name' } } }], { name: 'first', copy: '' }));
  const button = root.querySelector<HTMLButtonElement>('.rich-press')!;
  const name = root.querySelector<HTMLInputElement>('textarea')!;
  button.click();
  button.click();
  type(name, 'second');
  await vi.waitFor(() => expect(saved().data).toEqual({ name: 'second', copy: 'first' }));
  expect(name.value).toBe('second');
  // the second press came while the first was at work
  expect(editor.state.doc.childCount).toBe(3);
});

it('keeps text the block refuses in its field, and runs no button until it is corrected', async () => {
  const source = form([], { name: 'short' });
  const root = await open(source);
  const name = root.querySelector<HTMLInputElement>('textarea')!;
  const button = root.querySelector<HTMLButtonElement>('.rich-press')!;
  const long = 'x'.repeat(17_000);
  type(name, long);
  leave(name);
  button.click();
  await new Promise(done => setTimeout(done));
  expect(name.value).toBe(long);
  expect(name.getAttribute('aria-invalid')).toBe('true');
  expect(editor.state.doc.childCount).toBe(2);
  expect(editor.state.doc.firstChild!.textContent).toBe(source);
  type(name, 'fixed');
  button.click();
  await vi.waitFor(() => expect(editor.state.doc.childCount).toBe(3));
  expect(name.getAttribute('aria-invalid')).toBeNull();
  expect(saved().data.name).toBe('fixed');
});

it('keeps an edit the page cannot take yet, and writes it once it can', async () => {
  const root = await open(form([], { name: 'before' }));
  const name = root.querySelector<HTMLInputElement>('textarea')!;
  type(name, 'after');
  editor.setEditable(false);
  leave(name);
  expect(name.value).toBe('after');
  expect(saved().data.name).toBe('before');
  editor.setEditable(true);
  leave(name);
  expect(saved().data.name).toBe('after');
});

it('hands an agent button to the host and changes nothing', async () => {
  const ask = vi.spyOn(getHost(), 'askAgent').mockImplementation(() => {});
  const source = body([
    { id: 'plan', component: 'Button', child: 'plan-icon', actions: [{ do: 'agent', prompt: 'Plan it', context: { place: { '@path': '/place' } } }] },
  ], { place: 'Jeju' }).replace('"components":[', '"components":[{"id":"plan-icon","component":"Icon","name":"send"},');
  const root = await open(source);
  const button = root.querySelector<HTMLButtonElement>('.rich-press')!;
  expect(button.getAttribute('aria-label')).toBe('Send');
  button.click();
  expect(ask).toHaveBeenCalledWith('Plan it', { place: 'Jeju' });
  expect(editor.state.doc.firstChild!.textContent).toBe(source);
});

it('takes a change made elsewhere without losing what is being typed', async () => {
  const root = await open(body([
    { id: 'a', component: 'TextField', label: 'A', value: { '@path': '/a' } },
    { id: 'b', component: 'TextField', label: 'B', value: { '@path': '/b' } },
  ], { a: 'one', b: 'two' }));
  const [a, b] = root.querySelectorAll<HTMLInputElement>('input');
  type(a!, 'typed');
  const text = editor.state.doc.firstChild!.textContent.replace('"two"', '"theirs"');
  editor.view.dispatch(editor.state.tr.insertText(text, 1, editor.state.doc.firstChild!.nodeSize - 1));
  expect(a!.value).toBe('typed');
  expect(b!.value).toBe('theirs');
  leave(a!);
  expect(saved().data).toEqual({ a: 'typed', b: 'theirs' });
});

it('shows text as text, and an unknown component as its source with a warning', async () => {
  const markup = '<img src=x onerror=alert(1)>';
  let root = await open(body([{ id: 't', component: 'Text', text: markup }], {}));
  expect(root.querySelector('.rich-text')?.textContent).toBe(markup);
  expect(root.querySelector('img')).toBeNull();
  editor.destroy();
  root = await open(body([{ id: 'v', component: 'Video', url: 'https://example.com/a.mp4' }], {}), 'basa-ui');
  expect(root.querySelector('.rich-widget')).toBeNull();
  expect(root.querySelector('.rich-warning')).not.toBeNull();
  expect(root.querySelector<HTMLElement>('.rich-source')!.hidden).toBe(false);
});

it('moves between tabs with the arrow keys and leaves the page unchanged', async () => {
  const source = fixtures.find(text => text.includes('"Tabs"'))!;
  const root = await open(source);
  const [first, second] = root.querySelectorAll<HTMLElement>('[role="tab"]');
  first!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
  expect(second!.getAttribute('aria-selected')).toBe('true');
  expect(document.activeElement).toBe(second);
  expect(root.querySelectorAll('[role="tabpanel"]:not([hidden])')).toHaveLength(1);
  expect(editor.state.doc.firstChild!.textContent).toBe(source);
});

it('locks its controls on a page that cannot be changed', async () => {
  const root = await open(fixtures[0]!);
  editor.setEditable(false);
  expect([...root.querySelectorAll<HTMLInputElement>('.rich-widget input')].every(control => control.disabled)).toBe(true);
});
