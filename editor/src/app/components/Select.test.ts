// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, byLabel, cleanup, click, createElement, render } from './database/testkit';
import { Select } from './Select';
import type { SelectOption } from './Select';

afterEach(cleanup);

const onChange = vi.fn();

const options = (count: number): Array<SelectOption<string>> =>
  Array.from({ length: count }, (_, index) => ({ value: `v${index}`, label: `Option ${index}`, ...(index === 1 ? { detail: 'a detail' } : {}) }));

async function mount(props: Partial<Parameters<typeof Select<string>>[0]> = {}) {
  onChange.mockReset();
  await render(createElement(Select<string>, { value: 'v1', options: options(4), onChange, label: 'Pick', ...props }));
  return byLabel<HTMLButtonElement>('Pick');
}

// a list that is closing stays in the page, marked closed, until its exit transition has ended
const popover = () => document.querySelector<HTMLElement>('.select-popover:not([data-closed])');
const rows = () => [...document.querySelectorAll('.select-option')].map((row) => row.querySelector('.select-option-text')!.firstElementChild!.textContent);
const key = (target: Element, name: string) => act(async () => { target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true })); });
// the option list takes focus on one of its options, which a key then moves
const highlighted = () => document.querySelector('.select-option[data-highlighted]')?.querySelector('.select-option-text')?.firstElementChild?.textContent;

describe('Select trigger', () => {
  it('shows the chosen label, a placeholder for no value, and the raw value when no option has it', async () => {
    let trigger = await mount();
    expect(trigger.getAttribute('aria-haspopup')).toBe('listbox');
    expect(trigger.getAttribute('aria-expanded')).toBe('false');
    expect(trigger.textContent).toBe('Option 1');
    cleanup();
    trigger = await mount({ value: null, placeholder: 'Choose…' });
    expect(trigger.querySelector('.select-placeholder')!.textContent).toBe('Choose…');
    cleanup();
    trigger = await mount({ value: 'zzz' });
    expect(trigger.textContent).toBe('zzz');
  });

  it('opens on a click, and does nothing when disabled', async () => {
    const trigger = await mount();
    await click(trigger);
    expect(popover()).not.toBeNull();
    expect(trigger.getAttribute('aria-expanded')).toBe('true');
    cleanup();
    const disabled = await mount({ disabled: true });
    await click(disabled);
    expect(popover()).toBeNull();
  });
});

describe('Select list', () => {
  it('lists the options with the detail and a check on the chosen one, in a panel that other popovers leave alone', async () => {
    await click(await mount());
    expect(popover()!.classList.contains('popover')).toBe(true);
    expect(popover()!.getAttribute('aria-label')).toBe('Pick');
    expect(rows()).toEqual(['Option 0', 'Option 1', 'Option 2', 'Option 3']);
    const [first, chosen] = document.querySelectorAll('.select-option');
    expect(chosen!.getAttribute('role')).toBe('option');
    expect(chosen!.getAttribute('aria-selected')).toBe('true');
    expect(first!.getAttribute('aria-selected')).toBe('false');
    expect(chosen!.querySelector('.select-option-detail')!.textContent).toBe('a detail');
    expect(chosen!.querySelector('svg')).not.toBeNull();
    expect(first!.querySelector('svg')).toBeNull();
  });
});

describe('Select choosing', () => {
  it('chooses by a click and gives focus back to the button', async () => {
    const trigger = await mount();
    await click(trigger);
    await click(document.querySelectorAll<HTMLElement>('.select-option')[2]!);
    expect(onChange).toHaveBeenCalledWith('v2');
    expect(popover()).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it('moves with the arrows, jumps to the option the typed letters start, and chooses with Enter', async () => {
    const trigger = await mount({ options: [...options(3), { value: 'z', label: 'Zebra' }] });
    await click(trigger);
    expect(highlighted()).toBe('Option 1');
    await key(document.activeElement!, 'ArrowDown');
    expect(highlighted()).toBe('Option 2');
    await key(document.activeElement!, 'z');
    expect(highlighted()).toBe('Zebra');
    await key(document.activeElement!, 'ArrowUp');
    await key(document.activeElement!, 'Enter');
    expect(onChange).toHaveBeenCalledWith('v2');
    expect(popover()).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it('closes on Escape with focus on the trigger, and does not choose', async () => {
    const trigger = await mount();
    await click(trigger);
    await key(document.activeElement!, 'Escape');
    expect(popover()).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(trigger);
  });
});
