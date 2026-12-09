// @vitest-environment happy-dom
import { Fragment, useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, createElement, render } from './database/testkit';
import { Popover } from './Popover';

afterEach(cleanup);

const onClose = vi.fn();

async function open(options: { className?: string; withAutofocus?: boolean; placement?: 'top-start' } = {}) {
  onClose.mockReset();
  // an element that is in the page before the panel opens, as the page is
  const container = await render(createElement('div', null, createElement('button', { id: 'anchor' }, 'anchor')));
  const anchor = container.querySelector<HTMLElement>('#anchor')!;
  const outside = document.body.appendChild(document.createElement('div'));
  const content = createElement(
    Fragment,
    null,
    createElement('button', { id: 'first' }, 'first'),
    options.withAutofocus ? createElement('input', { id: 'wanted', 'data-autofocus': '' }) : createElement('button', { id: 'second' }, 'second'),
  );
  anchor.focus();
  await render(createElement(Popover, { anchor, onClose, label: 'Probe label', className: options.className, placement: options.placement, children: content }));
  return { anchor, outside, popover: document.querySelector<HTMLElement>('.popover')! };
}

const press = (target: EventTarget, key: string) => act(async () => { target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); });
// a press is a pointerdown, a pointerup and a click
const click = (target: EventTarget) =>
  act(async () => {
    for (const type of ['pointerdown', 'pointerup', 'click']) target.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerType: 'mouse', button: 0 }));
  });

describe('Popover', () => {
  it('is one dialog in the body of the page, with its class after the fixed ones', async () => {
    const { popover } = await open({ className: 'mine' });
    expect(popover.closest('.popover-layer')!.parentElement!.parentElement).toBe(document.body);
    expect(popover.className).toBe('popover panel-popover mine');
    expect(popover.getAttribute('role')).toBe('dialog');
    expect(popover.getAttribute('aria-label')).toBe('Probe label');
  });

  it('puts focus on what the content marks, else on the first button or field', async () => {
    await open({ withAutofocus: true });
    expect(document.activeElement?.id).toBe('wanted');
    cleanup();
    await open();
    expect(document.activeElement?.id).toBe('first');
  });

  it('closes on Escape, once, and keeps the key from the window', async () => {
    await open();
    const window_ = vi.fn();
    window.addEventListener('keydown', window_);
    await press(document.activeElement!, 'Escape');
    window.removeEventListener('keydown', window_);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(window_).not.toHaveBeenCalled();
  });

  it('gives focus back to what had it when it opened, once the caller has removed it', async () => {
    const field = document.body.appendChild(document.createElement('div'));
    field.setAttribute('contenteditable', 'true');
    field.tabIndex = 0;
    field.focus();
    function Host() {
      const [shown, setShown] = useState(true);
      return shown ? createElement(Popover, { anchor: new DOMRect(5, 5, 0, 0), label: 'x', onClose: () => setShown(false), children: createElement('button', null, 'in') }) : null;
    }
    await render(createElement(Host));
    expect(document.activeElement).not.toBe(field);
    await press(document.activeElement!, 'Escape');
    expect(document.querySelector('.popover')).toBeNull();
    expect(document.activeElement).toBe(field);
  });

  it('closes for a press outside', async () => {
    const { outside } = await open();
    await click(outside);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('does not close for a press on its anchor, which decides for itself, or for Tab and Enter inside', async () => {
    const { popover, anchor } = await open();
    await click(anchor);
    await press(popover, 'Tab');
    await press(popover, 'Enter');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('removes its panel when it goes', async () => {
    await open();
    cleanup();
    expect(document.querySelector('.popover')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
  });
});
