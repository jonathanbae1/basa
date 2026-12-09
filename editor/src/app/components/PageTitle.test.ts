// @vitest-environment happy-dom
import { createElement, act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PageMeta } from '../../core/model';
import { getHost } from '../../host/EditorHost';
import { commitBeforeFlush } from '../editor/commits';
import { PageTitle } from './PageTitle';

const run = vi.hoisted(() => vi.fn((): { ok: boolean } => ({ ok: true })));
vi.mock('../../host/workspace', () => ({ run }));
// the host test-setup.ts sets, with the draft it would post watched
const titleDraft = vi.spyOn(getHost(), 'titleDraft');

let root: Root;
let container: HTMLDivElement;
const onEnter = vi.fn();

function page(patch: Partial<PageMeta> = {}): PageMeta {
  return { id: 'p1', title: 'First', icon: null, ...patch } as PageMeta;
}

function render(meta: PageMeta, editable = true) {
  act(() => root.render(createElement(PageTitle, { page: meta, editable, onEnter, inputRef: { current: null } })));
}

function type(input: HTMLTextAreaElement, value: string) {
  act(() => {
    // React tracks the value through the prototype setter, so the event is not seen as a no-op
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!.call(input, value);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  });
}

function press(input: HTMLTextAreaElement, init: KeyboardEventInit) {
  act(() => {
    input.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  });
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  run.mockClear();
  run.mockReturnValue({ ok: true });
  titleDraft.mockClear();
  onEnter.mockClear();
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  container.remove();
});

function click(element: Element | null) {
  expect(element).not.toBeNull();
  act(() => (element as HTMLElement).click());
}

function button(label: string): HTMLButtonElement | null {
  return Array.from(document.querySelectorAll('button')).find((item) => item.textContent?.trim() === label) ?? null;
}

