// @vitest-environment happy-dom
import { Copy, Link as LinkIcon } from 'lucide-react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, createElement, render } from './database/testkit';
import { Menu } from './Menu';
import type { MenuEntry } from './Menu';

afterEach(cleanup);

const calls: string[] = [];
const onClose = vi.fn(() => void calls.push('close'));
const pick = (name: string) => () => void calls.push(`select ${name}`);

beforeEach(() => {
  calls.length = 0;
  onClose.mockClear();
});

// A caller shows the menu by mounting it and hides it by unmounting it from `onClose`; this host does the same, around
// a button that has focus when the menu mounts and, optionally, other things in the page.
function Host({ entries, anchor, search }: { entries: MenuEntry[]; anchor: HTMLElement | DOMRect; search?: { search: string; noResults?: string } }) {
  const [shown, setShown] = useState(true);
  return shown ? createElement(Menu, { anchor, entries, label: 'Probe menu', ...search, onClose: () => { onClose(); setShown(false); } }) : null;
}

async function open(entries: MenuEntry[], from?: { anchor?: DOMRect; focus?: HTMLElement; search?: { search: string; noResults?: string } }) {
  const opener = document.createElement('button');
  opener.id = 'opener';
  document.body.append(opener);
  (from?.focus ?? opener).focus();
  await render(createElement(Host, { entries, anchor: from?.anchor ?? opener, search: from?.search }));
  return { opener };
}

const menus = () => [...document.querySelectorAll<HTMLElement>('.menu')];
const pointerdown = (target: EventTarget) => act(async () => void target.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse', button: 0 })));
const items = (menu: ParentNode = document) => [...menu.querySelectorAll<HTMLElement>('.menu-item')];
const labelOf = (element: Element | null) => element?.querySelector('.menu-label')?.textContent ?? element?.tagName;
const key = (target: EventTarget, name: string, init: KeyboardEventInit = {}) =>
  act(async () => { target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true, ...init })); });
// Base UI opens and closes a submenu after the pointer or the key, not in the same turn
const until = (check: () => void) => act(async () => { await vi.waitFor(check); });

const basic: MenuEntry[] = [
  { heading: 'Actions', title: 'be careful' },
  { label: 'Copy link', icon: LinkIcon, shortcut: '⌘L', onSelect: pick('copy') },
  { label: 'Duplicate', icon: Copy, checked: true, onSelect: pick('dup') },
  { label: 'Off', disabled: true, onSelect: pick('off') },
  { separator: true },
  { label: 'More', submenu: [{ label: 'Inner one', onSelect: pick('inner') }] },
  { label: 'Delete', danger: true, onSelect: pick('delete') },
  { footer: ['one', 'two'] },
];

describe('Menu markup', () => {
  it('draws each kind of entry, with the index of the entry in its list', async () => {
    await open(basic);
    const [menu] = menus();
    expect(menu!.getAttribute('role')).toBe('menu');
    expect(menu!.getAttribute('aria-label')).toBe('Probe menu');
    expect(menu!.className).toContain('menu popover');
    expect(menu!.closest('.menu-layer')).not.toBeNull();
    // a heading groups the items after it, up to the divider
    const group = menu!.querySelector('.menu-group')!;
    expect(group.getAttribute('role')).toBe('group');
    expect(group.querySelector('.menu-section')!.textContent).toBe('Actions');
    expect(group.querySelector('.menu-section')!.getAttribute('title')).toBe('be careful');
    expect([...group.querySelectorAll('.menu-item')].map(labelOf)).toEqual(['Copy link', 'Duplicate', 'Off']);
    expect([...menu!.children].map((child) => child.className.split(' ')[0] || child.tagName)).toEqual([
      'menu-group', 'menu-separator', 'menu-item', 'menu-item', 'menu-footer',
    ]);
    expect(menu!.querySelector('.menu-separator')!.getAttribute('role')).toBe('separator');
    expect(items().map((item) => item.dataset.menuIndex)).toEqual(['1', '2', '3', '5', '6']);
    const [copy, dup, off, more] = items();
    expect(copy!.getAttribute('role')).toBe('menuitem');
    expect(copy!.querySelector('.menu-shortcut')!.textContent).toBe('⌘L');
    expect(dup!.getAttribute('role')).toBe('menuitemradio');
    expect(dup!.getAttribute('aria-checked')).toBe('true');
    expect(dup!.querySelector('.menu-check')!.textContent).toBe('✓');
    expect((off as HTMLButtonElement).disabled).toBe(true);
    expect(off!.querySelector('.menu-icon')!.children).toHaveLength(0);
    expect(more!.getAttribute('aria-haspopup')).toBe('menu');
    expect(more!.getAttribute('aria-expanded')).toBe('false');
    expect(more!.querySelector('.menu-chevron')).not.toBeNull();
    expect(items()[4]!.className).toBe('menu-item is-danger');
    expect(menu!.querySelector('.menu-footer')!.children).toHaveLength(2);
  });

  it('gives a menu the focus on its first enabled item', async () => {
    await open([{ label: 'Off', disabled: true, onSelect: pick('off') }, { label: 'On', onSelect: pick('on') }]);
    expect(labelOf(document.activeElement)).toBe('On');
  });
});

