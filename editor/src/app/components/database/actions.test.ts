import { afterEach, describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../../../bridge/dispatch';
import { reverseOfProp, templatesOf } from '../../../core/database';
import { CoreError } from '../../../core/loader';
import type { DatabaseDef, PropDef } from '../../../core/model';
import type { Command } from '../../../host/EditorHost';
import { getHost, setHost } from '../../../host/EditorHost';
import { HostCommands } from '../../../host/hostCommands';
import { hostContext } from '../../../host/hostContext';
import type { MirrorPage } from '../../../host/mirror';
import { applyMirror, beginBatch, getMirror, mirrorPath, setCommandReducer, settleBatch } from '../../../host/mirror';
import { refusePropertyBatch, stepProperties } from '../../../host/workspace';
import { removeProperty, setValue } from './actions';

const normalHost = getHost();
const retained = ['proj', 'x'];
const remote = ['budget', 'tasks'];
const initialProps = { db: retained, proj: remote };
const removedProps = { db: ['x'], proj: ['budget'] };
const oneWay = { db: retained, proj: ['budget'] };
const forward: PropDef = { id: 'proj', name: 'Project', type: 'relation', options: [], relation: { database: 'proj' } };
const reverse: PropDef = { id: 'tasks', name: 'Tasks', type: 'relation', options: [], relation: { database: 'db', reverseOf: 'proj' } };
const valueProp = (id: string, name: string, type: PropDef['type']): PropDef => ({ id, name, type, options: [] });
function databasePage(id: string, title: string, properties: PropDef[]): MirrorPage {
  return {
    id, title, path: `${id}.md`, icon: null, parent: null, kind: 'database',
    database: { properties, views: [{ id: 'v', name: 'Table', type: 'table', dateProp: null, groupBy: null, filters: [], sorts: [], hidden: [], properties: properties.map(({ id }) => id) }] },
  };
}

type Set = Extract<Command, { type: 'database.set' }>;
interface Batch { type: 'execute'; commandId: string; commands: Set[] }
const issued: Batch[] = [];

afterEach(() => {
  setCommandReducer();
  for (const { commandId } of issued.splice(0)) {
    refusePropertyBatch(commandId);
    settleBatch(commandId, false);
  }
  applyMirror([]);
  setHost(normalHost);
});

function props(db: DatabaseDef | null | undefined) { return db?.properties.map((prop) => prop.id); }
function overlay() {
  const { db, proj } = getMirror().pages;
  return { db: props(db?.database), proj: props(proj?.database) };
}

function fixture() {
  const vault = [databasePage('db', 'Tasks', [forward, valueProp('x', 'X', 'text')]), databasePage('proj', 'Projects', [valueProp('budget', 'Budget', 'number'), reverse])];
  applyMirror(vault);
  const toast = vi.fn();
  const dispatch = new Dispatch(() => {});
  const post = vi.fn((message) => {
    if (message.type === 'execute') issued.push(message as Batch);
  });
  const commands = new HostCommands(hostContext({ post, request: async () => ({}) }, dispatch));
  setHost({ ...normalHost, toast, execute: (batch) => commands.execute(batch) });
  function reply(batch: Batch, failure?: { index: number; error: string }) {
    for (const { id, database } of batch.commands.slice(0, failure?.index)) {
      vault.find((page) => page.id === id)!.database = database;
    }
    dispatch.dispatch(failure
      ? { type: 'commandResult', commandId: batch.commandId, ok: false, failedIndex: failure.index, error: failure.error }
      : { type: 'commandResult', commandId: batch.commandId, ok: true });
  }
  return { vault, reply, toast, post, vaultProps: () => ({ db: props(vault[0]!.database), proj: props(vault[1]!.database) }) };
}

function removePair() {
  expect(removeProperty('db', 'proj')).toBe(true);
  expect(issued).toHaveLength(1);
  expect(issued[0]!.commands.map(({ id }) => id)).toEqual(['proj', 'db']);
  expect(overlay()).toEqual(removedProps);
  return issued[0]!;
}

it('undoes and redoes a cell edit dispatched by the database planner', () => {
  const { vault } = fixture();
  applyMirror([...vault, {
    id: 'row', parent: 'db', title: 'Row', path: 'Tasks/Row.md', icon: null, properties: { x: 'before' },
  }]);
  const value = () => getMirror().pages.row?.properties.x;
  setValue('row', 'x', 'after');
  expect(value()).toBe('after');
  expect(stepProperties('undo')).toBe(true);
  expect(value()).toBe('before');
  expect(stepProperties('redo')).toBe(true);
  expect(value()).toBe('after');
});

describe('removing a relation pair', () => {
  it('a_pair_removal_refused_at_index_1_leaves_a_one_way_relation_and_one_toast', () => {
    const shell = fixture();
    shell.reply(removePair(), { index: 1, error: 'conflict: the page changed' });
    expect(shell.toast).toHaveBeenCalledExactlyOnceWith('conflict: the page changed', { tone: 'error' });
    expect(overlay()).toEqual(initialProps);
    expect(shell.vaultProps()).toEqual(oneWay);
    applyMirror(shell.vault);
    expect(overlay()).toEqual(oneWay);
    expect(reverseOfProp(getMirror(), 'db', 'proj')).toBeNull();
    expect(removeProperty('db', 'proj')).toBe(true);
    expect(issued).toHaveLength(2);
    expect(issued[1]!.commands.map(({ id }) => id)).toEqual(['db']);
    shell.reply(issued[1]!);
    applyMirror(shell.vault);
    expect(overlay()).toEqual(removedProps);
    expect(shell.toast).toHaveBeenCalledTimes(1);
  });

  it('a_pair_removal_refused_at_index_0_changes_nothing_and_toasts_once', () => {
    const shell = fixture();
    shell.reply(removePair(), { index: 0, error: 'read_only: the vault is read-only' });
    expect(shell.toast).toHaveBeenCalledExactlyOnceWith('read_only: the vault is read-only', { tone: 'error' });
    expect(shell.vaultProps()).toEqual(initialProps);
    expect(overlay()).toEqual(initialProps);
    applyMirror(shell.vault);
    expect(overlay()).toEqual(initialProps);
    expect(reverseOfProp(getMirror(), 'db', 'proj')).not.toBeNull();
    expect(removeProperty('db', 'proj')).toBe(true);
    expect(issued).toHaveLength(2);
    expect(issued[1]!.commands.map(({ id }) => id)).toEqual(['proj', 'db']);
    shell.reply(issued[1]!);
    applyMirror(shell.vault);
    expect(overlay()).toEqual(removedProps);
    expect(shell.toast).toHaveBeenCalledTimes(1);
  });

  it('a_pair_removal_refused_synchronously_posts_nothing', () => {
    const shell = fixture();
    setCommandReducer((_state, commands) => {
      if ((commands[1] as Command | undefined)?.type === 'database.set') throw new CoreError('optimistic conflict');
      return {};
    });
    expect(removeProperty('db', 'proj')).toBe(false);
    expect(shell.toast).toHaveBeenCalledExactlyOnceWith('optimistic conflict', { tone: 'error' });
    expect(shell.post).not.toHaveBeenCalled();
    expect(overlay()).toEqual(initialProps);
  });

  it('host_refusals_are_toasted_once_by_hostcommands_not_by_the_glue', () => {
    const shell = fixture();
    const batch = removePair();
    expect(shell.toast).not.toHaveBeenCalled();
    shell.reply(batch, { index: 0, error: 'conflict' });
    expect(shell.toast).toHaveBeenCalledExactlyOnceWith('conflict', { tone: 'error' });
  });
});

it('uses vault paths to break template order ties through an unrelated optimistic edit', () => {
  const database = databasePage('db', 'Tasks', []);
  const later: MirrorPage = { id: 'a', path: 'Z/Template.md', title: 'Later', parent: 'folder-z', icon: null, extra: { templateFor: 'db' } };
  const earlier: MirrorPage = { ...later, id: 'z', path: 'A/Template.md', title: 'Earlier', parent: 'folder-a' };
  applyMirror([database, later, earlier]);
  const ids = () => templatesOf(getMirror(), 'db').map(({ id }) => id);
  expect(getMirror().pages.a?.order).toBe(getMirror().pages.z?.order);
  expect(ids()).toEqual(['z', 'a']);
  expect(beginBatch('a4:unrelated', [
    { type: 'page.rename', id: 'db', title: 'Renamed tasks', now: 1 },
    { type: 'page.create', id: 'unconfirmed', parentId: null, now: 1 },
  ]).ok).toBe(true);
  try {
    expect(getMirror().pages.db?.title).toBe('Renamed tasks');
    expect(getMirror().pages.unconfirmed).toBeDefined();
    expect(ids()).toEqual(['z', 'a']);
    expect(mirrorPath('z')).toBe('A/Template.md');
    expect(mirrorPath('unconfirmed')).toBeNull();
  } finally {
    settleBatch('a4:unrelated', false);
  }
  applyMirror([database, { ...later, path: 'M/Template.md' }]);
  expect(ids()).toEqual(['a']);
  expect(mirrorPath('a')).toBe('M/Template.md');
  expect(mirrorPath('z')).toBeNull();
  expect(mirrorPath('unknown')).toBeNull();
});
