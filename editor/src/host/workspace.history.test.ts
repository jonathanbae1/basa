// @vitest-environment happy-dom
// The page index as the components read it, command batches, and the history of property changes, through the real
// pieces: the core reducer behind the mirror overlay, HostCommands and a transport that records what is posted.
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../bridge/dispatch';
import { BridgeHost } from './bridgeHost';
import { getHost, setHost } from './EditorHost';
import type { Command } from './EditorHost';
import { hostContext } from './hostContext';
import { applyMirror } from './mirror';
import type { MirrorPage } from './mirror';
import { currentPagePath, getState, pathOf, propertyChangeCount, refusePropertyBatch, run, runAll, stepProperties, useWorkspace } from './workspace';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const posted: Array<Record<string, unknown>> = [];
const dispatch = new Dispatch(() => {});
const original = getHost();
let currentPage: string | null = 'row';
const toasts: unknown[][] = [];

const database = {
  properties: [
    { id: 'status', name: 'Status', type: 'select', options: [{ id: 'todo', name: 'Todo', color: 'gray' }, { id: 'done', name: 'Done', color: 'green' }] },
    { id: 'n', name: 'N', type: 'number', options: [] },
  ],
  views: [],
};
const pages = (): MirrorPage[] => [
  { id: 'db', path: 'Tasks.md', title: 'Tasks', icon: null, parent: null, kind: 'database', revision: 'r0', database: database as never },
  { id: 'row', path: 'Tasks/A.md', title: 'A', icon: null, parent: 'db', revision: 'r0', properties: { n: 1, status: 'todo' } },
  { id: 'p', path: 'P.md', title: 'P', icon: null, parent: null, revision: 'r0', extra: { k: 'v' } },
];

const setN = (id: string, n: number): Command => ({ type: 'page.setProperties', id, values: { n }, now: 1 });
const setExtra = (id: string, extra: Record<string, unknown>): Command => ({ type: 'page.setFields', id, extra, now: 1 });
const sent = () => posted.filter((message) => message.type === 'execute');
const lastCommands = () => sent().at(-1)!.commands as Command[];
const answer = (index: number, ok: boolean) =>
  dispatch.dispatch({ type: 'commandResult', commandId: sent()[index]!.commandId as string, ok, revisions: {} });

beforeEach(() => {
  posted.length = 0;
  toasts.length = 0;
  currentPage = 'row';
  const host = new BridgeHost(hostContext({ post: (message) => { posted.push(message); }, request: () => Promise.reject(new Error('No host')) }, dispatch), () => currentPage);
  vi.spyOn(host, 'toast').mockImplementation((...args) => { toasts.push(args); });
  setHost(host);
  applyMirror(pages());
});

afterEach(() => {
  // the history belongs to the module and outlives a test: the host refusing every batch the test sent empties it
  for (const message of sent()) dispatch.dispatch({ type: 'commandResult', commandId: message.commandId as string, ok: false });
  setHost(original);
  vi.restoreAllMocks();
});

describe('reading the index', () => {
  it('gives the mirror itself and the path of a page, and none for a page it does not know', () => {
    expect(getState().pages.row!.title).toBe('A');
    expect(pathOf('row')).toBe('Tasks/A.md');
    expect(pathOf('zz')).toBeNull();
  });

  it('knows the path of the page the host shows, and none when there is none or the index lacks it', () => {
    expect(currentPagePath()).toBe('Tasks/A.md');
    currentPage = null;
    expect(currentPagePath()).toBeNull();
    currentPage = 'zz';
    expect(currentPagePath()).toBeNull();
  });

  it('renders again when the mirror changes and when a batch is sent', () => {
    const seen: unknown[] = [];
    function Reader() {
      seen.push(useWorkspace());
      return null;
    }
    const root = createRoot(document.createElement('div'));
    act(() => root.render(createElement(Reader)));
    expect(seen.at(-1)).toBe(getState());
    const before = seen.length;
    act(() => applyMirror(pages().slice(0, 2)));
    expect(seen.length).toBeGreaterThan(before);
    expect(Object.keys((seen.at(-1) as ReturnType<typeof getState>).pages)).toEqual(['db', 'row']);
    act(() => void run(setN('row', 9)));
    expect((seen.at(-1) as ReturnType<typeof getState>).pages.row!.properties.n).toBe(9);
    act(() => root.unmount());
  });
});

