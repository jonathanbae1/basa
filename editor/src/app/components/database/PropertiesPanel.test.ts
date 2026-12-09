// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import type { DatabaseDef, ViewDef } from '../../../core/model';
import { PropertiesPanel } from './PropertiesPanel';
import { byLabel, change, cleanup, click, createElement, key, labelled, lastDatabase, live, mountDatabase, render } from './testkit';

afterEach(cleanup);

const props = ['a', 'b', 'c'].map((id) => ({ id, name: id.toUpperCase(), type: 'text' as const, options: [] }));
const view = (extra: Partial<ViewDef> = {}, id = 'v'): ViewDef =>
  ({ id, type: 'table', name: id, filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [], ...extra }) as ViewDef;
const database = (views: ViewDef[]): DatabaseDef => ({ properties: props, views });

async function open(views: ViewDef[], editable = true) {
  const mounted = mountDatabase(database(views));
  const anchor = document.createElement('button');
  document.body.append(anchor);
  await render(
    live((db, current) =>
      createElement(PropertiesPanel, { dbId: 'db', database: db, view: current, editable, unclaimed: [], anchor, onClose: () => {} }),
    ),
  );
  return mounted;
}

const names = (list: string) =>
  [...byLabel(list).querySelectorAll('.db-prop-name')].map((element) => element.textContent);

describe('the Properties panel of a view', () => {
  it('lists what the view shows in order, and what it hides apart', async () => {
    await open([view({ properties: ['c', 'a'] })]);
    expect(names('Shown in this view')).toEqual(['C', 'A']);
    expect(names('Hidden in this view')).toEqual(['B']);
  });

  it('lists the properties of a view with no `properties` in the database order, minus its hidden ones', async () => {
    await open([view({ hidden: ['b'] })]);
    expect(names('Shown in this view')).toEqual(['A', 'C']);
    expect(names('Hidden in this view')).toEqual(['B']);
  });

  it('has no hidden list when nothing is hidden', async () => {
    await open([view()]);
    expect(labelled('Hidden in this view')).toBe(false);
  });
});

describe('the eye', () => {
  it('writes `properties` and no `hidden` for a view that lists its properties', async () => {
    const mounted = await open([view({ properties: ['a', 'b', 'c'] })]);
    await click(byLabel('Hide B'));
    expect(lastDatabase(mounted).views[0]).toMatchObject({ properties: ['a', 'c'], hidden: [] });
    expect(names('Hidden in this view')).toEqual(['B']);
    await click(byLabel('Show B'));
    expect(lastDatabase(mounted).views[0]).toMatchObject({ properties: ['a', 'c', 'b'], hidden: [] });
  });

  it('keeps writing `hidden` for a view that has no `properties` yet', async () => {
    const mounted = await open([view()]);
    await click(byLabel('Hide A'));
    const written = lastDatabase(mounted).views[0]!;
    expect(written.hidden).toEqual(['a']);
    expect(written.properties).toBeUndefined();
  });

  it('changes only the view it is for', async () => {
    const mounted = await open([view({ properties: ['a', 'b'] }, 'v'), view({ properties: ['a', 'b'] }, 'w')]);
    await click(byLabel('Hide A'));
    const written = lastDatabase(mounted);
    expect(written.views.find((item) => item.id === 'v')!.properties).toEqual(['b']);
    expect(written.views.find((item) => item.id === 'w')!.properties).toEqual(['a', 'b']);
  });

  it('is disabled for a view that can not be edited', async () => {
    await open([view()], false);
    expect(byLabel<HTMLButtonElement>('Hide A').disabled).toBe(true);
  });
});

describe('dragging to order', () => {
  const grips = () => [...document.querySelectorAll<HTMLButtonElement>('.db-prop-grip')];

  it('moves a property with the arrow keys and writes the order to the view alone', async () => {
    const mounted = await open([view({ properties: ['a', 'b', 'c'] }, 'v'), view({}, 'w')]);
    await key(grips()[0]!, 'ArrowDown');
    const written = lastDatabase(mounted);
    expect(written.views[0]!.properties).toEqual(['b', 'a', 'c']);
    expect(written.views[1]!.properties).toBeUndefined();
    // the database's own order is untouched
    expect(written.properties.map((item) => item.id)).toEqual(['a', 'b', 'c']);
    expect(names('Shown in this view')).toEqual(['B', 'A', 'C']);
    await key(grips()[2]!, 'ArrowUp');
    expect(lastDatabase(mounted).views[0]!.properties).toEqual(['b', 'c', 'a']);
  });

  it('turns the order of a view with hidden properties into `properties`, dropping `hidden`', async () => {
    const mounted = await open([view({ hidden: ['b'] })]);
    await key(grips()[0]!, 'ArrowDown');
    expect(lastDatabase(mounted).views[0]).toMatchObject({ properties: ['c', 'a'], hidden: [] });
  });

  it('does nothing at either end of the list', async () => {
    const mounted = await open([view({ properties: ['a', 'b'] })]);
    await key(grips()[0]!, 'ArrowUp');
    await key(grips()[1]!, 'ArrowDown');
    expect(mounted.execute).not.toHaveBeenCalled();
  });
});

describe('a new property', () => {
  it('appears among the shown ones of a view that lists its properties', async () => {
    const mounted = await open([view({ properties: ['a'] })]);
    await change(byLabel<HTMLInputElement>('New property name'), 'Extra');
    await click([...document.querySelectorAll<HTMLButtonElement>('button')].find((button) => button.textContent === 'Add')!);
    const written = lastDatabase(mounted);
    const added = written.properties.find((item) => item.name === 'Extra')!;
    expect(written.views[0]!.properties).toEqual(['a', added.id]);
    expect(names('Shown in this view')).toEqual(['A', 'Extra']);
  });
});
