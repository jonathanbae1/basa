// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, expect, it, vi } from 'vitest';
import { Callout } from '../Blocks';
import { CodeBlock } from '../Extras';
import { writeMeta } from './cardForm';

let editor: Editor | undefined;
let host: HTMLElement | undefined;
function dismiss() {
  editor?.destroy();
  host?.remove();
  editor = host = undefined;
}
afterEach(dismiss);

type Attrs = { kind: string; meta: string; title: string };
const status: Attrs = { kind: 'status', meta: 'state:on track|owner:Me|due:2026-12-31', title: 'Project' };
const source: Attrs = { kind: 'source', meta: 'url:https://example.org/a|kind:article', title: 'A paper' };

async function setup(attrs: Attrs, text: string, { editable = true } = {}) {
  dismiss();
  const element = host = document.createElement('div');
  document.body.append(element);
  const made = editor = new Editor({
    element, editable,
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [{ type: 'callout', attrs, content: [{ type: 'paragraph', content: [{ type: 'text', text }] }] }] },
  });
  await vi.waitFor(() => expect(made.view.dom.querySelector('.rich-edit-card, .rich-card')).not.toBeNull());
  const root = made.view.dom;
  const field = <T extends HTMLElement = HTMLInputElement>(key: string) => root.querySelector<T>(`.rich-form [data-key="${key}"]`)!;
  return {
    root,
    attrs: () => made.state.doc.firstChild!.attrs as Attrs,
    text: () => made.state.doc.firstChild!.textContent,
    edit: () => root.querySelector<HTMLButtonElement>('.rich-edit-card'),
    field,
    card: () => root.querySelector<HTMLElement>('.rich-card')?.innerText ?? root.querySelector<HTMLElement>('.rich-card')?.textContent ?? '',
    source: () => root.querySelector<HTMLElement>('.rich-source')!,
    // the person types into a field and presses a key there
    type(key: string, value: string, press?: string) {
      const input = field(key);
      input.focus();
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      if (press) input.dispatchEvent(new KeyboardEvent('keydown', { key: press, bubbles: true, cancelable: true }));
    },
    // the person picks a choice in a select with the pointer
    choose(key: string, value: string) {
      const select = field<HTMLSelectElement>(key);
      select.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
      select.focus();
      select.value = value;
      select.dispatchEvent(new Event('change', { bubbles: true }));
    },
    // the person replaces `from` with `to` in the callout's own text
    retype(from: string, to: string) {
      let at = -1;
      made.state.doc.descendants((node, pos) => {
        if (node.isText && at < 0 && node.text!.includes(from)) at = pos + node.text!.indexOf(from);
      });
      made.view.dispatch(made.state.tr.insertText(to, at, at + from.length));
    },
  };
}

it('keeps the status form open when Escape only cancels an IME composition', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  page.edit()!.click();
  const title = page.field('title');
  title.focus();
  title.value = '프로젝트';
  title.dispatchEvent(new Event('input', { bubbles: true }));
  title.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', isComposing: true, bubbles: true, cancelable: true }));
  expect(page.root.querySelector('.rich-form')).not.toBeNull();
  expect(page.field('title').value).toBe('프로젝트');
  expect(page.attrs().title).toBe('Project');
});

it('opens a form with the header of a status card and writes a change of state as one step to undo', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  expect(page.source().hidden).toBe(true);
  page.edit()!.click();
  expect(page.edit()!.textContent).toBe('Done');
  expect(page.field('title').value).toBe('Project');
  expect(page.field<HTMLSelectElement>('state').value).toBe('on track');
  expect(page.field('owner').value).toBe('Me');
  expect(page.field('due').value).toBe('2026-12-31');
  expect(document.activeElement).toBe(page.field('title'));
  page.choose('state', 'at risk');
  expect(page.attrs().meta).toBe('state:at risk|owner:Me|due:2026-12-31');
  await vi.waitFor(() => expect(page.card()).toContain('At risk'));
  // the form is drawn again, still open, with the focus on the choice
  expect(document.activeElement).toBe(page.field('state'));
  editor!.commands.undo();
  expect(page.attrs().meta).toBe(status.meta);
});