describe('running batches', () => {
  it('sends the array as given, also an empty one, and returns the result of the host', () => {
    expect(runAll([])).toEqual({ ok: true, value: undefined });
    expect(sent()).toHaveLength(1);
    expect(sent()[0]!.commands).toEqual([]);
    const batch = [setN('row', 2), setN('row', 3)];
    runAll(batch);
    expect(lastCommands()).toEqual(batch);
  });

  it('toasts the error of a refused batch once, records nothing, and returns the refusal', () => {
    const before = propertyChangeCount();
    const result = run({ type: 'page.setProperties', id: 'row', values: { status: 'nope' }, now: 1 });
    expect(result).toEqual({ ok: false, error: 'Status has no option "nope"' });
    expect(toasts).toEqual([['Status has no option "nope"', { tone: 'error' }]]);
    expect(propertyChangeCount()).toBe(before);
    expect(stepProperties('undo')).toBe(false);
  });

  it('lets the error of a host that throws out, and records nothing', () => {
    const before = propertyChangeCount();
    vi.spyOn(getHost(), 'execute').mockImplementation(() => {
      throw new Error('boom');
    });
    expect(() => run(setN('row', 2))).toThrow('boom');
    expect(propertyChangeCount()).toBe(before);
  });
});

describe('which batches become a step', () => {
  const recorded = (commands: Command[]): boolean => {
    const before = propertyChangeCount();
    runAll(commands);
    return propertyChangeCount() === before + 1;
  };

  it('records a changed value and ignores one that is already there', () => {
    expect(recorded([setN('row', 2)])).toBe(true);
    expect(recorded([setN('row', 2)])).toBe(false);
  });

  it('ignores commands that are not property commands, even for a page that a property command names', () => {
    expect(recorded([{ type: 'page.rename', id: 'row', title: 'B', now: 1 }])).toBe(false);
    expect(recorded([{ type: 'page.setIcon', id: 'row', icon: '📘', now: 1 }])).toBe(false);
    // a page the batch creates was not in the index before it
    expect(
      recorded([{ type: 'page.create', id: 'new', parentId: null, now: 1 }, { type: 'page.setProperties', id: 'new', values: {}, now: 1 }]),
    ).toBe(false);
  });

  it('does not undo a rename that came in the same batch as a property change', () => {
    expect(recorded([{ type: 'page.rename', id: 'row', title: 'B', now: 1 }, setN('row', 2)])).toBe(true);
    expect(stepProperties('undo')).toBe(true);
    expect(lastCommands().map((command) => command.type)).toEqual(['page.setFields']);
  });

  it('keeps a page that did not change in the step when another page did', () => {
    expect(recorded([setN('row', 1), setExtra('p', { k: 'w' })])).toBe(true);
    stepProperties('undo');
    expect(lastCommands().map((command) => ('id' in command ? command.id : ''))).toEqual(['row', 'p']);
  });

  it('counts every recorded batch, also those the cap drops, and keeps the count through undo', () => {
    const before = propertyChangeCount();
    for (let n = 2; n < 103; n++) runAll([setN('row', n)]);
    expect(propertyChangeCount()).toBe(before + 101);
    stepProperties('undo');
    expect(propertyChangeCount()).toBe(before + 101);
  });
});

