import { describe, expect, it, vi } from 'vitest';
import { HostDialogs } from './hostDialogs';
import { hostContext, type Transport } from './hostContext';
import { Dispatch } from '../bridge/dispatch';

function setup(reply: unknown) {
  const request = vi.fn().mockResolvedValue(reply);
  const transport: Transport = { post: vi.fn(), request };
  const ctx = hostContext(transport, new Dispatch(vi.fn()));
  return { host: new HostDialogs(ctx), request, ctx };
}

it('notifies each debug toast tap', async () => {
  const { host, ctx } = setup({ action: false });
  const first = vi.fn();
  const second = vi.fn();
  ctx.toastTaps.add(first);
  ctx.toastTaps.add(second);
  host.toast('Saved', {});
  expect(first).toHaveBeenCalledWith('Saved');
  expect(second).toHaveBeenCalledWith('Saved');
  await Promise.resolve();
});

const settled = () => Promise.resolve();

describe('HostDialogs', () => {
  it.each(['😀', null])('returns emoji selection %s to the editor callback', async (reply) => {
    const { host, request } = setup(reply);
    const onPick = vi.fn();
    host.openDialog({ kind: 'emoji', title: 'Icon', current: null, onPick });
    expect(request).toHaveBeenCalledWith({ type: 'dialog', dialog: { kind: 'emoji', title: 'Icon', current: null } });
    expect(onPick).not.toHaveBeenCalled();
    await settled();
    expect(onPick).toHaveBeenCalledWith(reply);
  });

  it.each(['', 'updated', null])('saves source only when selected: %s', async (reply) => {
    const { host, request } = setup(reply);
    const onSave = vi.fn();
    host.openDialog({ kind: 'source', title: 'Source', value: 'old', language: 'markdown', displayMode: false, onSave });
    expect(request).toHaveBeenCalledWith({ type: 'dialog', dialog: { kind: 'source', title: 'Source', value: 'old', language: 'markdown', displayMode: false } });
    await settled();
    if (reply === null) expect(onSave).not.toHaveBeenCalled();
    else expect(onSave).toHaveBeenCalledWith(reply);
  });

  it('omits unspecified source options', async () => {
    const { host, request } = setup(null);
    host.openDialog({ kind: 'source', title: 'Formula', value: 'x', language: 'latex', onSave: vi.fn() });
    expect(request).toHaveBeenCalledWith({ type: 'dialog', dialog: { kind: 'source', title: 'Formula', value: 'x', language: 'latex' } });
    await settled();
  });

  it.each(['x+1', null])('handles math selection or cancellation: %s', async (reply) => {
    const { host, request } = setup(reply);
    const onSave = vi.fn();
    const onCancel = vi.fn();
    host.openDialog({ kind: 'math', value: 'x', block: true, onSave, onCancel });
    expect(request).toHaveBeenCalledWith({ type: 'dialog', dialog: { kind: 'math', value: 'x', block: true } });
    await settled();
    if (reply === null) { expect(onCancel).toHaveBeenCalledOnce(); expect(onSave).not.toHaveBeenCalled(); }
    else { expect(onSave).toHaveBeenCalledWith(reply); expect(onCancel).not.toHaveBeenCalled(); }
  });

  it.each([true, false, null])('confirms only on true: %s', async (reply) => {
    const { host, request } = setup(reply);
    const onConfirm = vi.fn();
    host.openDialog({ kind: 'confirm', title: 'Delete', body: 'Sure?', confirmLabel: 'Delete', danger: true, onConfirm });
    expect(request).toHaveBeenCalledWith({ type: 'dialog', dialog: { kind: 'confirm', title: 'Delete', body: 'Sure?', confirmLabel: 'Delete', danger: true } });
    await settled();
    expect(onConfirm).toHaveBeenCalledTimes(reply === true ? 1 : 0);
  });

  it.each([true, false])('runs toast action only when selected: %s', async (action) => {
    const { host, request } = setup({ action });
    const run = vi.fn();
    host.toast('Failed', { tone: 'error', action: { label: 'Retry', run }, durationMs: 1000 });
    expect(request).toHaveBeenCalledWith({ type: 'toast', message: 'Failed', tone: 'error', actionLabel: 'Retry' });
    await settled();
    expect(run).toHaveBeenCalledTimes(action ? 1 : 0);
  });

  it('uses the default toast tone and omits absent options', async () => {
    const { host, request } = setup({ action: false });
    host.toast('Saved', {});
    expect(request).toHaveBeenCalledWith({ type: 'toast', message: 'Saved', tone: 'info' });
    await settled();
  });
});
