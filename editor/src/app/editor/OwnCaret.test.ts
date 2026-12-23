// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../../bridge/dispatch';
import { getHost, setHost } from '../../host/EditorHost';
import { BridgeHost } from '../../host/bridgeHost';
import { hostContext } from '../../host/hostContext';
import { OwnCaret } from './OwnCaret';

const original = getHost();
const settings = { caretBlink: true, caretSmoothBlink: true, caretGlideMs: 80 };
let editor: Editor | undefined;
afterEach(() => {
  editor?.destroy();
  editor = undefined;
  vi.restoreAllMocks();
  vi.useRealTimers();
  setHost(original);
  document.body.replaceChildren();
});

// happy-dom has neither layout nor focus: the lines are stubbed, one 20px box per side of the position
function mount(box: (side: number) => { top: number; bottom: number }) {
  const dispatch = new Dispatch(() => {});
  const transport = { post: vi.fn(), request: async () => ({}) };
  setHost(new BridgeHost(hostContext(transport, dispatch), () => null));
  dispatch.dispatch({ type: 'preferencesChanged', values: settings });
  const element = document.createElement('div');
  document.body.append(element);
  editor = new Editor({
    element,
    content: { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'hello world' }] }] },
    extensions: [StarterKit.configure({ trailingNode: false }), OwnCaret],
  });
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  vi.spyOn(editor.view, 'hasFocus').mockReturnValue(true);
  vi.spyOn(editor.view, 'coordsAtPos').mockImplementation((pos, side = 1) => ({ left: pos * 10, right: pos * 10, ...box(side) }));
  return { editor, element, dispatch, bar: element.querySelector<HTMLElement>('.own-caret')! };
}

describe('OwnCaret', () => {
  it('rests visible at ten seconds and restarts after activity even at the same position', () => {
    vi.useFakeTimers();
    const { editor, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    vi.advanceTimersByTime(9_999);
    expect(bar.classList.contains('is-blinking')).toBe(true);
    expect(bar.classList.contains('is-smooth')).toBe(true);
    vi.advanceTimersByTime(1);
    expect(bar.classList.contains('is-blinking')).toBe(false);
    expect(bar.classList.contains('is-visible')).toBe(true);
    editor.view.dom.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift' }));
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-blinking')).toBe(true);
    editor.view.dom.dispatchEvent(new Event('pointerdown'));
    expect(bar.classList.contains('is-blinking')).toBe(false);
    vi.advanceTimersByTime(9_999);
    expect(bar.classList.contains('is-blinking')).toBe(true);
    vi.advanceTimersByTime(1);
    expect(bar.classList.contains('is-blinking')).toBe(false);
  });

  it('applies hard blink, steady and instant movement live without replacing the selection', () => {
    vi.useFakeTimers();
    const { editor, bar, dispatch } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    dispatch.dispatch({ type: 'preferencesChanged', values: { ...settings, caretSmoothBlink: false } });
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-blinking')).toBe(true);
    expect(bar.classList.contains('is-smooth')).toBe(false);
    dispatch.dispatch({ type: 'preferencesChanged', values: { ...settings, caretBlink: false, caretGlideMs: 0 } });
    expect(editor.state.selection.head).toBe(4);
    editor.commands.setTextSelection(5);
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-blinking')).toBe(false);
    expect(bar.classList.contains('is-gliding')).toBe(false);
    expect(bar.style.transform).toBe('translate(50px, 10px)');
  });

  it('retargets short moves immediately, but snaps for scrolling, line changes and long moves', () => {
    let top = 10;
    const { editor, element, bar } = mount(() => ({ top, bottom: top + 20 }));
    editor.commands.setTextSelection(2);
    editor.commands.insertContent('한');
    expect(editor.getText()).toBe('h한ello world');
    expect(editor.state.selection.head).toBe(3);
    expect(bar.style.getPropertyValue('--caret-glide')).toBe('80ms');
    expect(bar.classList.contains('is-gliding')).toBe(true);
    editor.commands.setTextSelection(2);
    expect(bar.style.transform).toBe('translate(20px, 10px)');
    element.dispatchEvent(new Event('scroll'));
    expect(bar.classList.contains('is-gliding')).toBe(false);
    editor.commands.setTextSelection(12);
    expect(bar.classList.contains('is-gliding')).toBe(false);
    top = 40;
    editor.commands.setTextSelection(11);
    expect(bar.classList.contains('is-gliding')).toBe(false);
    top = 20;
    editor.view.dom.dispatchEvent(new Event('scroll'));
    expect(bar.style.transform).toBe('translate(110px, 20px)');
    expect(editor.state.selection.head).toBe(11);
  });

  it('stops both effects when the app or system requests reduced motion', () => {
    vi.useFakeTimers();
    const media = window.matchMedia('(prefers-reduced-motion: reduce)');
    const matches = vi.spyOn(media, 'matches', 'get').mockReturnValue(false);
    vi.spyOn(window, 'matchMedia').mockReturnValue(media);
    const { editor, bar, dispatch } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(2);
    editor.commands.setTextSelection(3);
    expect(bar.classList.contains('is-gliding')).toBe(true);
    dispatch.dispatch({ type: 'preferencesChanged', values: { ...settings, reduceMotion: true } });
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-gliding')).toBe(false);
    expect(bar.classList.contains('is-blinking')).toBe(false);
    dispatch.dispatch({ type: 'preferencesChanged', values: settings });
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-blinking')).toBe(true);
    matches.mockReturnValue(true);
    media.dispatchEvent(new Event('change'));
    editor.commands.setTextSelection(5);
    vi.advanceTimersByTime(600);
    expect(bar.classList.contains('is-gliding')).toBe(false);
    expect(bar.classList.contains('is-blinking')).toBe(false);
    expect(bar.classList.contains('is-visible')).toBe(true);
  });
  it('draws the bar for a collapsed selection and hides the native caret with it', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    expect(bar.classList.contains('is-visible')).toBe(true);
    expect((bar as HTMLElement).style.height).toBe('20px');
    expect(element.classList.contains('has-own-caret')).toBe(true);
  });

  it('is not drawn for a range, so that the selection shows alone', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    editor.commands.setTextSelection({ from: 2, to: 6 });
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
  });

  it('gives the caret back to the browser while a composition is open', () => {
    const { editor, element, bar } = mount(() => ({ top: 10, bottom: 30 }));
    editor.commands.setTextSelection(4);
    editor.view.dom.dispatchEvent(new Event('compositionstart'));
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
    editor.view.dom.dispatchEvent(new Event('compositionend'));
    expect(bar.classList.contains('is-visible')).toBe(true);
  });

  it('leaves a soft wrap to the native caret, as the DOM cannot say which line the browser shows it on', () => {
    const { editor, element, bar } = mount(side => (side < 0 ? { top: 10, bottom: 30 } : { top: 38, bottom: 58 }));
    editor.commands.setTextSelection(4);
    expect(bar.classList.contains('is-visible')).toBe(false);
    expect(element.classList.contains('has-own-caret')).toBe(false);
  });

  it('removes the bar with the editor', () => {
    const { editor, element } = mount(() => ({ top: 10, bottom: 30 }));
    editor.destroy();
    expect(element.querySelector('.own-caret')).toBeNull();
  });
});