describe('undo and redo', () => {
  it('replays a step with the complete properties and keys of each page, in its order', () => {
    runAll([setN('row', 2), setExtra('p', { k: 'w', added: 1 })]);
    expect(stepProperties('undo')).toBe(true);
    expect(sent().at(-1)).toMatchObject({ bases: { row: 'r0', p: 'r0' } });
    expect(lastCommands()).toEqual([
      { type: 'page.setFields', id: 'row', properties: { n: 1, status: 'todo' }, extra: {}, now: expect.any(Number) },
      { type: 'page.setFields', id: 'p', properties: {}, extra: { k: 'v' }, now: expect.any(Number) },
    ]);
    expect(stepProperties('redo')).toBe(true);
    expect(lastCommands()).toEqual([
      { type: 'page.setFields', id: 'row', properties: { n: 2, status: 'todo' }, extra: {}, now: expect.any(Number) },
      { type: 'page.setFields', id: 'p', properties: {}, extra: { k: 'w', added: 1 }, now: expect.any(Number) },
    ]);
  });

  it('puts a database definition back before the fields of its page', () => {
    const changed = { ...database, properties: [...database.properties, { id: 'x', name: 'X', type: 'text', options: [] }] };
    runAll([{ type: 'database.set', id: 'db', database: changed as never, now: 1 }, setN('row', 5)]);
    stepProperties('undo');
    expect(lastCommands().map((command) => [command.type, 'id' in command ? command.id : ''])).toEqual([
      ['database.set', 'db'],
      ['page.setFields', 'db'],
      ['page.setFields', 'row'],
    ]);
    const restored = lastCommands()[0] as Extract<Command, { type: 'database.set' }>;
    expect(restored.database.properties).toHaveLength(2);
  });

  it('has nothing to do when there is no step in that direction', () => {
    expect(stepProperties('undo')).toBe(false);
    expect(stepProperties('redo')).toBe(false);
    expect(sent()).toHaveLength(0);
  });

  it('writes the old values over another writer\'s, and skips pages that are gone', () => {
    runAll([setN('row', 2)]);
    answer(0, true);
    applyMirror(pages().map((page) => (page.id === 'row' ? { ...page, revision: 'r5', properties: { n: 7, status: 'done' } } : page)));
    expect(stepProperties('undo')).toBe(true);
    expect(lastCommands()).toEqual([expect.objectContaining({ id: 'row', properties: { n: 1, status: 'todo' } })]);
    expect(sent().at(-1)).toMatchObject({ bases: { row: 'r5' } });

    answer(1, true);
    runAll([setN('row', 3)]);
    answer(2, true);
    applyMirror(pages().filter((page) => page.id !== 'row'));
    expect(stepProperties('undo')).toBe(true);
    expect(lastCommands()).toEqual([]);
  });

  it('leaves the step where it is when the host refuses the replay, and still says it handled the key', () => {
    runAll([setN('row', 2)]);
    const execute = vi.spyOn(getHost(), 'execute').mockReturnValueOnce({ ok: false, error: 'stub failure' });
    expect(stepProperties('undo')).toBe(true);
    expect(toasts).toEqual([['stub failure', { tone: 'error' }]]);
    expect(stepProperties('redo')).toBe(false);
    execute.mockRestore();
    expect(stepProperties('undo')).toBe(true);
    expect(stepProperties('redo')).toBe(true);
  });

  it('clears what could be redone when a new change is recorded, and keeps it across an unrecorded batch', () => {
    runAll([setN('row', 2)]);
    stepProperties('undo');
    runAll([{ type: 'page.rename', id: 'row', title: 'B', now: 1 }]);
    expect(stepProperties('redo')).toBe(true);
    stepProperties('undo');
    runAll([setN('row', 8)]);
    expect(stepProperties('redo')).toBe(false);
  });

  it('keeps 100 steps: the 101st drops the oldest, and 100 redos restore the last state', () => {
    for (let n = 2; n < 103; n++) runAll([setN('row', n)]);
    let undone = 0;
    while (stepProperties('undo')) undone++;
    expect(undone).toBe(100);
    expect(getState().pages.row!.properties.n).toBe(2);
    let redone = 0;
    while (stepProperties('redo')) redone++;
    expect(redone).toBe(100);
    expect(getState().pages.row!.properties.n).toBe(102);
  });
});

