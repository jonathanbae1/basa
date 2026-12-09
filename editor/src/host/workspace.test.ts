import { beforeEach, expect, it, vi } from 'vitest';

vi.hoisted(() => vi.resetModules());

const state = vi.hoisted(() => ({ pages: {} as Record<string, unknown>, docs: {} }));
const execute = vi.hoisted(() => vi.fn());
const batch = vi.hoisted(() => ({ id: null as string | null }));
vi.mock('./mirror', () => ({ getMirror: () => state, mirrorPath: () => null, subscribeMirror: () => () => {} }));
vi.mock('./EditorHost', () => ({ getHost: () => ({ execute }) }));
vi.mock('./hostCommands', () => ({ takeCommandBatchId: () => { const id = batch.id; batch.id = null; return id; } }));
vi.mock('./ui', () => ({ toast: vi.fn() }));
import { refusePropertyBatch, run, stepProperties } from './workspace';

beforeEach(() => {
  state.pages = { a: { id: 'a', kind: 'page', database: null, properties: {}, extra: {} } };
  execute.mockReset();
});

it('does not undo a refused property batch or later snapshots based on it', () => {
  let n = 0;
  execute.mockImplementation(() => {
    n++;
    state.pages.a = { ...(state.pages.a as object), properties: { x: n } };
    batch.id = `batch-${n}`;
    return { ok: true, value: undefined };
  });
  run({ type: 'page.setProperties', id: 'a', values: {}, now: 0 });
  run({ type: 'page.setProperties', id: 'a', values: {}, now: 0 });
  refusePropertyBatch('batch-1');
  expect(stepProperties('undo')).toBe(false);
  expect(execute).toHaveBeenCalledTimes(2);
});
