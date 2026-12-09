import { describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../bridge/dispatch';
import { BridgeHost } from './bridgeHost';
import { hostContext } from './hostContext';

describe('BridgeHost', () => {
  it('posts the title typed so far as a titleDraft message', () => {
    // the preferences read at construction is a request; nothing answers it here
    const transport = { post: vi.fn(), request: vi.fn(() => Promise.reject(new Error('No host'))) };
    const host = new BridgeHost(hostContext(transport, new Dispatch(vi.fn())), () => null);
    host.titleDraft('p1', 'New ti');
    expect(transport.post).toHaveBeenCalledExactlyOnceWith({ type: 'titleDraft', pageId: 'p1', title: 'New ti' });
  });
});
