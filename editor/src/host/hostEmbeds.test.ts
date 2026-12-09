import { describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../bridge/dispatch';
import { HostEmbeds } from './hostEmbeds';
import { hostContext } from './hostContext';

function setup() {
  const replies: Array<(reply: unknown) => void> = [];
  const transport = {
    post: vi.fn(),
    request: vi.fn(() => new Promise<unknown>((resolve) => replies.push(resolve))),
  };
  const dispatch = new Dispatch(() => { throw new Error('unknown message'); });
  const embeds = new HostEmbeds(hostContext(transport, dispatch));
  return { embeds, dispatch, transport, replies };
}

describe('HostEmbeds', () => {
  it('requests on a miss, caches the reply, and notifies subscribers', async () => {
    const { embeds, transport, replies } = setup();
    const listener = vi.fn();
    const unsubscribe = embeds.subscribeEmbeds(listener);
    expect(embeds.embedHtml('page', 'heading')).toBeNull();
    expect(transport.request).toHaveBeenCalledWith({ type: 'pageHtml', pageId: 'page', anchor: 'heading' });
    replies[0]!({ html: '<p>hello</p>' });
    await Promise.resolve();
    expect(listener).toHaveBeenCalledTimes(1);
    expect(embeds.embedHtml('page', 'heading')).toBe('<p>hello</p>');
    unsubscribe();
    expect(embeds.embedHtml('missing', null)).toBeNull();
    replies[1]!({ html: null });
    await Promise.resolve();
    expect(embeds.embedHtml('missing', null)).toBeNull();
    expect(transport.request).toHaveBeenCalledTimes(2);
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it('invalidates only named pages and refreshes after notification', async () => {
    const { embeds, dispatch, transport, replies } = setup();
    embeds.embedHtml('one', null);
    embeds.embedHtml('one', 'part');
    embeds.embedHtml('two', null);
    replies[0]!({ html: 'one' }); replies[1]!({ html: 'part' }); replies[2]!({ html: 'two' });
    await Promise.resolve();
    const listener = vi.fn(() => embeds.embedHtml('one', null));
    embeds.subscribeEmbeds(listener);
    dispatch.dispatch({ type: 'pageHtmlChanged', pageIds: ['one'] });
    expect(listener).toHaveBeenCalledTimes(1);
    expect(embeds.embedHtml('one', 'part')).toBeNull();
    expect(embeds.embedHtml('two', null)).toBe('two');
    expect(transport.request).toHaveBeenCalledTimes(5);
    replies[3]!({ html: 'updated' });
    await Promise.resolve();
    expect(embeds.embedHtml('one', null)).toBe('updated');
  });

  it('deduplicates requests and ignores stale replies after invalidation', async () => {
    const { embeds, dispatch, transport, replies } = setup();
    expect(embeds.embedHtml('one', null)).toBeNull();
    expect(embeds.embedHtml('one', null)).toBeNull();
    expect(transport.request).toHaveBeenCalledTimes(1);
    dispatch.dispatch({ type: 'pageHtmlChanged', pageIds: ['one'] });
    embeds.embedHtml('one', null);
    expect(transport.request).toHaveBeenCalledTimes(2);
    replies[0]!({ html: 'stale' });
    await Promise.resolve();
    expect(embeds.embedHtml('one', null)).toBeNull();
    replies[1]!({ html: 'fresh' });
    await Promise.resolve();
    expect(embeds.embedHtml('one', null)).toBe('fresh');
  });
});
