// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { mountAudioControls } from './audioControls';

let unmount: (() => void) | undefined;
afterEach(() => { unmount?.(); document.body.replaceChildren(); });

describe('seek bar of the audio player', () => {
  it('moves by the arrow keys, goes to either end by Home and End, and says where it is', () => {
    const dom = document.body.appendChild(document.createElement('div'));
    const audio = dom.appendChild(document.createElement('audio'));
    Object.defineProperty(audio, 'duration', { value: 100 });
    Object.defineProperty(audio, 'currentTime', { value: 0, writable: true });
    unmount = mountAudioControls(dom, audio);
    const seek = dom.querySelector('[role="slider"]')!;
    const press = (key: string) => {
      const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
      seek.dispatchEvent(event);
      return [audio.currentTime, seek.getAttribute('aria-valuetext'), event.defaultPrevented];
    };
    expect(seek.getAttribute('aria-label')).toBe('Playback position');
    expect(press('ArrowRight')).toEqual([5, '0:05 of 1:40', true]);
    expect(press('ArrowUp')).toEqual([10, '0:10 of 1:40', true]);
    expect(press('ArrowLeft')).toEqual([5, '0:05 of 1:40', true]);
    expect(press('End')).toEqual([100, '1:40 of 1:40', true]);
    expect(press('ArrowRight')).toEqual([100, '1:40 of 1:40', true]);
    expect(press('Home')).toEqual([0, '0:00 of 1:40', true]);
    expect(press('ArrowDown')).toEqual([0, '0:00 of 1:40', true]);
    expect(press('a')).toEqual([0, '0:00 of 1:40', false]);
  });
});
