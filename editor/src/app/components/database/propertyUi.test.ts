// @vitest-environment happy-dom
// the property UI: both sides of a relation, rollups, number formats, property buttons and the refusal of a
// sub-item parent that would make a cycle
import { afterEach, describe, expect, it } from 'vitest';
import { aggregateFunctions } from '../../../core/loader';
import { dateKey } from '../../../core/daily';
import type { DatabaseDef, PropDef, ViewDef } from '../../../core/model';
import type { Command } from '../../../host/EditorHost';
import { getHost } from '../../../host/EditorHost';
import { useWorkspace } from '../../../host/workspace';
import { PropertySettings } from './PropertySettings';
import { aggregateLabel, checkButton } from './PropertyFormat';
import { PropertyDisplay, PropertyInput } from './PropertyValue';
import { removeProperty, runPropertyButton, setReverseShown } from './actions';
import { act, byLabel, byText, click, createElement, cleanup, mountDatabase, render } from './testkit';
import type { Mounted, RowInput } from './testkit';

afterEach(cleanup);

type Extra = NonNullable<Parameters<typeof mountDatabase>[2]>[number];

const view = (id: string): ViewDef =>
  ({ id, type: 'table', name: id, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] }) as ViewDef;
const prop = (id: string, extra: Partial<PropDef> = {}): PropDef => ({ id, name: id.toUpperCase(), type: 'text', options: [], ...extra });
const page = (id: string, title: string, parent: string | null, path: string, more: Record<string, unknown> = {}): Extra =>
  ({ id, title, path, icon: null, parent, ...more }) as Extra;
const database = (id: string, title: string, db: DatabaseDef): Extra => page(id, title, null, `${title}.md`, { kind: 'database', database: db });

const commands = (mounted: Mounted): Command[] => mounted.execute.mock.calls.flatMap((call) => call[0]);
// the button's actions are awaited one after another, so the microtasks are let run before the commands are read
const settled = () =>
  act(async () => {
    for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
  });

// every command batch is replayed on the mirror, so the screen reads the property and the row as written
function Live({ dbId, id, propId, editable = true }: { dbId: string; id: string; propId: string; editable?: boolean }) {
  const state = useWorkspace();
  const current = state.pages[dbId]!.database!.properties.find((item) => item.id === propId)!;
  return createElement(PropertyInput, { dbId, prop: current, row: state.pages[id]!, editable });
}
const cellOf = (dbId: string, id: string, propId: string, editable = true) =>
  render(createElement(Live, { dbId, id, propId, editable }));

function Settings({ dbId, propId }: { dbId: string; propId: string }) {
  const state = useWorkspace();
  const db = state.pages[dbId]!.database!;
  const anchor = document.body.appendChild(document.createElement('button'));
  return createElement(PropertySettings, {
    dbId, database: db, prop: db.properties.find((item) => item.id === propId)!, view: db.views[0], visible: db.properties, anchor, onClose: () => {},
  });
}

const optionLabels = () =>
  [...document.querySelectorAll('[role="option"] .select-option-text > :first-child')].map((node) => node.textContent);
async function pick(selectLabel: string, optionLabel: string) {
  await click(byLabel(selectLabel));
  const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (node) => node.querySelector('.select-option-text > :first-child')?.textContent === optionLabel,
  );
  if (!option) throw new Error(`no option "${optionLabel}" in ${optionLabels().join(', ')}`);
  await click(option);
}