describe('a batch the host refuses', () => {
  // three batches on `row` and `p` in the order of `pagesOf`; the host refuses the batch at `refused`.
  // what the undos that are left touch, newest first
  const surviving = (pagesOf: string, refused: number): string[] => {
    for (const [index, letter] of [...pagesOf].entries()) {
      runAll([letter === 'r' ? setN('row', 10 + index) : setExtra('p', { k: `w${index}` })]);
    }
    answer(refused, false);
    const touched: string[] = [];
    const before = sent().length;
    while (stepProperties('undo')) touched.push((sent().at(-1)!.commands as Array<{ id: string }>)[0]!.id);
    expect(sent().length - before).toBe(touched.length);
    return touched;
  };

  it.each([
    ['rrr', 0, []],
    ['rrr', 2, []],
    ['rrp', 0, ['p']],
    ['rrp', 2, ['row', 'row']],
    ['rpr', 1, ['row', 'row']],
    ['rpr', 2, ['p']],
    ['prr', 0, ['row', 'row']],
    ['rpp', 1, ['row']],
    ['prp', 1, ['p', 'p']],
  ])('on batches %s, refusing %i leaves the undos on %j', (order, refused, left) => {
    expect(surviving(order, refused)).toEqual(left);
  });

  it('takes the step out of the redo stack as well', () => {
    runAll([setN('row', 2)]);
    runAll([setN('row', 3)]);
    stepProperties('undo');
    answer(0, false);
    expect(stepProperties('redo')).toBe(false);
    expect(stepProperties('undo')).toBe(false);
  });

  describe('that the host refuses later (a step answers to the ids of its replays)', () => {
    // step A on `row` (batch 0), step B on `p` (batch 1), then B undone (batch 2)
    const undoneB = () => {
      runAll([setN('row', 2)]);
      runAll([setExtra('p', { k: 'w' })]);
      expect(stepProperties('undo')).toBe(true);
    };
    const id = (index: number) => sent()[index]!.commandId as string;
    // what is left: B is not on the redo stack, and the one undo that remains is A's
    const onlyAIsLeft = () => {
      expect(stepProperties('redo')).toBe(false);
      expect(stepProperties('undo')).toBe(true);
      expect((lastCommands() as Array<{ id: string }>)[0]!.id).toBe('row');
      expect(stepProperties('undo')).toBe(false);
    };

    it.each([
      ['the host refuses the undo batch', () => answer(2, false)],
      ['the id of the batch that made the step is refused', () => refusePropertyBatch(id(1))],
      ['the id of the undo replay is refused directly', () => refusePropertyBatch(id(2))],
    ])('takes the undone step out of the redo stack when %s', (_name, refuse) => {
      undoneB();
      refuse();
      onlyAIsLeft();
    });

    it.each([
      ['the host refuses the redo batch', () => answer(3, false)],
      ['the id of the batch that made the step is refused', () => refusePropertyBatch(id(1))],
      ['the id of the undo replay is refused', () => refusePropertyBatch(id(2))],
      ['the id of the redo replay is refused directly', () => refusePropertyBatch(id(3))],
    ])('takes the redone step out of the undo stack when %s', (_name, refuse) => {
      undoneB();
      expect(stepProperties('redo')).toBe(true);
      refuse();
      expect(stepProperties('redo')).toBe(false);
      expect(stepProperties('undo')).toBe(true);
      expect((lastCommands() as Array<{ id: string }>)[0]!.id).toBe('row');
      expect(stepProperties('undo')).toBe(false);
    });

    it('takes every step that shares a page with it, when two steps are on the same page', () => {
      runAll([setN('row', 2)]);
      runAll([setN('row', 3)]);
      expect(stepProperties('undo')).toBe(true);
      answer(2, false);
      expect(stepProperties('redo')).toBe(false);
      expect(stepProperties('undo')).toBe(false);
    });

    it('keeps the ids of the earlier replays when a later one is added', () => {
      undoneB();
      expect(stepProperties('redo')).toBe(true);
      expect(stepProperties('undo')).toBe(true);
      // the step has now been sent under four ids; the first undo replay is the second of them
      refusePropertyBatch(id(2));
      onlyAIsLeft();
    });
  });

  it('removes nothing for a batch id no step has', () => {
    runAll([setN('row', 2)]);
    refusePropertyBatch('no such batch');
    expect(stepProperties('undo')).toBe(true);
  });
});
