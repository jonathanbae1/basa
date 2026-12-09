import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command } from './EditorHost';
import { Dispatch } from '../bridge/dispatch';
import { hostContext } from './hostContext';

vi.hoisted(() => vi.resetModules());

const mirror = vi.hoisted(() => ({ beginBatch: vi.fn(), settleBatch: vi.fn(), noteRevisions: vi.fn(), revisionOf: vi.fn(), getMirror: () => ({ pages: {} }) }));
const ui = vi.hoisted(() => ({ toast: vi.fn() }));
const workspace = vi.hoisted(() => ({ refusePropertyBatch: vi.fn() }));
vi.mock('./mirror', () => mirror);
vi.mock('./ui', () => ui);
vi.mock('./workspace', () => workspace);
import { HostCommands } from './hostCommands';

describe('HostCommands', () => {
  const post = vi.fn();
  const dispatch = new Dispatch(() => {});
  const host = new HostCommands(hostContext({ post, request: vi.fn() }, dispatch));
  const commands: Command[] = [
    { type: 'page.rename', id: 'a', title: 'A', now: 1 },
    { type: 'page.setProperties', id: 'b', values: {}, now: 2 },
    { type: 'page.rename', id: 'a', title: 'B', now: 3 },
  ];
  beforeEach(() => {
    vi.clearAllMocks();
    mirror.beginBatch.mockReturnValue({ ok: true, value: undefined });
    mirror.revisionOf.mockImplementation((id: string) => id === 'a' ? 'rev-a' : null);
  });
  it('posts one ordered batch with the revisions captured before applying it', () => {
    expect(host.execute(commands)).toEqual({ ok: true, value: undefined });
    const message = post.mock.calls[0]![0];
    expect(message).toEqual({ type: 'execute', commandId: expect.any(String), commands, bases: { a: 'rev-a', b: null } });
    expect(mirror.beginBatch).toHaveBeenCalledWith(message.commandId, commands);
  });
  it('does not post if the optimistic core refuses', () => {
    mirror.beginBatch.mockReturnValue({ ok: false, error: 'invalid' });
    expect(host.execute(commands)).toEqual({ ok: false, error: 'invalid' });
    expect(post).not.toHaveBeenCalled();
  });
  it('settles refused batches, reconciles history and shows the error', () => {
    dispatch.dispatch({ type: 'commandResult', commandId: 'batch', ok: false, error: 'conflict' });
    expect(mirror.settleBatch).toHaveBeenCalledWith('batch', false);
    expect(workspace.refusePropertyBatch).toHaveBeenCalledWith('batch');
    expect(ui.toast).toHaveBeenCalledWith('conflict', { tone: 'error' });
  });
  it('takes the revisions a result reports as the bases of the next batch', () => {
    dispatch.dispatch({ type: 'commandResult', commandId: 'batch', ok: true, revisions: { a: 'rev-2' } });
    expect(mirror.noteRevisions).toHaveBeenCalledWith({ a: 'rev-2' });
    dispatch.dispatch({ type: 'commandResult', commandId: 'batch', ok: true });
    expect(mirror.noteRevisions).toHaveBeenCalledTimes(1);
  });
  it('resolves acknowledged batches independently on their results', async () => {
    const first = host.executeAcknowledged(commands);
    const second = host.executeAcknowledged(commands);
    const a = post.mock.calls[0]![0].commandId;
    const b = post.mock.calls[1]![0].commandId;
    dispatch.dispatch({ type: 'commandResult', commandId: b, ok: false, error: 'refused' });
    dispatch.dispatch({ type: 'commandResult', commandId: a, ok: true });
    expect(await first).toEqual({ ok: true, value: undefined });
    expect(await second).toEqual({ ok: false, error: 'refused' });
  });
  it('creates a page with a valid proposed id', () => {
    const id = host.createPage({ parentId: null, title: 'New', kind: 'page' });
    expect(id).toMatch(/^[A-Za-z0-9_-]{16}$/);
    expect(post.mock.calls[0]![0].commands[0]).toMatchObject({ type: 'page.create', id, title: 'New' });
  });
});