// Tasks ('db') relate to Projects ('proj'); two projects are called Alpha. Projects show the tasks that link to them
const projectRows = [
  page('p1', 'Alpha', 'proj', 'Projects/Alpha.md', { properties: { budget: 100 } }),
  page('p2', 'Alpha', 'proj', 'Projects/Alpha 2.md', { properties: { budget: 50 } }),
  page('p3', 'Beta', 'proj', 'Projects/Beta.md', { properties: { budget: 250 } }),
];
const forward = prop('proj', { name: 'Project', type: 'relation', relation: { database: 'proj' } });
const reverse = prop('tasks', { name: 'Tasks', type: 'relation', relation: { database: 'db', reverseOf: 'proj' } });
const projectsDb = (extra: PropDef[] = []): DatabaseDef => ({
  properties: [prop('budget', { name: 'Budget', type: 'number' }), prop('done', { name: 'Done', type: 'checkbox' }), reverse, ...extra],
  views: [view('v')],
});
const tasksDb = (extra: PropDef[] = []): DatabaseDef => ({ properties: [forward, ...extra], views: [view('v')] });
const taskRows: RowInput[] = [
  { id: 't1', title: 'Task 1', properties: { proj: ['Projects/Alpha'] } },
  { id: 't2', title: 'Task 2' },
];
const mountRelation = (extraTasks: PropDef[] = [], rows: RowInput[] = taskRows) =>
  mountDatabase(tasksDb(extraTasks), rows, [database('proj', 'Projects', projectsDb()), ...projectRows]);

describe('the relation picker', () => {
  it('lists only the rows of the database the relation names, and writes the path when the title is not unique', async () => {
    const mounted = mountRelation();
    await cellOf('db', 't2', 'proj');
    await click(byLabel('Project of Task 2'));
    const options = [...document.querySelectorAll<HTMLElement>('.relation-option')];
    expect(options.map((node) => node.textContent)).toEqual(['Alpha', 'Alpha', 'Beta']);
    await click(options[1]!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 't2', values: { proj: ['Projects/Alpha 2'] } })]);
  });

  it('writes the title when it is unique', async () => {
    const mounted = mountRelation();
    await cellOf('db', 't2', 'proj');
    await click(byLabel('Project of Task 2'));
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')].find((node) => node.textContent === 'Beta')!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ id: 't2', values: { proj: ['Beta'] } })]);
  });

  it('does not offer a page of another database', async () => {
    mountDatabase(tasksDb(), taskRows, [database('proj', 'Projects', projectsDb()), ...projectRows, page('other', 'Elsewhere', null, 'Elsewhere.md')]);
    await cellOf('db', 't2', 'proj');
    await click(byLabel('Project of Task 2'));
    expect(document.body.textContent).not.toContain('Elsewhere');
  });

  it('shows a link that names two pages as a broken chip with a tooltip', async () => {
    mountRelation([], [{ id: 't1', title: 'Task 1', properties: { proj: ['Alpha'] } }]);
    await cellOf('db', 't1', 'proj');
    const chip = document.querySelector<HTMLElement>('.relation-chip')!;
    expect(chip.className).toContain('is-missing');
    expect(chip.title).toMatch(/more than one/);
  });

  it('replaces the link when the relation is limited to one', async () => {
    const limited = { ...forward, relation: { database: 'proj', limit: 1 } };
    const mounted = mountDatabase({ properties: [limited], views: [view('v')] }, taskRows, [database('proj', 'Projects', projectsDb()), ...projectRows]);
    await cellOf('db', 't1', 'proj');
    await click(byLabel('Project of Task 1'));
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')].find((node) => node.textContent === 'Beta')!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ id: 't1', values: { proj: ['Beta'] } })]);
  });
});

describe('the other side of a relation', () => {
  it('lists the rows that link here, and adding one writes the forward property of that row', async () => {
    const mounted = mountRelation();
    await cellOf('proj', 'p1', 'tasks');
    expect(document.querySelector('.relation-chip')!.textContent).toBe('Task 1');
    await click(byLabel('Tasks of Alpha'));
    const options = [...document.querySelectorAll<HTMLElement>('.relation-option')];
    expect(options.map((node) => node.textContent)).toEqual(['Task 1', 'Task 2']);
    await click(options[1]!);
    // Alpha's title is not unique, so the link is its path
    expect(commands(mounted)).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 't2', values: { proj: ['Projects/Alpha'] } })]);
  });

  it('removing a row clears its link in the forward property and writes nothing on this row', async () => {
    const mounted = mountRelation();
    await cellOf('proj', 'p1', 'tasks');
    await click(byLabel('Tasks of Alpha'));
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')][0]!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 't1', values: { proj: null } })]);
  });

  it('keeps the other links of the row it removes this one from', async () => {
    const mounted = mountRelation([], [{ id: 't1', title: 'Task 1', properties: { proj: ['Projects/Alpha', 'Beta'] } }]);
    await cellOf('proj', 'p1', 'tasks');
    await click(byLabel('Tasks of Alpha'));
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')][0]!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ id: 't1', values: { proj: ['Beta'] } })]);
  });
});

