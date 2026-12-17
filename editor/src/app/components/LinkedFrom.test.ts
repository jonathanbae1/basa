// @vitest-environment happy-dom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import type { EditorBridge } from '../../bridge/bridge';
import { applyMirror } from '../../host/mirror';
import { LinkedFrom } from './LinkedFrom';

let root: Root;
let container: HTMLDivElement;
let pageId: string;
let request: Mock;
let post: Mock;
let bridge: EditorBridge;
const items = [{ pageId: 'source', title: 'Source', icon: null, contexts: ['A context', 'Another'] }];

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  pageId = 'target';
  request = vi.fn().mockResolvedValue({ items });
  post = vi.fn();
  bridge = { snapshot: () => ({ pageId }), host: { ctx: { transport: { request, post } },
    log: (level: string, text: string) => post({ type: 'log', level, text }),
    openPage: (id: string, find: string | null, anchor: string | null) => post({ type: 'openPage', pageId: id, find, anchor }),
  } } as unknown as EditorBridge;
});
afterEach(() => { act(() => root.unmount()); container.remove(); });
async function render(id = pageId) {
  await act(async () => { root.render(createElement(LinkedFrom, { bridge, pageId: id })); });
}

describe('LinkedFrom', () => {
  it('renders source and first context, and opens it', async () => {
    await render();
    expect(request).toHaveBeenCalledWith({ type: 'backlinks', pageId: 'target' });
    expect(container.textContent).toContain('Linked from');
    expect(container.textContent).toContain('Source');
    expect(container.textContent).toContain('A context');
    expect(container.textContent).not.toContain('Another');
    act(() => container.querySelector('button')!.click());
    expect(post).toHaveBeenCalledWith({ type: 'openPage', pageId: 'source', find: null, anchor: null });
  });
  it('hides empty and failed results and logs errors', async () => {
    request.mockResolvedValueOnce({ items: [] }).mockRejectedValueOnce(new Error('offline'));
    await render();
    expect(container.textContent).not.toContain('Linked from');
    await act(async () => { window.dispatchEvent(new Event('focus')); });
    expect(container.textContent).not.toContain('Linked from');
    expect(post).toHaveBeenCalledWith({ type: 'log', level: 'error', text: 'backlinks failed: offline' });
  });
  it('drops a previous page reply', async () => {
    let resolve!: (value: unknown) => void;
    request.mockReturnValueOnce(new Promise((done) => { resolve = done; })).mockResolvedValueOnce({ items: [] });
    await render();
    pageId = 'next';
    await act(async () => resolve({ items }));
    expect(container.textContent).not.toContain('Source');
    await render();
  });
  it('refreshes after mirror and focus, and ignores an older refresh', async () => {
    let resolve!: (value: unknown) => void;
    request.mockReturnValueOnce(new Promise((done) => { resolve = done; })).mockResolvedValue({ items: [] });
    await render();
    await act(async () => { applyMirror([]); });
    await act(async () => resolve({ items }));
    expect(container.textContent).not.toContain('Source');
    await act(async () => { window.dispatchEvent(new Event('focus')); });
    expect(request).toHaveBeenCalledTimes(3);
  });
});
