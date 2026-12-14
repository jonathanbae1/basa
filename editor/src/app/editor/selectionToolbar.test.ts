// @vitest-environment happy-dom
import { expect, it, vi } from 'vitest';
import { selectionToolbarDelay } from './selectionToolbar';

it('does not reopen formatting over Korean marked text after a mouse selection', () => {
  vi.useFakeTimers();
  const editor = document.createElement('div');
  let visible = true;
  const control = selectionToolbarDelay(editor, () => { visible = false; }, () => { visible = true; });
  try {
    editor.dispatchEvent(new PointerEvent('pointerdown', { pointerType: 'mouse', button: 0 }));
    window.dispatchEvent(new PointerEvent('pointerup', { pointerType: 'mouse' }));
    editor.dispatchEvent(new CompositionEvent('compositionstart', { data: 'ㅎ' }));
    vi.advanceTimersByTime(200);
    expect(visible).toBe(false);
    expect(control.isBlocked()).toBe(true);
    editor.dispatchEvent(new CompositionEvent('compositionend', { data: '한글' }));
    expect(control.isBlocked()).toBe(false);
    expect(visible).toBe(false);
  } finally {
    control.destroy();
    vi.useRealTimers();
  }
});

it('hides through a mouse drag and waits 100 ms after release for a surviving selection', () => {
  vi.useFakeTimers();
  const editor = document.createElement('div');
  document.body.append(editor);
  let selection = true;
  let visible = true;
  const control = selectionToolbarDelay(editor, () => { visible = false; }, () => { visible = selection; });
  const pointer = (target: EventTarget, type: string, pointerType = 'mouse') =>
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerType }));
  try {
    pointer(editor, 'pointerdown');
    expect(visible).toBe(false);
    expect(control.isBlocked()).toBe(true);
    vi.advanceTimersByTime(500);
    expect(visible).toBe(false);
    pointer(window, 'pointerup');
    vi.advanceTimersByTime(99);
    expect(visible).toBe(false);
    expect(control.isBlocked()).toBe(true);
    vi.advanceTimersByTime(1);
    expect(visible).toBe(true);
    expect(control.isBlocked()).toBe(false);
    pointer(editor, 'pointerdown');
    pointer(window, 'pointerup');
    selection = false;
    vi.advanceTimersByTime(100);
    expect(visible).toBe(false);
    pointer(editor, 'pointerdown', 'touch');
    expect(control.isBlocked()).toBe(false);
  } finally {
    control.destroy();
    editor.remove();
    vi.useRealTimers();
  }
});