describe('"Show on"', () => {
  const settingsFor = async (dbId: string, propId: string) => render(createElement(Settings, { dbId, propId }));

  it('adds the reverse property to the target database in one database.set, and removes it', async () => {
    const mounted = mountDatabase(tasksDb(), taskRows, [database('proj', 'Projects', { properties: [prop('budget', { type: 'number' })], views: [view('v')] }), ...projectRows]);
    await settingsFor('db', 'proj');
    const box = [...document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].find((node) => node.nextElementSibling?.textContent === 'Show on Projects')!;
    expect(box.checked).toBe(false);
    await click(box);
    const sent = commands(mounted);
    expect(sent).toHaveLength(1);
    const set = sent[0] as Extract<Command, { type: 'database.set' }>;
    expect(set).toMatchObject({ type: 'database.set', id: 'proj' });
    expect(set.database.properties.at(-1)).toMatchObject({ type: 'relation', name: 'Related to Jobs', relation: { database: 'db', reverseOf: 'proj' } });
    expect(mounted.page('proj').database!.properties.at(-1)!.relation).toEqual({ database: 'db', reverseOf: 'proj' });
    mounted.execute.mockClear();
    const on = [...document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].find((node) => node.nextElementSibling?.textContent === 'Show on Projects')!;
    expect(on.checked).toBe(true);
    await click(on);
    expect(mounted.page('proj').database!.properties.map((item) => item.id)).toEqual(['budget']);
  });

  // a copy of a database keeps its property ids, so the reverse property is told by the database it comes from
  const copyScenario = () => {
    const copyReverse = prop('copytasks', { name: 'Copy tasks', type: 'relation', relation: { database: 'dbCopy', reverseOf: 'proj' } });
    return mountDatabase(tasksDb(), taskRows, [
      database('proj', 'Projects', projectsDb([copyReverse])),
      ...projectRows,
      database('dbCopy', 'Tasks copy', tasksDb()),
    ]);
  };

  it('turning it off in a copy removes only the copy\'s reverse property', async () => {
    const mounted = copyScenario();
    expect(setReverseShown('dbCopy', mounted.page('dbCopy').database!.properties[0]!, false)).toBe(true);
    expect(mounted.page('proj').database!.properties.map((item) => item.id)).toEqual(['budget', 'done', 'tasks']);
  });

  it('removing the relation in a copy removes only the copy\'s reverse property', async () => {
    const mounted = copyScenario();
    expect(removeProperty('dbCopy', 'proj')).toBe(true);
    expect(mounted.page('dbCopy').database!.properties).toEqual([]);
    expect(mounted.page('proj').database!.properties.map((item) => item.id)).toEqual(['budget', 'done', 'tasks']);
  });

  it('removing the relation in the original leaves the copy\'s reverse property', async () => {
    const mounted = copyScenario();
    expect(removeProperty('db', 'proj')).toBe(true);
    expect(mounted.page('proj').database!.properties.map((item) => item.id)).toEqual(['budget', 'done', 'copytasks']);
  });
});

