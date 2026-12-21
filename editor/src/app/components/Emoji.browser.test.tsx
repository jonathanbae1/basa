import { afterEach, describe, expect, it } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { Emoji } from './Emoji';

// Browser smoke test: proves the browser harness renders real layout (happy-dom cannot).
// Standalone on purpose — no testkit, so no WASM core load is needed.
let root: Root | null = null;
let container: HTMLElement | null = null;

afterEach(() => {
  if (root) act(() => root!.unmount());
  container?.remove();
  root = null;
  container = null;
});

describe('Emoji (browser)', () => {
  it('renders the fallback glyph inside a measured box', async () => {
    container = document.createElement('div');
    document.body.appendChild(container);
    root = createRoot(container);
    await act(async () => {
      root!.render(<Emoji emoji="🚀" />);
    });
    const el = container.querySelector('.emoji-text');
    expect(el).not.toBeNull();
    const box = el!.getBoundingClientRect();
    expect(box.width).toBeGreaterThan(0);
    expect(box.height).toBeGreaterThan(0);
  });
});
