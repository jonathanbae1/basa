// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ViewDef } from '../../../core/model';
import { cleanup, createElement, render } from './testkit';
import { fitTabs, ViewTabs } from './ViewTabs';

afterEach(cleanup);

const view = (id: string, name: string): ViewDef => ({ id, name, type: 'table', filters: [], sorts: [], groupBy: null, dateProp: null, hidden: [] });

// A web view that reads the page as soon as it is drawn (the template preview) finds the tabs in the first render: they
// are tabs from the start, not a stand-in that a chunk replaces.
describe('the view tabs', () => {
  it('are role=tab, with the chosen one selected, in the render that draws them', async () => {
    const views = [view('a', 'All'), view('b', 'By status')];
    const container = await render(createElement(ViewTabs, { views, active: views[1]!, editable: true, onChoose: vi.fn(), onSettings: vi.fn(), onAdd: vi.fn() }));
    const tabs = [...container.querySelectorAll('[role=tab]')];
    expect(tabs.map((tab) => tab.textContent?.trim())).toEqual(['All', 'By status']);
    expect(tabs.map((tab) => tab.getAttribute('aria-selected'))).toEqual(['false', 'true']);
  });
});

// five tabs of 100 px; the "N more" button is 60 px and the add button 24 px; tabs are 2 px apart
const tabs = [100, 100, 100, 100, 100];

describe('which view tabs fit', () => {
  it('shows every tab when they fit with the add button', () => {
    expect(fitTabs(tabs, 0, 5 * 100 + 4 * 2 + 2 + 24, 60, 24)).toBeNull();
  });

  it('keeps the first tabs that fit beside the more and add buttons', () => {
    // 400 - 26 (add) - 62 (more) = 312: three tabs take 304
    expect(fitTabs(tabs, 0, 400, 60, 24)).toEqual([0, 1, 2]);
  });

  it('keeps the chosen tab when it is past the ones that fit', () => {
    expect(fitTabs(tabs, 4, 400, 60, 24)).toEqual([0, 1, 4]);
  });

  it('shows the chosen tab alone when nothing else fits', () => {
    expect(fitTabs(tabs, 3, 150, 60, 24)).toEqual([3]);
  });

  it('shows every tab while the strip has no width to measure', () => {
    expect(fitTabs(tabs, 2, 0, 60, 24)).toBeNull();
  });
});
