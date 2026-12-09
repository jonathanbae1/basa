// @vitest-environment happy-dom
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Combobox } from './Combobox';
import { act, cleanup, createElement, render } from './database/testkit';

afterEach(cleanup);

const onToggle = vi.fn();
const onEnter = vi.fn();
const onClose = vi.fn();
beforeEach(() => {
  onToggle.mockReset();
  onEnter.mockReset();
  onClose.mockReset();
});

const ITEMS = ['Alpha', 'Beta', 'Gamma'];

// shown the way a caller shows it: mounted until `onClose` unmounts it
function Host({ anchor }: { anchor: HTMLElement }) {
  const [shown, setShown] = useState(true);
  const [query, setQuery] = useState('');
  if (!shown) return null;
  return createElement(Combobox<string>, {
    anchor, label: 'Choose', inputLabel: 'Option', placeholder: 'Find', query, onQuery: setQuery,
    items: ITEMS.filter((item) => item.toLowerCase().includes(query.toLowerCase())), itemKey: (item) => item, itemLabel: (item) => item,
    isSelected: (item) => item === 'Beta', onToggle, onEnter, renderItem: (item) => item,
    className: 'option-picker', listClassName: 'option-list', itemClassName: 'option-row',
    onClose: () => { onClose(); setShown(false); },
  });
}

async function open() {
  // an element that is in the page before the panel opens, as the page is
  const outside = document.body.appendChild(document.createElement('div'));
  const opener = document.body.appendChild(document.createElement('button'));
  opener.focus();
  await render(createElement(Host, { anchor: opener }));
  return { opener, outside };
}
const field = () => document.querySelector<HTMLInputElement>('input[aria-label="Option"]')!;
const rows = () => [...document.querySelectorAll('.option-row')];
const key = (name: string) => act(async () => void field().dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true })));
const type = (value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), value);
    field().dispatchEvent(new Event('input', { bubbles: true }));
  });

describe('Combobox', () => {
  it('has focus in the field, lists the items with the selected one marked, and filters by the typed text', async () => {
    await open();
    expect(document.activeElement).toBe(field());
    expect(rows().map((row) => [row.textContent, row.getAttribute('aria-selected')])).toEqual([['Alpha', 'false'], ['Beta', 'true'], ['Gamma', 'false']]);
    await type('ga');
    expect(rows().map((row) => row.textContent)).toEqual(['Gamma']);
  });

  it('chooses the item the arrow keys stopped on with Enter, and leaves Enter to the caller when none is highlighted', async () => {
    await open();
    await key('Enter');
    expect(onEnter).toHaveBeenCalledTimes(1);
    expect(onToggle).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    await key('ArrowDown');
    await key('ArrowDown');
    await key('Enter');
    expect(onToggle).toHaveBeenCalledWith('Beta');
    expect(onEnter).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.option-picker')).not.toBeNull();
  });

  it('closes once on Escape and gives focus back to the button that opened it', async () => {
    const { opener } = await open();
    await key('Escape');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.option-picker')).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  // a press is a pointerdown and a pointerup
  const press = (target: Element) =>
    act(async () => {
      for (const type of ['pointerdown', 'pointerup']) target.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse', button: 0 }));
    });

  it('closes for a press outside the panel', async () => {
    const { outside } = await open();
    await press(outside);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(document.querySelector('.option-picker')).toBeNull();
  });

  it('stays open for a press on its anchor, whose own click decides', async () => {
    const { opener } = await open();
    await press(opener);
    expect(onClose).not.toHaveBeenCalled();
    expect(document.querySelector('.option-picker')).not.toBeNull();
  });
});
