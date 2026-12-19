// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PropDef, ViewDef } from '../../../core/model';
import { DatabaseView } from './DatabaseView';
import { act, change, cleanup, click, createElement, key, livePage, mountDatabase, render } from './testkit';
import type { RowInput } from './testkit';

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const view = (extra: Partial<ViewDef> = {}): ViewDef =>
  ({ id: 't', type: 'table', name: 't', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], properties: ['note'], ...extra }) as ViewDef;
const properties: PropDef[] = [{ id: 'note', name: 'Note', type: 'text', options: [] }];
const rows: RowInput[] = [
  { id: 'r1', title: 'One', properties: { note: 'The agent panel beside the page' } },
  { id: 'r2', title: 'Two', properties: {} },
];
const KOREAN = '[애드테크 DARO] B2B 마케팅 매니저 채용 공고를 검토하고 지원서와 포트폴리오를 정리해서 이번 주 안에 보낸다';

async function open(extra: Partial<ViewDef> = {}, editable = true) {
  const mounted = mountDatabase({ properties, views: [view(extra)] }, rows);
  await render(livePage((page) => createElement(DatabaseView, { page, editable })));
  return mounted;
}
const cell = (row: string) => document.querySelector<HTMLInputElement | HTMLTextAreaElement>(`tr[data-database-row-id="${row}"] td:nth-child(2) .prop-input`)!;
const editor = () => document.querySelector<HTMLTextAreaElement>('.cell-editor');