describe('sub-items parent', () => {
  const parent = prop('parent', { name: 'Parent item', type: 'relation', relation: { database: 'db', limit: 1 } });
  const mountTree = () =>
    mountDatabase(
      { properties: [parent], views: [view('v')], subItems: 'parent' },
      [
        { id: 'a', title: 'A' },
        { id: 'b', title: 'B', properties: { parent: ['A'] } },
        { id: 'c', title: 'C' },
      ],
    );

  it('refuses a parent that is one of the row\'s own sub-items, says so and writes nothing', async () => {
    const mounted = mountTree();
    await cellOf('db', 'a', 'parent');
    await click(byLabel('Parent item of A'));
    expect([...document.querySelectorAll('.relation-option')].map((node) => node.textContent)).toEqual(['B', 'C']);
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')].find((node) => node.textContent === 'B')!);
    expect(mounted.execute).not.toHaveBeenCalled();
    expect(getHost().toast).toHaveBeenCalledWith(expect.stringMatching(/sub-item/), expect.objectContaining({ tone: 'error' }));
  });

  it('writes a parent that makes no cycle, in place of the old one', async () => {
    const mounted = mountTree();
    await cellOf('db', 'b', 'parent');
    await click(byLabel('Parent item of B'));
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')].find((node) => node.textContent === 'C')!);
    expect(commands(mounted)).toEqual([expect.objectContaining({ id: 'b', values: { parent: ['C'] } })]);
    expect(getHost().toast).not.toHaveBeenCalled();
  });

  it('refuses the same cycle from the other side, a sub-item added to its own sub-item', async () => {
    const reverseParent = prop('subs', { name: 'Sub-items', type: 'relation', relation: { database: 'db', reverseOf: 'parent' } });
    const mounted = mountDatabase(
      { properties: [parent, reverseParent], views: [view('v')], subItems: 'parent' },
      [{ id: 'a', title: 'A' }, { id: 'b', title: 'B', properties: { parent: ['A'] } }],
    );
    await cellOf('db', 'b', 'subs');
    await click(byLabel('Sub-items of B'));
    // A is B's parent: making A a sub-item of B would loop
    await click([...document.querySelectorAll<HTMLElement>('.relation-option')].find((node) => node.textContent === 'A')!);
    expect(mounted.execute).not.toHaveBeenCalled();
  });
});

