// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { useState } from 'react';
import { act, cleanup, click, createElement, render } from './database/testkit';
import { lazyOverlay } from './lazyOverlay';

afterEach(cleanup);

describe('lazyOverlay', () => {
  it('draws what it says meanwhile, then the component once its chunk is there, and at once the next time', async () => {
    let arrive!: () => void;
    const gate = new Promise<void>((resolve) => { arrive = resolve; });
    const Overlay = lazyOverlay<{ text: string }>(
      () => gate.then(() => ({ default: ({ text }: { text: string }) => createElement('b', null, `loaded ${text}`) })),
      ({ text }) => createElement('i', null, `waiting ${text}`),
    );
    const container = await render(createElement(Overlay, { text: 'one' }));
    expect(container.textContent).toBe('waiting one');
    await act(async () => { arrive(); await gate; });
    expect(container.textContent).toBe('loaded one');
    const second = await render(createElement(Overlay, { text: 'two' }));
    expect(second.textContent).toBe('loaded two');
  });

  it('keeps the element, and its focus, when an overlay shown before its chunk was there renders again', async () => {
    let arrive!: () => void;
    const gate = new Promise<void>((resolve) => { arrive = resolve; });
    const Overlay = lazyOverlay<{ count: number; add: () => void }>(
      () => gate.then(() => ({ default: ({ count, add }: { count: number; add: () => void }) => createElement('button', { onClick: add }, count) })),
    );
    function Owner() {
      const [count, setCount] = useState(0);
      return createElement(Overlay, { count, add: () => setCount(count + 1) });
    }
    const container = await render(createElement(Owner));
    await act(async () => { arrive(); await gate; });
    const button = container.querySelector('button')!;
    button.focus();
    await click(button);
    expect(button.textContent).toBe('1');
    expect(container.querySelector('button')).toBe(button);
    expect(document.activeElement).toBe(button);
  });
});