it('writes a typed title and owner, takes an emptied field out of the header, and closes with Done', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  page.edit()!.click();
  page.type('title', 'Launch', 'Enter');
  expect(page.attrs().title).toBe('Launch');
  page.type('owner', '', 'Enter');
  expect(page.attrs().meta).toBe('state:on track|due:2026-12-31');
  page.type('updated', '2026-12-17');
  page.edit()!.click();
  expect(page.attrs().meta).toBe('state:on track|due:2026-12-31|updated:2026-12-17');
  expect(page.edit()!.textContent).toBe('Edit');
  expect(page.root.querySelector('.rich-form')).toBeNull();
  expect(page.source().hidden).toBe(true);
});

it('marks a value the header cannot hold and writes nothing', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  page.edit()!.click();
  page.type('owner', 'Kim | Lee', 'Enter');
  expect(page.attrs().meta).toBe(status.meta);
  expect(page.field('owner').getAttribute('aria-invalid')).toBe('true');
  expect(page.root.querySelector('.rich-grid-note')!.textContent).toBe('This cannot hold | or ].');
  // Done keeps the form open while a field is marked
  page.edit()!.click();
  expect(page.root.querySelector('.rich-form')).not.toBeNull();
});

it('writes a typed field together with a choice made right after it', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  page.edit()!.click();
  page.type('owner', 'Kim');
  const select = page.field<HTMLSelectElement>('state');
  select.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
  page.field('owner').dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: select }));
  expect(select.isConnected).toBe(true);
  select.value = 'blocked';
  select.dispatchEvent(new Event('change', { bubbles: true }));
  expect(page.attrs().meta).toBe('state:blocked|owner:Kim|due:2026-12-31');
});

it('keeps the text of the card open to type in while the form is open, through a line typed halfway', async () => {
  const page = await setup(status, 'Next step: Write the brief');
  page.edit()!.click();
  const body = page.source();
  expect(body.hidden).toBe(false);
  page.retype(' Write the brief', '');
  // "Next step:" has no value yet: the warning shows, and the text stays where it is typed
  await vi.waitFor(() => expect(page.root.querySelector('.rich-warning')).not.toBeNull());
  expect(page.source()).toBe(body);
  expect(body.hidden).toBe(false);
  expect(page.root.querySelector('.rich-form')).not.toBeNull();
  expect(page.root.querySelector<HTMLElement>('.rich-block pre')?.hidden ?? true).toBe(true);
  page.retype('Next step:', 'Next step: Ship it');
  await vi.waitFor(() => expect(page.card()).toContain('Ship it'));
  expect(page.root.querySelector('.rich-warning')).toBeNull();
  expect(page.text()).toBe('Next step: Ship it');
});

it('edits a bookmark: its link and confidence, and refuses a link that is not a web address', async () => {
  const page = await setup(source, 'A quote');
  page.edit()!.click();
  expect(page.field('url').value).toBe('https://example.org/a');
  page.choose('confidence', 'high');
  expect(page.attrs().meta).toBe('url:https://example.org/a|kind:article|confidence:high');
  page.type('url', 'https://example.org/b', 'Enter');
  expect(page.attrs().meta).toBe('url:https://example.org/b|kind:article|confidence:high');
  page.type('url', 'not a link', 'Enter');
  expect(page.attrs().meta).toBe('url:https://example.org/b|kind:article|confidence:high');
  expect(page.field('url').getAttribute('aria-invalid')).toBe('true');
  expect(page.root.querySelector('.rich-grid-note')!.textContent).toBe('Enter a web address that starts with http:// or https://.');
  page.choose('confidence', '');
  expect(page.field('url').getAttribute('aria-invalid')).toBe('true');
});

it('offers no form in an editor that cannot be changed', async () => {
  const page = await setup(status, 'Next step: Write the brief', { editable: false });
  expect(page.edit()?.hidden ?? true).toBe(true);
});

it('keeps the place of a key in the header, drops an emptied one and adds a new one in the form order', () => {
  const order = ['state', 'owner', 'due', 'updated'];
  expect(writeMeta('due:2026-01-01|state:done', { state: 'paused', owner: 'Kim', due: '', updated: '' }, order))
    .toBe('state:paused|owner:Kim');
  expect(writeMeta('owner:Kim|state:done', { state: 'done', owner: 'Kim', due: '2026-02-01', updated: '' }, order))
    .toBe('owner:Kim|state:done|due:2026-02-01');
});