describe('rollup settings', () => {
  const rollupDb = (rollup: NonNullable<PropDef['rollup']>): DatabaseDef => ({
    properties: [forward, prop('total', { name: 'Total', type: 'rollup', rollup })],
    views: [view('v')],
  });
  const open = async (rollup: NonNullable<PropDef['rollup']>) => {
    const mounted = mountDatabase(rollupDb(rollup), taskRows, [database('proj', 'Projects', projectsDb()), ...projectRows]);
    await render(createElement(Settings, { dbId: 'db', propId: 'total' }));
    return mounted;
  };
  const savedRollup = (mounted: Mounted) =>
    (commands(mounted).filter((command) => command.type === 'database.set').at(-1) as Extract<Command, { type: 'database.set' }>).database.properties.find((item) => item.id === 'total')!.rollup;

  it('offers the functions of a number for a number property', async () => {
    await open({ relation: 'proj', property: 'budget', function: 'sum' });
    await click(byLabel('Calculate'));
    expect(optionLabels()).toEqual(aggregateFunctions('number').map(aggregateLabel));
    expect(optionLabels()).toContain('Sum');
    expect(optionLabels()).not.toContain('Checked');
    expect(optionLabels()).not.toContain('Earliest date');
  });

  it('offers only the functions of a checkbox for a checkbox property', async () => {
    await open({ relation: 'proj', property: 'done', function: 'checked' });
    await click(byLabel('Calculate'));
    expect(optionLabels()).toEqual(aggregateFunctions('checkbox').map(aggregateLabel));
    expect(optionLabels()).not.toContain('Sum');
  });

  it('reads the properties of the related database, and its title', async () => {
    await open({ relation: 'proj', property: 'title', function: 'countAll' });
    await click(byLabel('Property'));
    expect(optionLabels()).toEqual(['Name', 'Budget', 'Done', 'Tasks']);
  });

  it('keeps the function when the new property allows it, and falls back to counting when it does not', async () => {
    const mounted = await open({ relation: 'proj', property: 'budget', function: 'sum' });
    await pick('Property', 'Done');
    expect(savedRollup(mounted)).toEqual({ relation: 'proj', property: 'done', function: 'countAll' });
  });

  it('starts a rollup with a valid definition once its relation is chosen', async () => {
    const mounted = mountDatabase(
      { properties: [forward, prop('total', { name: 'Total', type: 'rollup' })], views: [view('v')] },
      taskRows,
      [database('proj', 'Projects', projectsDb()), ...projectRows],
    );
    await render(createElement(Settings, { dbId: 'db', propId: 'total' }));
    await pick('Relation', 'Project');
    expect(savedRollup(mounted)).toEqual({ relation: 'proj', property: 'title', function: 'countAll' });
  });

  it('is in the type picker, and the reverse relation is not', async () => {
    mountDatabase(rollupDb({ relation: 'proj', property: 'budget', function: 'sum' }), taskRows, [database('proj', 'Projects', projectsDb()), ...projectRows]);
    await render(createElement(Settings, { dbId: 'db', propId: 'total' }));
    await click(byLabel('Type'));
    expect(optionLabels()).toEqual(expect.arrayContaining(['Rollup', 'Button', 'Relation']));
    expect(optionLabels().filter((label) => label === 'Relation')).toHaveLength(1);
  });

  it('shows the rolled up value of each row, formatted', async () => {
    mountDatabase(
      { properties: [forward, prop('total', { name: 'Total', type: 'rollup', rollup: { relation: 'proj', property: 'budget', function: 'sum' }, numberFormat: 'currency', currency: 'KRW' })], views: [view('v')] },
      [{ id: 't1', title: 'Task 1', properties: { proj: ['Projects/Alpha', 'Beta'] } }],
      [database('proj', 'Projects', projectsDb()), ...projectRows],
    );
    await cellOf('db', 't1', 'total');
    expect(document.querySelector('.prop-computed')!.textContent).toBe('₩350');
  });

  it('shows a rollup that cannot be worked out as an error, like a formula', async () => {
    mountDatabase(
      { properties: [forward, prop('total', { name: 'Total', type: 'rollup', rollup: { relation: 'proj', property: 'budget', function: 'earliest' } })], views: [view('v')] },
      [{ id: 't1', title: 'Task 1', properties: { proj: ['Beta'] } }],
      [database('proj', 'Projects', projectsDb()), ...projectRows],
    );
    await cellOf('db', 't1', 'total');
    expect(document.querySelector('.prop-error')).not.toBeNull();
  });
});