// happy-dom lays nothing out: a test says how large the text of a field is. A field is as wide as its cell (100) and as tall
// as one line (34) until its text is longer than 30 characters, and then one more line for every 30.
const LINE = 34;
const lines = (text: string) => Math.max(1, Math.ceil(text.length / 30));
const rect = (height: number) => ({ left: 0, right: 100, top: 0, bottom: height, width: 100, height, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
const defined: Array<[object, string]> = [];
function define(target: object, name: string, get: (this: HTMLElement) => number) {
  Object.defineProperty(target, name, { configurable: true, get });
  defined.push([target, name]);
}
beforeEach(() => {
  define(HTMLTextAreaElement.prototype, 'offsetHeight', function () { return this.classList.contains('cell-editor') ? lines((this as HTMLTextAreaElement).value) * LINE : LINE; });
  Object.defineProperty(HTMLTableCellElement.prototype, 'getBoundingClientRect', { configurable: true, value: () => rect(LINE) });
});
afterEach(() => {
  for (const [target, name] of defined.splice(0)) delete (target as Record<string, unknown>)[name];
  delete (HTMLTableCellElement.prototype as unknown as Record<string, unknown>)['getBoundingClientRect'];
});

describe('table: a cell whose text runs past it', () => {
  it('is marked truncated when its text is wider than the field, and not otherwise', async () => {
    await open();
    const long = cell('r1');
    const short = cell('r2');
    Object.defineProperty(long, 'scrollWidth', { configurable: true, value: 300 });
    Object.defineProperty(long, 'clientWidth', { configurable: true, value: 100 });
    await change(long, 'The agent panel beside the page and more');
    await change(short, 'Fits');
    expect(long.classList.contains('is-truncated')).toBe(true);
    expect(long.title).toBe('The agent panel beside the page and more');
    expect(short.classList.contains('is-truncated')).toBe(false);
    expect(short.title).toBe('');
  });

  it('is marked truncated when its wrapped text is taller than the lines the field shows', async () => {
    await open({ wrap: true });
    const field = cell('r1');
    expect(field.tagName).toBe('TEXTAREA');
    Object.defineProperty(field, 'scrollHeight', { configurable: true, value: 200 });
    Object.defineProperty(field, 'clientHeight', { configurable: true, value: 140 });
    await change(field, 'A text of many lines');
    expect(field.classList.contains('is-truncated')).toBe(true);
  });

  it('opens read only, over the cell, when a view that cannot be edited is clicked; a text that fits stays as it is', async () => {
    await open({}, false);
    const long = cell('r1');
    const short = cell('r2');
    Object.defineProperty(long, 'scrollWidth', { configurable: true, value: 300 });
    Object.defineProperty(long, 'clientWidth', { configurable: true, value: 100 });
    await click(short);
    expect(editor()).toBeNull();
    await click(long);
    expect(editor()).not.toBeNull();
    expect(editor()!.readOnly).toBe(true);
    expect(editor()!.value).toBe('The agent panel beside the page');
    await key(editor()!, 'Escape');
    expect(editor()).toBeNull();
  });
});

describe('table: the editor of a cell', () => {
  it('opens on a click, takes the focus with the caret where the cell had it, and keeps the cell as it was under it', async () => {
    await open();
    const field = cell('r1');
    field.setSelectionRange(4, 4);
    await click(field);
    expect(editor()).not.toBeNull();
    expect(document.activeElement).toBe(editor());
    expect(editor()!.selectionStart).toBe(4);
    expect(field.value).toBe('The agent panel beside the page');
  });

  it('keeps a wide, horizontally scrolled cell editable inside the touch viewport', async () => {
    const match = window.matchMedia.bind(window);
    const media = vi.spyOn(window, 'matchMedia').mockImplementation(query => match(query === '(pointer: coarse)' ? 'all' : query));
    const viewport = vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(375);
    try {
      await open();
      const field = cell('r1');
      const bounds = new DOMRect(-90, 60, 550, LINE);
      field.getBoundingClientRect = () => bounds;
      Object.defineProperty(field.closest('td')!, 'getBoundingClientRect', { value: () => bounds });
      const measure = HTMLTextAreaElement.prototype.getBoundingClientRect;
      const layout = vi.spyOn(HTMLTextAreaElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLTextAreaElement) {
        return this.classList.contains('cell-editor')
          ? new DOMRect(parseFloat(this.style.left), parseFloat(this.style.top), parseFloat(this.style.minWidth), LINE)
          : measure.call(this);
      });
      try {
        await click(field);
        const area = editor()!;
        expect(area.getBoundingClientRect().left).toBeGreaterThanOrEqual(0);
        expect(area.getBoundingClientRect().right).toBeLessThanOrEqual(window.innerWidth);
        expect(area.value).toBe(field.value);
        expect(document.activeElement).toBe(area);
      } finally { layout.mockRestore(); }
    } finally { viewport.mockRestore(); media.mockRestore(); }
  });

  it('is as large as the cell while the text fits and grows, marked expanded, when it does not', async () => {
    await open();
    await click(cell('r2'));
    expect(editor()!.classList.contains('is-expanded')).toBe(false);
    await change(editor()!, '[애드테크 DARO] B2B 마케팅 매니저 채용 공고를 검토하고 지원서와 포트폴리오');
    expect(editor()!.classList.contains('is-expanded')).toBe(true);
    await change(editor()!, 'Short again');
    expect(editor()!.classList.contains('is-expanded')).toBe(false);
  });

  it('is the one field typed into while a Korean text is composed, however far past the cell it grows', async () => {
    const mounted = await open();
    await click(cell('r2'));
    const typed = editor()!;
    typed.dispatchEvent(new Event('compositionstart', { bubbles: true }));
    // what the input method does: it replaces the composition with a longer one at every keystroke
    for (let n = 1; n <= KOREAN.length; n++) {
      await change(typed, KOREAN.slice(0, n));
      expect(editor()).toBe(typed);
      expect(document.activeElement).toBe(typed);
      expect(typed.classList.contains('is-expanded')).toBe(n > 30);
    }
    // the key that confirms a composition is the input method's: it neither saves nor closes the cell
    await key(typed, 'Enter', { isComposing: true });
    await key(typed, 'Enter', { keyCode: 229 });
    expect(editor()).toBe(typed);
    expect(mounted.page('r2').properties['note']).toBeUndefined();
    typed.dispatchEvent(new Event('compositionend', { bubbles: true }));
    await key(typed, 'Enter');
    expect(mounted.page('r2').properties['note']).toBe(KOREAN);
    expect(editor()).toBeNull();
  });

  it('saves on blur, and on Enter gives the focus back to the cell', async () => {
    const mounted = await open();
    await click(cell('r1'));
    await change(editor()!, 'Blurred away');
    await act(async () => editor()!.blur());
    expect(mounted.page('r1').properties['note']).toBe('Blurred away');
    expect(editor()).toBeNull();

    await click(cell('r2'));
    await change(editor()!, 'Entered');
    await key(editor()!, 'Enter');
    expect(mounted.page('r2').properties['note']).toBe('Entered');
    expect(editor()).toBeNull();
    expect(document.activeElement).toBe(cell('r2'));
    expect(editor()).toBeNull();
  });

  it('drops what was typed on Escape', async () => {
    const mounted = await open();
    await click(cell('r1'));
    await change(editor()!, 'Not this');
    await key(editor()!, 'Escape');
    expect(editor()).toBeNull();
    expect(cell('r1').value).toBe('The agent panel beside the page');
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('keeps a pasted line break out of a one-line cell and in a wrapped one', async () => {
    await open();
    await click(cell('r2'));
    await change(editor()!, 'one\ntwo');
    expect(editor()!.value).toBe('one two');
    cleanup();
    await open({ wrap: true });
    await click(cell('r2'));
    await change(editor()!, 'one\ntwo');
    expect(editor()!.value).toBe('one\ntwo');
  });

  it('is left with Shift+Tab to the cell before, not back into the cell that opened it', async () => {
    await open();
    await click(cell('r2'));
    expect(cell('r2').tabIndex).toBe(-1);
    await key(editor()!, 'Escape');
    expect(cell('r2').tabIndex).not.toBe(-1);
  });
});