describe('Menu keys', () => {
  const three: MenuEntry[] = [
    { label: 'A', onSelect: pick('a') },
    { label: 'B', disabled: true, onSelect: pick('b') },
    { label: 'C', onSelect: pick('c') },
  ];

  it('moves between the enabled items and wraps at both ends', async () => {
    await open(three);
    await key(document.activeElement!, 'ArrowDown');
    expect(labelOf(document.activeElement)).toBe('C');
    await key(document.activeElement!, 'ArrowDown');
    expect(labelOf(document.activeElement)).toBe('A');
    await key(document.activeElement!, 'ArrowUp');
    expect(labelOf(document.activeElement)).toBe('C');
    await key(document.activeElement!, 'Home');
    expect(labelOf(document.activeElement)).toBe('A');
    await key(document.activeElement!, 'End');
    expect(labelOf(document.activeElement)).toBe('C');
  });

  it('skips a disabled item for the keys, and jumps to the item the typed letter starts', async () => {
    await open([{ label: 'Apple', onSelect: pick('apple') }, { label: 'Banana', shortcut: '⌘B', checked: true, onSelect: pick('banana') }, { label: 'Cherry', disabled: true, onSelect: pick('cherry') }, { label: 'Date', onSelect: pick('date') }]);
    await key(document.activeElement!, 'ArrowUp');
    expect(labelOf(document.activeElement)).toBe('Date');
    await key(document.activeElement!, 'b');
    expect(labelOf(document.activeElement)).toBe('Banana');
  });

  it.each(['Tab', 'Escape'])('closes on %s', async (name) => {
    await open(three);
    await key(document.activeElement!, name);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(menus()).toHaveLength(0);
  });

  it('opens a submenu on ArrowRight, and Escape or ArrowLeft in it closes only that submenu', async () => {
    await open(basic);
    const more = items().find((item) => labelOf(item) === 'More')!;
    more.focus();
    await key(more, 'ArrowRight');
    await until(() => expect(menus()).toHaveLength(2));
    expect(menus()[1]!.getAttribute('aria-label')).toBe('More');
    await until(() => expect(labelOf(document.activeElement)).toBe('Inner one'));
    await key(document.activeElement!, 'ArrowLeft');
    await until(() => expect(menus()).toHaveLength(1));
    expect(document.activeElement).toBe(more);
    await key(more, 'ArrowRight');
    await until(() => expect(labelOf(document.activeElement)).toBe('Inner one'));
    await key(document.activeElement!, 'Escape');
    await until(() => expect(menus()).toHaveLength(1));
    expect(onClose).not.toHaveBeenCalled();
    await key(more, 'ArrowLeft');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('keeps the keys it handles from the window', async () => {
    await open([{ label: 'A', onSelect: pick('a') }, { label: 'C', onSelect: pick('c') }]);
    const seen = vi.fn();
    window.addEventListener('keydown', seen);
    await key(document.activeElement!, 'ArrowDown');
    await key(document.activeElement!, 'Escape');
    window.removeEventListener('keydown', seen);
    expect(seen).not.toHaveBeenCalled();
  });
});

describe('Menu choosing and closing', () => {
  it('closes first and then runs the item, and does nothing for a disabled one', async () => {
    await open(basic);
    const [copy, , off] = items();
    off!.click();
    expect(calls).toEqual([]);
    await act(async () => copy!.click());
    expect(calls).toEqual(['close', 'select copy']);
  });

  it('opens a submenu for the pointer and for a click, and runs an item of it', async () => {
    await open(basic);
    const more = items().find((item) => labelOf(item) === 'More')!;
    await act(async () => more.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, clientX: 5, clientY: 5 })));
    await until(() => expect(menus()).toHaveLength(2));
    expect(more.classList.contains('is-active')).toBe(true);
    expect(more.getAttribute('aria-expanded')).toBe('true');
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => items(menus()[1]).at(0)!.click());
    expect(calls).toEqual(['close', 'select inner']);
  });

  it('closes for a press outside the menu and the anchor, the window losing focus and a resize, but not for a press inside', async () => {
    // an element that is in the page before the menu opens, as the editor is
    const outside = document.createElement('div');
    document.body.append(outside);
    const { opener } = await open(basic);
    for (const target of [menus()[0]!, opener]) await pointerdown(target);
    await act(async () => document.dispatchEvent(new Event('scroll')));
    expect(onClose).not.toHaveBeenCalled();
    await pointerdown(outside);
    expect(onClose).toHaveBeenCalledTimes(1);
    await act(async () => void window.dispatchEvent(new Event('blur')));
    expect(menus()).toHaveLength(0);
  });

  it('closes for a resize of the window', async () => {
    await open(basic);
    await act(async () => void window.dispatchEvent(new Event('resize')));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

// A menu opened from the page, where ProseMirror's contenteditable has focus, has to hand focus back to it, so that typing
// goes on; Base UI would return it to a trigger, and these menus have none.
describe('Menu focus return', () => {
  const editable = () => {
    const field = document.createElement('div');
    field.setAttribute('contenteditable', 'true');
    field.tabIndex = 0;
    field.textContent = 'some text';
    document.body.append(field);
    return field;
  };

  it('returns focus to a contenteditable after Escape', async () => {
    const field = editable();
    await open(basic, { anchor: new DOMRect(10, 10, 0, 0), focus: field });
    expect(document.activeElement).not.toBe(field);
    expect(labelOf(document.activeElement)).toBe('Copy link');
    await key(document.activeElement!, 'Escape');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(menus()).toHaveLength(0);
    expect(document.activeElement).toBe(field);
  });

  it('returns focus to a contenteditable after a press outside and after a chosen item', async () => {
    const field = editable();
    await open(basic, { anchor: new DOMRect(10, 10, 0, 0), focus: field });
    await pointerdown(field);
    expect(menus()).toHaveLength(0);
    expect(document.activeElement).toBe(field);
    cleanup();
    calls.length = 0;

    const again = editable();
    await open(basic, { anchor: new DOMRect(10, 10, 0, 0), focus: again });
    await act(async () => items()[0]!.click());
    expect(calls).toEqual(['close', 'select copy']);
    expect(document.activeElement).toBe(again);
  });

  it('returns to the actual trigger instead of revealing a stale editor caret', async () => {
    const field = editable();
    const { opener } = await open(basic, { focus: field });
    const refocus = vi.spyOn(field, 'focus');
    await key(document.activeElement!, 'Escape');
    expect(document.activeElement).toBe(opener);
    expect(refocus).not.toHaveBeenCalled();
  });

  it('returns focus to the button that opened it', async () => {
    const { opener } = await open(basic);
    expect(document.activeElement).not.toBe(opener);
    await key(document.activeElement!, 'Escape');
    expect(document.activeElement).toBe(opener);
  });
});

describe('Menu search', () => {
  const entries: MenuEntry[] = [
    { label: 'Alpha', onSelect: pick('alpha') },
    { label: 'Beta', onSelect: pick('beta') },
    { label: 'Gamma', disabled: true, onSelect: pick('gamma') },
    { label: 'Group', submenu: [{ label: 'Alps', onSelect: pick('alps') }, { label: 'Other', onSelect: pick('other') }] },
    { heading: 'Hidden while searching' },
  ];
  const search = { search: 'Find', noResults: 'No results' };
  const field = () => document.querySelector<HTMLInputElement>('.menu-search')!;
  const type = (value: string) =>
    act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), value);
      field().dispatchEvent(new Event('input', { bubbles: true }));
    });
  const shown = () => items().map(labelOf);

  it('gives the field the focus, and lists the matches of every submenu, ignoring case, without splitting the query', async () => {
    await open(entries, { search });
    expect(document.activeElement).toBe(field());
    expect(menus()[0]!.querySelector('[role="menu"]')!.getAttribute('aria-label')).toBe('Probe menu');
    await type('a');
    expect(shown()).toEqual(['Alpha', 'Beta', 'Gamma', 'Alps']);
    await type('  O');
    expect(shown()).toEqual(['Alps', 'Other']);
    await type('A l');
    expect(shown()).toEqual([]);
    expect(document.querySelector('.menu-empty')!.textContent).toBe('No results');
    await type('');
    expect(shown()).toEqual(['Alpha', 'Beta', 'Gamma', 'Group']);
  });

  it('shows where a match inside a submenu is, and numbers the matches', async () => {
    await open(entries, { search });
    await type('alps');
    expect(items().map((item) => [item.dataset.menuIndex, item.querySelector('.menu-trail')?.textContent])).toEqual([['0', 'Group']]);
    expect(document.querySelector('.menu-section')).toBeNull();
  });

  it('runs the first enabled match on Enter, and nothing for a disabled one', async () => {
    await open(entries, { search });
    await type('gam');
    await key(field(), 'Enter');
    expect(calls).toEqual([]);
    await type('o');
    await key(field(), 'Enter');
    expect(calls).toEqual(['close', 'select alps']);
  });

  it('moves the highlight with the arrows while the field keeps focus', async () => {
    await open(entries, { search });
    await key(field(), 'ArrowDown');
    expect(document.querySelector('[data-highlighted]')).toBe(items()[0]);
    await key(field(), 'ArrowDown');
    expect(labelOf(document.querySelector('[data-highlighted]'))).toBe('Beta');
    expect(document.activeElement).toBe(field());
    await key(field(), 'Escape');
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