describe('number formats', () => {
  const numberCell = async (extra: Partial<PropDef>, value: number) => {
    mountDatabase({ properties: [prop('n', { name: 'N', type: 'number', ...extra })], views: [view('v')] }, [{ id: 'r', title: 'Row', properties: { n: value } }]);
    await cellOf('db', 'r', 'n');
    return document.querySelector<HTMLElement>('button')!.textContent;
  };

  it('writes money in the currency, KRW and JPY without decimals', async () => {
    expect(await numberCell({ numberFormat: 'currency', currency: 'KRW' }, 1234.5)).toBe('₩1,235');
    cleanup();
    expect(await numberCell({ numberFormat: 'currency', currency: 'USD' }, 1234.5)).toBe('$1,234.50');
    cleanup();
    expect(await numberCell({ numberFormat: 'currency' }, 5)).toBe('$5.00');
  });

  it('writes a percent of the stored fraction', async () => {
    expect(await numberCell({ numberFormat: 'percent' }, 0.25)).toBe('25%');
  });

  it('writes commas and decimals', async () => {
    expect(await numberCell({ numberFormat: 'commas' }, 1234567)).toBe('1,234,567');
    cleanup();
    expect(await numberCell({ decimals: 2 }, 3.14159)).toBe('3.14');
  });

  it('keeps the stored number in the field that opens, whatever the format shows', async () => {
    const mounted = mountDatabase({ properties: [prop('n', { name: 'N', type: 'number', numberFormat: 'percent' })], views: [view('v')] }, [{ id: 'r', title: 'Row', properties: { n: 0.25 } }]);
    await cellOf('db', 'r', 'n');
    await click(document.querySelector<HTMLElement>('button')!);
    expect(document.querySelector<HTMLInputElement>('input[type="number"]')!.value).toBe('0.25');
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('shows a number without a format as the plain field it was', async () => {
    mountDatabase({ properties: [prop('n', { name: 'N', type: 'number' })], views: [view('v')] }, [{ id: 'r', title: 'Row', properties: { n: 7 } }]);
    await cellOf('db', 'r', 'n');
    expect(document.querySelector('button')).toBeNull();
    expect(document.querySelector<HTMLInputElement>('input[type="number"]')!.value).toBe('7');
  });

  it('is shown the same on a card or a list', async () => {
    mountDatabase({ properties: [], views: [view('v')] });
    await render(createElement(PropertyDisplay, { prop: prop('n', { type: 'number', numberFormat: 'currency', currency: 'EUR' }), value: 1234.5 }));
    expect(document.body.textContent).toBe('€1,234.50');
  });

  it('is set from the settings: currency with its code, and decimals', async () => {
    const mounted = mountDatabase({ properties: [prop('n', { name: 'N', type: 'number' })], views: [view('v')] });
    await render(createElement(Settings, { dbId: 'db', propId: 'n' }));
    await pick('Number format', 'Currency');
    await pick('Currency', 'KRW');
    await pick('Decimal places', '2');
    expect(mounted.page('db').database!.properties[0]).toMatchObject({ numberFormat: 'currency', currency: 'KRW', decimals: 2 });
    await pick('Number format', 'Number');
    const plain = mounted.page('db').database!.properties[0]!;
    expect(plain.numberFormat).toBeUndefined();
    expect(plain.currency).toBeUndefined();
  });

  it('keeps the progress bar option beside the format', async () => {
    const mounted = mountDatabase({ properties: [prop('n', { name: 'N', type: 'number' })], views: [view('v')] });
    await render(createElement(Settings, { dbId: 'db', propId: 'n' }));
    await click([...document.querySelectorAll<HTMLElement>('[role="radio"]')].find((node) => node.textContent === 'Progress bar')!);
    expect(mounted.page('db').database!.properties[0]!.display).toBe('bar');
    expect(byLabel('Number format')).toBeTruthy();
  });
});

describe('a property button', () => {
  const stamp = prop('go', { name: 'Go', type: 'button', button: { label: 'Stamp', actions: [{ do: 'set', values: { At: '@today' } }] } });
  const buttonDb = (extra: PropDef[] = []): DatabaseDef => ({
    properties: [prop('at', { name: 'At', type: 'date' }), prop('flag', { name: 'Flag', type: 'checkbox' }), stamp, ...extra],
    views: [view('v')],
  });

  it('runs set with @today on its row through the host', async () => {
    const mounted = mountDatabase(buttonDb(), [{ id: 'r', title: 'Row' }]);
    await cellOf('db', 'r', 'go');
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((node) => node.textContent === 'Stamp')!);
    await settled();
    const today = dateKey(new Date());
    expect(commands(mounted)).toEqual([expect.objectContaining({ type: 'page.setProperties', id: 'r', values: { at: today } })]);
    expect(mounted.page('r').properties['at']).toBe(today);
  });

  it('toggles a checkbox with @toggle', async () => {
    const mounted = mountDatabase(
      { ...buttonDb(), properties: [...buttonDb().properties.slice(0, 2), prop('go', { name: 'Go', type: 'button', button: { label: 'Flip', actions: [{ do: 'set', values: { flag: '@toggle' } }] } })] },
      [{ id: 'r', title: 'Row', properties: { flag: true } }],
    );
    await cellOf('db', 'r', 'go');
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((node) => node.textContent === 'Flip')!);
    await settled();
    expect(commands(mounted)).toEqual([expect.objectContaining({ id: 'r', values: { flag: false } })]);
  });

  it('does nothing in a page that is not editable', async () => {
    const mounted = mountDatabase(buttonDb(), [{ id: 'r', title: 'Row' }]);
    await cellOf('db', 'r', 'go', false);
    const button = [...document.querySelectorAll<HTMLButtonElement>('button')].find((node) => node.textContent === 'Stamp')!;
    expect(button.disabled).toBe(true);
    await click(button);
    expect(await runPropertyButton('db', stamp, 'r', false)).toBe(false);
    await settled();
    expect(mounted.execute).not.toHaveBeenCalled();
  });

  it('refuses a set on a computed property and says which', async () => {
    const bad = prop('go', { name: 'Go', type: 'button', button: { label: 'Bad', actions: [{ do: 'set', values: { Total: 5 } }] } });
    const mounted = mountDatabase(buttonDb([prop('total', { name: 'Total', type: 'formula', formula: '1', result: 'number' })]), [{ id: 'r', title: 'Row' }]);
    expect(await runPropertyButton('db', bad, 'r', true)).toBe(false);
    expect(mounted.execute).not.toHaveBeenCalled();
    expect(getHost().toast).toHaveBeenCalledWith('Action 1 (set) failed: Property Total is computed', expect.objectContaining({ tone: 'error' }));
  });

  it('has no insert in its editor, and saves set with the property names as typed', async () => {
    const mounted = mountDatabase(buttonDb(), [{ id: 'r', title: 'Row' }]);
    await render(createElement(Settings, { dbId: 'db', propId: 'go' }));
    await click(byText('button', 'Edit button'));
    const kinds = [...byLabel<HTMLSelectElement>('Action type').options].map((option) => option.value);
    expect(kinds).toEqual(['add', 'set', 'open']);
    // the editor shows the property's name where the stored button has its id
    expect(byLabel<HTMLTextAreaElement>('Property values as JSON').value).toBe('{"At":"@today"}');
    byLabel<HTMLInputElement>('Button label').value = 'Flip';
    const values = byLabel<HTMLTextAreaElement>('Property values as JSON');
    values.value = '{"Flag":"@toggle"}';
    values.dispatchEvent(new Event('input'));
    await click(byText('button', 'Save button'));
    expect(mounted.page('db').database!.properties.find((item) => item.id === 'go')!.button).toEqual({ label: 'Flip', actions: [{ do: 'set', values: { Flag: '@toggle' } }] });
  });

  it('checks that a set names a writable property of the right type, and that no insert is saved', () => {
    const db = buttonDb([prop('total', { name: 'Total', type: 'formula', formula: '1', result: 'number' })]);
    const set = (values: Record<string, never | string | number>) => ({ label: 'x', actions: [{ do: 'set' as const, values }] });
    expect(checkButton(set({ At: '@today' }), db)).toEqual({ ok: true, button: set({ At: '@today' }) });
    expect(checkButton(set({ at: '@today' }), db)).toMatchObject({ ok: true });
    expect(checkButton(set({ Missing: 1 }), db)).toMatchObject({ ok: false });
    expect(checkButton(set({ Total: 1 }), db)).toMatchObject({ ok: false });
    expect(checkButton(set({ Flag: '@today' }), db)).toMatchObject({ ok: false });
    expect(checkButton(set({ At: '@toggle' }), db)).toMatchObject({ ok: false });
    expect(checkButton({ label: 'x', actions: [{ do: 'insert', markdown: 'hi' }] }, db)).toMatchObject({ ok: false });
    expect(checkButton({ label: 'x', actions: [{ do: 'open', page: '[[A]]' }] }, db)).toMatchObject({ ok: true });
  });
});
