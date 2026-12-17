// @vitest-environment happy-dom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import type { EditorBridge } from '../../bridge/bridge';
import { UnlinkedMentions } from './UnlinkedMentions';

let root: Root;
let container: HTMLDivElement;
let request: Mock;
let executeAcknowledged: Mock;
let log: Mock;
let bridge: EditorBridge;
const hit = { pageId: 'source', title: 'Source', icon: null, snippet: 'We discussed NOTE here', block: 2, from: 13, to: 17, text: 'NOTE' };

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  request = vi.fn().mockResolvedValue({ items: [hit] });
  executeAcknowledged = vi.fn().mockResolvedValue({ ok: true, value: undefined });
  log = vi.fn();
  bridge = { snapshot: () => ({ pageId: 'target' }), host: { ctx: { transport: { request } }, log, executeAcknowledged, openPage: vi.fn() } } as unknown as EditorBridge;
});
afterEach(() => { act(() => root.unmount()); container.remove(); });

const render = () => act(async () => { root.render(createElement(UnlinkedMentions, { bridge, pageId: 'target' })); });
const toggle = () => container.querySelector<HTMLButtonElement>('.unlinked-mentions-toggle')!;

describe('UnlinkedMentions', () => {
  it('asks the host once, when the section is first opened, and lists the snippets', async () => {
    await render();
    expect(request).not.toHaveBeenCalled();
    expect(container.textContent).toContain('Mentioned without a link');
    expect(container.textContent).not.toContain('We discussed');
    await act(async () => toggle().click());
    expect(request).toHaveBeenCalledTimes(1);
    expect(request).toHaveBeenCalledWith({ type: 'unlinkedMentions', pageId: 'target' });
    expect(toggle().getAttribute('aria-expanded')).toBe('true');
    expect(container.textContent).toContain('We discussed NOTE here');
    expect(container.querySelector('.unlinked-mentions-count')!.textContent).toBe('1');
  });

  it('sends the locator of the mention with Link, then reads the list again', async () => {
    await render();
    await act(async () => toggle().click());
    request.mockResolvedValueOnce({ items: [] });
    await act(async () => container.querySelector<HTMLButtonElement>('.unlinked-mentions-link')!.click());
    expect(executeAcknowledged).toHaveBeenCalledWith([{
      type: 'page.linkMention', pageId: 'source', targetId: 'target', block: 2, from: 13, to: 17, text: 'NOTE', now: expect.any(Number),
    }]);
    expect(request).toHaveBeenCalledTimes(2);
    expect(container.textContent).toContain('No unlinked mentions.');
  });

  it('reads the list again even when the host refuses the link', async () => {
    await render();
    await act(async () => toggle().click());
    executeAcknowledged.mockResolvedValueOnce({ ok: false, error: 'stale' });
    await act(async () => container.querySelector<HTMLButtonElement>('.unlinked-mentions-link')!.click());
    expect(request).toHaveBeenCalledTimes(2);
  });

  it('shows nothing and logs when the lookup fails', async () => {
    request.mockRejectedValueOnce(new Error('offline'));
    await render();
    await act(async () => toggle().click());
    expect(container.querySelector('.unlinked-mentions-link')).toBeNull();
    expect(log).toHaveBeenCalledWith('error', 'unlinkedMentions failed: offline');
  });
});
