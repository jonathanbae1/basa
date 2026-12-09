// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { DatabaseDef } from '../../core/model';
import { useWorkspace } from '../../host/workspace';
import { PageProperties } from './PageProperties';
import { templateTarget } from '../../core/database';
import { byLabel, byText, change, cleanup, click, createElement, key, mountDatabase, render } from './database/testkit';
import type { Mounted } from './database/testkit';

afterEach(cleanup);

const database = {
  properties: [
    { id: 'status', name: 'Status', type: 'select', options: [{ id: 'o1', name: 'Applied', color: 'blue' }, { id: 'o2', name: 'Offer', color: 'green' }] },
    { id: 'tags', name: 'Tags', type: 'multiSelect', options: [{ id: 't1', name: 'a', color: 'gray' }, { id: 't2', name: 'b', color: 'gray' }] },
    { id: 'notes', name: 'Notes', type: 'text', options: [] },
    { id: 'count', name: 'Count', type: 'number', options: [] },
    { id: 'done', name: 'Done', type: 'checkbox', options: [] },
    { id: 'total', name: 'Total', type: 'formula', formula: '1', options: [] },
    { id: 'made', name: 'Made', type: 'created', options: [] },
  ],
  views: [{ id: 'v', type: 'table', name: 'Table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }],
} as unknown as DatabaseDef;

const template = (extra: Record<string, unknown>) => ({
  id: 'tpl', path: 'Templates/Interview.md', title: 'Interview', icon: null, parent: null, extra: { templateFor: 'db', ...extra },
});

// the properties of the template page as the shell shows them
function Live() {
  const state = useWorkspace();
  const page = state.pages['tpl']!;
  return createElement(PageProperties, { page, database: templateTarget(state, page), editable: true, adding: false, onAdded: () => {} });
}

async function open(extra: Record<string, unknown>) {
  const mounted = mountDatabase(database, [], [template(extra)]);
  const container = await render(createElement(Live));
  return { mounted, container };
}
const extraOf = (mounted: Mounted) => mounted.page('tpl').extra;
const names = (container: HTMLElement) => [...container.querySelectorAll('.row-prop-name')].map((element) => element.textContent);
const input = (label: string) => byLabel<HTMLInputElement>(label);

describe('the properties of a database template', () => {
  it('hide the templateFor key and show the editors of the properties of the database in its place', async () => {
    const { container } = await open({});
    expect(container.textContent).not.toContain('templateFor');
    // formula and created cells are worked out for each row, so a template has none to set
    expect(names(container)).toEqual(['Status', 'Tags', 'Notes', 'Count', 'Done']);
    expect(container.querySelector('.row-prop.is-extra')).toBeNull();
  });

  it('show the values its keys hold, matched to the properties by name', async () => {
    const { container } = await open({ status: 'Applied', Notes: 'Due {{date}}', Tags: ['a', 'b'], Count: 4, Done: true });
    expect(container.querySelector('.prop-select .chip, .prop-select')?.textContent).toContain('Applied');
    expect(input('Notes of Interview').value).toBe('Due {{date}}');
    expect(input('Count of Interview').value).toBe('4');
    expect(input('Done of Interview').checked).toBe(true);
    // a value is a property, not frontmatter that is no column: none of them is listed twice
    expect(container.querySelector('.row-prop.is-extra')).toBeNull();
  });

  it('keep other frontmatter as it is shown on any page', async () => {
    const { container } = await open({ other: 'kept' });
    expect(container.querySelector('.row-prop.is-extra')?.textContent).toContain('other');
  });

  it('write a text value to the frontmatter under the property name, keeping templateFor and other keys', async () => {
    const { mounted } = await open({ other: 'kept' });
    const notes = input('Notes of Interview');
    await change(notes, 'Due {{date}}');
    await key(notes, 'Enter');
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', other: 'kept', Notes: 'Due {{date}}' });
    // set as frontmatter, not as an index property: the batch is one setFields with no `properties`
    const commands = mounted.execute.mock.calls.flatMap((call) => call[0]);
    expect(commands).toEqual([expect.objectContaining({ type: 'page.setFields', id: 'tpl', extra: expect.any(Object) })]);
    expect('properties' in commands[0]!).toBe(false);
    expect(input('Notes of Interview').value).toBe('Due {{date}}');
  });

  it('write a token that starts a value as a plain string for the writer to quote', async () => {
    const { mounted } = await open({});
    const notes = input('Notes of Interview');
    await change(notes, '{{date}}');
    await key(notes, 'Enter');
    expect(extraOf(mounted).Notes).toBe('{{date}}');
  });

  it('write a picked option as its name, and clear the key when the pick is taken back', async () => {
    const { mounted } = await open({});
    await click(byLabel('Status of Interview'));
    await click(byText('[role="option"]', 'Offer'));
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', Status: 'Offer' });
    await click(byLabel('Status of Interview'));
    await click(byText('button.option-row', 'Clear'));
    expect(extraOf(mounted)).toEqual({ templateFor: 'db' });
  });

  it('write several options as a list of names', async () => {
    const { mounted } = await open({});
    await click(byLabel('Tags of Interview'));
    await click(byText('[role="option"]', 'b'));
    await click(byText('[role="option"]', 'a'));
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', Tags: ['b', 'a'] });
  });

  it('write a checkbox as true and a number as a number', async () => {
    const { mounted } = await open({});
    await click(input('Done of Interview'));
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', Done: true });
    const count = input('Count of Interview');
    await change(count, '7');
    await key(count, 'Enter');
    expect(extraOf(mounted)).toEqual({ templateFor: 'db', Done: true, Count: 7 });
  });

  it('are untouched on a page that is no template: its templateFor-less frontmatter is plain frontmatter', async () => {
    mountDatabase(database, [], [{ id: 'tpl', path: 'p.md', title: 'P', icon: null, parent: null, extra: { Status: 'Applied' } }] as never);
    const container = await render(createElement(Live));
    // no database: nothing is a property of one
    expect(names(container)).toEqual(['Status']);
    expect(container.querySelector('.row-prop.is-extra')).not.toBeNull();
  });
});
