// Property undo through the real pieces: the core reducer behind the mirror overlay, HostCommands and the
// workspace history, with a transport that records what the web view would send to the host.
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { Dispatch } from '../bridge/dispatch';
import type { MirrorPage } from './mirror';
import { applyMirror, getMirror, revisionOf } from './mirror';
import { BridgeHost } from './bridgeHost';
import { getHost, setHost } from './EditorHost';
import type { Command } from './EditorHost';
import { hostContext } from './hostContext';
import { runAll, stepProperties } from './workspace';

const posted: Array<Record<string, unknown>> = [];
const dispatch = new Dispatch(() => {});
const original = getHost();

const database = {
  properties: [{ id: 'status', name: 'Status', type: 'select', options: [{ id: 'todo', name: 'Todo', color: 'gray' }] }],
  views: [],
};
const pages = (revision: string, status: string, options = database.properties[0]!.options): MirrorPage[] => [
  { id: 'db', path: 'Tasks.md', title: 'Tasks', icon: null, parent: null, kind: 'database', revision,
    database: { ...database, properties: [{ ...database.properties[0]!, options }] } as never },
  { id: 'row', path: 'Tasks/A.md', title: 'A', icon: null, parent: 'db', revision, properties: { status } },
];
const newOption = { id: 'new', name: 'New', color: 'blue' };
const addOption = (): Command[] => [
  { type: 'database.set', id: 'db', now: 1,
    database: { ...database, properties: [{ ...database.properties[0]!, options: [...database.properties[0]!.options, newOption] }] } as never },
  { type: 'page.setProperties', id: 'row', values: { status: 'new' }, now: 1 },
];
const sent = () => posted.filter((message) => message.type === 'execute');
const answer = (index: number, ok: boolean, revisions: Record<string, string>) =>
  dispatch.dispatch({ type: 'commandResult', commandId: sent()[index]!.commandId as string, ok, revisions });

beforeEach(() => {
  posted.length = 0;
  setHost(new BridgeHost(hostContext({ post: (message) => { posted.push(message); }, request: () => Promise.reject(new Error('No host')) }, dispatch), () => 'row'));
  applyMirror(pages('r0', 'todo'));
});

afterEach(() => {
  while (stepProperties('undo')) { /* drain the history of this test */ }
  setHost(original);
});

describe('property undo', () => {
  it('sends the reverse batch built on what the batch it undoes wrote', () => {
    expect(runAll(addOption()).ok).toBe(true);
    expect(sent()[0]).toMatchObject({ bases: { db: 'r0', row: 'r0' } });
    // the host answers with the new revisions; the mirror that carries them follows later
    answer(0, true, { db: 'r1', row: 'r1' });
    expect(getMirror().pages.row!.properties).toEqual({ status: 'new' });

    expect(stepProperties('undo')).toBe(true);
    const undo = sent()[1]!;
    expect(undo.bases).toEqual({ db: 'r1', row: 'r1' });
    expect((undo.commands as Command[]).map((command) => command.type)).toEqual(['database.set', 'page.setFields', 'page.setFields']);
    expect(getMirror().pages.row!.properties).toEqual({ status: 'todo' });
    expect((getMirror().pages.db!.database!.properties[0] as { options: unknown[] }).options).toHaveLength(1);
  });

  it('keeps the original values after the host confirms the undo and sends the mirror', () => {
    runAll(addOption());
    answer(0, true, { db: 'r1', row: 'r1' });
    applyMirror(pages('r1', 'new', [...database.properties[0]!.options, newOption]));
    expect(revisionOf('row')).toBe('r1');
    expect(stepProperties('undo')).toBe(true);
    answer(1, true, { db: 'r2', row: 'r2' });
    applyMirror(pages('r2', 'todo'));
    expect(getMirror().pages.row!.properties).toEqual({ status: 'todo' });
    expect(stepProperties('redo')).toBe(true);
    expect(sent()[2]!.bases).toEqual({ db: 'r2', row: 'r2' });
    expect(getMirror().pages.row!.properties).toEqual({ status: 'new' });
  });
});