describe('PageTitle', () => {
  it('opens the picker and selects a recent icon', () => {
    localStorage.setItem('basa.recentEmoji', JSON.stringify(['📘']));
    render(page());
    click(button('Add icon'));
    click(document.querySelector('.emoji-picker button[aria-label="📘"]'));
    expect(run).toHaveBeenCalledWith({ type: 'page.setIcon', id: 'p1', icon: '📘', now: expect.any(Number) });
    expect(document.querySelector('.emoji-picker')).toBeNull();
    localStorage.removeItem('basa.recentEmoji');
  });

  it('removes an existing icon', () => {
    render(page({ icon: '📘' }));
    click(container.querySelector('button[aria-label="Change icon"]'));
    click(button('Remove'));
    expect(run).toHaveBeenCalledWith({ type: 'page.setIcon', id: 'p1', icon: null, now: expect.any(Number) });
  });

  it('opens the picker on a matching host event only', () => {
    render(page());
    act(() => window.dispatchEvent(new CustomEvent('basa:openIconPicker', { detail: 'other' })));
    expect(document.querySelector('.emoji-picker')).toBeNull();
    act(() => window.dispatchEvent(new CustomEvent('basa:openIconPicker', { detail: 'p1' })));
    expect(document.querySelector('.emoji-picker')).not.toBeNull();
    act(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(document.querySelector('.emoji-picker')).toBeNull();
  });

  it('omits add affordances for an existing icon and cover', () => {
    render(page({ icon: '📘', cover: 'gradient-1' }));
    expect(button('Add icon')).toBeNull();
    expect(button('Add cover')).toBeNull();
  });
  it('chooses a cover gradient', () => {
    render(page());
    click(button('Add cover'));
    click(document.querySelector('button[aria-label="Gradient 3"]'));
    expect(run).toHaveBeenCalledWith({ type: 'page.setCover', id: 'p1', cover: 'gradient-3', now: expect.any(Number) });
  });


  it('shows the title of the page and its icon', () => {
    render(page({ icon: '📘' }));
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    expect(input.value).toBe('First');
    expect(input.placeholder).toBe('Untitled');
    expect(container.querySelector('.page-icon')?.textContent).toContain('📘');
  });

  it('offers an icon to a page that only has the document emoji of an import, and changes nothing until one is picked', () => {
    render(page({ icon: '📄' }));
    expect(container.querySelector('.page-icon')).toBeNull();
    expect(button('Add icon')).not.toBeNull();
    expect(run).not.toHaveBeenCalled();
  });

  it('renames the page once on Return and moves on to the body', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, ' Renamed ');
    press(input, { key: 'Enter' });
    act(() => input.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(run).toHaveBeenCalledTimes(1);
    expect(run).toHaveBeenCalledWith({ type: 'page.rename', id: 'p1', title: 'Renamed', now: expect.any(Number) });
    expect(onEnter).toHaveBeenCalledTimes(1);
  });

  it('grows to the measured height as a title wraps and on resize', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    let height = 40;
    Object.defineProperty(input, 'scrollHeight', { configurable: true, get: () => height });
    type(input, 'A long title that wraps across several lines');
    expect(input.style.height).toBe('40px');
    height = 80;
    act(() => window.dispatchEvent(new Event('resize')));
    expect(input.style.height).toBe('80px');
  });

  it('replaces pasted newlines and prevents Return and Shift+Return from inserting one', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'First\nSecond');
    expect(input.value).toBe('First Second');
    const shifted = new KeyboardEvent('keydown', { key: 'Enter', shiftKey: true, bubbles: true, cancelable: true });
    act(() => input.dispatchEvent(shifted));
    expect(shifted.defaultPrevented).toBe(true);
    expect(onEnter).not.toHaveBeenCalled();
    const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    act(() => input.dispatchEvent(enter));
    expect(enter.defaultPrevented).toBe(true);
    expect(input.value).toBe('First Second');
    expect(run).toHaveBeenCalledWith(expect.objectContaining({ type: 'page.rename', title: 'First Second' }));
    expect(onEnter).toHaveBeenCalledTimes(1);
  });

  it('hands down to the body at the end of the title', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    input.setSelectionRange(input.value.length, input.value.length);
    press(input, { key: 'ArrowDown' });
    expect(onEnter).toHaveBeenCalledTimes(1);
  });

  it('hands down from the last visual line but not an earlier line', () => {
    render(page({ title: 'A title on two visual lines' }));
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    const rect = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect');
    rect.mockReturnValueOnce({ top: 0 } as DOMRect).mockReturnValueOnce({ top: 20 } as DOMRect);
    input.setSelectionRange(2, 2);
    press(input, { key: 'ArrowDown' });
    expect(onEnter).not.toHaveBeenCalled();
    rect.mockReturnValueOnce({ top: 20 } as DOMRect).mockReturnValueOnce({ top: 20 } as DOMRect);
    input.setSelectionRange(20, 20);
    press(input, { key: 'ArrowDown' });
    expect(onEnter).toHaveBeenCalledTimes(1);
    rect.mockRestore();
  });

  it('renames the page when it loses focus', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'Left');
    act(() => input.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(run).toHaveBeenCalledWith({ type: 'page.rename', id: 'p1', title: 'Left', now: expect.any(Number) });
  });

  it('does not rename an unchanged title, and does not treat a composing Return as the end', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'Composing');
    press(input, { key: 'Enter', isComposing: true });
    expect(run).not.toHaveBeenCalled();
    expect(onEnter).not.toHaveBeenCalled();
    type(input, 'First');
    act(() => input.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(run).not.toHaveBeenCalled();
  });

  it('cannot be edited on a read-only page', () => {
    render(page(), false);
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    expect(input.readOnly).toBe(true);
    press(input, { key: 'Enter' });
    act(() => input.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(run).not.toHaveBeenCalled();
    expect(onEnter).not.toHaveBeenCalled();
  });

  it('shows the title the mirror reports after a rename', () => {
    render(page());
    render(page({ title: 'Elsewhere' }));
    expect(container.querySelector<HTMLTextAreaElement>('textarea.page-title')!.value).toBe('Elsewhere');
  });

  it('reports every change of the field as a draft and renames nothing until it is committed', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'F');
    type(input, 'Fi');
    type(input, 'Fir');
    // the first draft is the mirror's title, which ends any draft the host still shows for the page
    expect(titleDraft.mock.calls).toEqual([['p1', 'First'], ['p1', 'F'], ['p1', 'Fi'], ['p1', 'Fir']]);
    expect(run).not.toHaveBeenCalled();
  });

  it('reports the trimmed text as the draft when it is committed', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, ' Renamed ');
    press(input, { key: 'Enter' });
    expect(titleDraft.mock.calls.at(-1)).toEqual(['p1', 'Renamed']);
    expect(input.value).toBe('Renamed');
  });

  it('reports the old title again when a rename is refused', () => {
    run.mockReturnValue({ ok: false });
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'Refused');
    act(() => input.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    expect(run).toHaveBeenCalledTimes(1);
    expect(titleDraft.mock.calls.at(-1)).toEqual(['p1', 'First']);
    expect(input.value).toBe('First');
  });

  it('renames once when the page is left with a changed title, and not when nothing changed', () => {
    render(page());
    type(container.querySelector<HTMLTextAreaElement>('textarea.page-title')!, 'Changed');
    expect(run).not.toHaveBeenCalled();
    act(() => root.unmount());
    expect(run).toHaveBeenCalledTimes(1);
    expect(run).toHaveBeenCalledWith({ type: 'page.rename', id: 'p1', title: 'Changed', now: expect.any(Number) });

    run.mockClear();
    root = createRoot(container);
    render(page());
    act(() => root.unmount());
    expect(run).not.toHaveBeenCalled();
  });

  it('does not rename again on unmount after the title was committed by Return', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'Done');
    press(input, { key: 'Enter' });
    act(() => root.unmount());
    expect(run).toHaveBeenCalledTimes(1);
  });

  it('renames when the host flushes with the field still focused, as a quit does, and only once', () => {
    render(page());
    const input = container.querySelector<HTMLTextAreaElement>('textarea.page-title')!;
    type(input, 'Typed before quit');
    commitBeforeFlush();
    expect(run).toHaveBeenCalledTimes(1);
    expect(run).toHaveBeenLastCalledWith(expect.objectContaining({ type: 'page.rename', id: 'p1', title: 'Typed before quit' }));
    commitBeforeFlush();
    act(() => root.unmount());
    expect(run).toHaveBeenCalledTimes(1);
  });

  it('stops answering flushes once unmounted', () => {
    render(page());
    act(() => root.unmount());
    run.mockClear();
    commitBeforeFlush();
    expect(run).not.toHaveBeenCalled();
  });
});
