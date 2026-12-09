// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { act, cleanup, createElement, render } from './database/testkit';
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
});
