import { describe, expect, it, vi } from 'vitest';
import { runButton } from './executor';
import type { PropDef } from '../../core/model';
import type { Command, Result } from '../../host/EditorHost';

const properties: PropDef[] = [
  { id: 'done-id', name: 'Done', type: 'checkbox', options: [] },
  { id: 'date-id', name: 'Due', type: 'date', options: [] },
  { id: 'name-id', name: 'Name', type: 'text', options: [] },
  { id: 'computed-id', name: 'Computed', type: 'formula', options: [] },
  { id: 'status-id', name: 'Status', type: 'select', options: [
    { id: 'todo-id', name: 'Todo', color: 'gray' }, { id: 'done-option-id', name: 'Done', color: 'green' },
  ] },
  { id: 'tags-id', name: 'Tags', type: 'multiSelect', options: [
    { id: 'urgent-id', name: 'Urgent', color: 'red' }, { id: 'work-id', name: 'Work', color: 'blue' },
  ] },
];
const props = () => properties;

describe('button actions', () => {
  it('runs in order and stops on refusal', async () => {
    const events: string[] = [];
    const result = await runButton({ label: 'Go', actions: [
      { do: 'add', into: '[[DB]]' }, { do: 'insert', markdown: 'text' },
      { do: 'open', page: '[[Page]]' }, { do: 'set', values: { Done: '@toggle' } },
      { do: 'open', page: '[[Never]]' },
    ] }, {
      resolve: target => target,
      execute: vi.fn(async (commands: Command[]): Promise<Result<void>> => { events.push(commands[0]!.type); return commands[0]!.type === 'page.setProperties' ? { ok: false, error: 'refused' } : { ok: true, value: undefined }; }),
      insert: () => events.push('insert'), open: id => events.push(id), propertiesOf: props,
      row: { id: 'row', databaseId: 'DB', values: { 'done-id': false } },
    });
    expect(events).toEqual(['page.create', 'insert', 'Page', 'page.setProperties']);
    expect(result).toEqual({ ok: false, error: 'Action 4 (set) failed: refused' });
  });
  it('finds the page of a link with an alias or a heading, and opens the heading', async () => {
    const execute = vi.fn(async (_commands: Command[]): Promise<Result<void>> => ({ ok: true, value: undefined }));
    const open = vi.fn();
    const result = await runButton({ label: 'Go', actions: [
      { do: 'add', into: '[[DB|Tasks]]', template: '[[Plan#Steps]]' }, { do: 'open', page: '[[Page#Next steps|Next]]' },
    ] }, { resolve: target => ['DB', 'Plan', 'Page'].includes(target) ? `${target}-id` : null, execute, open, insert: vi.fn(), propertiesOf: props });
    expect(result.ok).toBe(true);
    expect(execute.mock.calls[0]![0][0]).toMatchObject({ parentId: 'DB-id', templateId: 'Plan-id' });
    expect(open).toHaveBeenCalledWith('Page-id', 'Next steps');
  });
  it('rejects unknown actions before executing anything', async () => {
    const execute = vi.fn();
    expect((await runButton({ label: 'Bad', actions: [{ do: 'trash' }] }, { resolve: () => null, execute, open: vi.fn(), insert: vi.fn(), propertiesOf: props })).ok).toBe(false);
    expect(execute).not.toHaveBeenCalled();
  });
  it('resolves names and exact ids for add and set before sending', async () => {
    const execute = vi.fn(async (_commands: Command[]): Promise<Result<void>> => ({ ok: true, value: undefined }));
    const result = await runButton({ label: 'Go', actions: [
      { do: 'add', into: '[[DB]]', values: { name: 'Task', 'done-id': true } },
      { do: 'set', values: { DONE: '@toggle', 'date-id': '@today' } },
    ] }, {
      resolve: target => target, execute, open: vi.fn(), insert: vi.fn(), propertiesOf: props,
      row: { id: 'row', databaseId: 'DB', values: { 'done-id': false } },
      now: () => new Date(2026, 0, 2),
    });
    expect(result.ok).toBe(true);
    expect(execute.mock.calls[0]![0][0]).toMatchObject({ type: 'page.create', properties: { 'name-id': 'Task', 'done-id': true } });
    expect(execute.mock.calls[1]![0][0]).toMatchObject({ type: 'page.setProperties', values: { 'done-id': true, 'date-id': '2026-01-02' } });
  });
  it('refuses unknown, computed, and incorrectly typed values before any command', async () => {
    for (const values of [{ Missing: 1 }, { Computed: 1 }, { Name: '@today' }, { Due: '@toggle' }]) {
      const execute = vi.fn();
      const result = await runButton({ label: 'Go', actions: [{ do: 'add', into: '[[DB]]', template: '[[T]]', values }] }, {
        resolve: target => target, execute, open: vi.fn(), insert: vi.fn(), propertiesOf: props,
      });
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error).toContain(Object.keys(values)[0]);
      expect(execute).not.toHaveBeenCalled();
    }
  });
  it('resolves select and multi-select option names and IDs for add and set', async () => {
    const execute = vi.fn(async (_commands: Command[]): Promise<Result<void>> => ({ ok: true, value: undefined }));
    const result = await runButton({ label: 'Go', actions: [
      { do: 'add', into: '[[DB]]', values: { Status: 'todo', Tags: ['urgent', 'work-id'] } },
      { do: 'set', values: { Status: 'Done', Tags: ['Work', 'urgent-id'] } },
    ] }, {
      resolve: target => target, execute, open: vi.fn(), insert: vi.fn(), propertiesOf: props,
      row: { id: 'row', databaseId: 'DB', values: {} },
    });
    expect(result.ok).toBe(true);
    expect(execute.mock.calls[0]![0][0]).toMatchObject({ type: 'page.create', properties: { 'status-id': 'todo-id', 'tags-id': ['urgent-id', 'work-id'] } });
    expect(execute.mock.calls[1]![0][0]).toMatchObject({ type: 'page.setProperties', values: { 'status-id': 'done-option-id', 'tags-id': ['work-id', 'urgent-id'] } });
  });
  it('refuses an unknown select or multi-select option before sending', async () => {
    for (const values of [{ Status: 'Missing' }, { Tags: ['Urgent', 'Missing'] }]) {
      for (const action of [{ do: 'add', into: '[[DB]]', values }, { do: 'set', values }]) {
        const execute = vi.fn();
        const result = await runButton({ label: 'Go', actions: [action] }, {
          resolve: target => target, execute, open: vi.fn(), insert: vi.fn(), propertiesOf: props,
          row: { id: 'row', databaseId: 'DB', values: {} },
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
          expect(result.error).toContain(Object.keys(values)[0]);
          expect(result.error).toContain('Missing');
        }
        expect(execute).not.toHaveBeenCalled();
      }
    }
  });
});
