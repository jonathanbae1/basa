// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TITLE_PROP } from '../../../core/database';
import type { DatabaseDef } from '../../../core/model';
import { getHost, setHost, type EditorHost } from '../../../host/EditorHost';
import { applyMirror } from '../../../host/mirror';
import { mountDatabase } from '../../components/database/testkit';
import { renderCard } from './cards';

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('rich cards', () => {
  it('keeps quoted markup inert and only opens web sources on activation', () => {
    const open = vi.spyOn(getHost(), 'openExternal').mockImplementation(() => {});
    const target = document.createElement('div');
    const source = {
      kind: 'source' as const, title: 'Example', sourceKind: 'article',
      quote: '<img src="https://example.org/test">\nSecond line', url: 'https://example.org/story',
    };
    renderCard(target, { ...source, url: 'javascript:alert(1)' }, false);
    expect(target.querySelector('button, a, img')).toBeNull();
    renderCard(target, source, false);
    expect(target.textContent).toContain(source.quote);
    expect(target.querySelector('img')).toBeNull();
    expect(open).not.toHaveBeenCalled();
    target.querySelector<HTMLElement>('[role="link"]')!.click();
    expect(open).toHaveBeenCalledWith(source.url);
  });

  it('opens only the selected writer and instant range after a click', () => {
    const diffs = vi.spyOn(getHost(), 'openRunDiffs').mockImplementation(() => {});
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'agent-run', title: 'Review', agent: 'editor', result: 'ok', summary: 'Updated notes',
      start: '2026-06-02T09:00:00+09:00', finish: '2026-06-02T09:01:00+09:00', steps: ['Read', 'Edit'],
    }, true);
    expect(Array.from(target.querySelectorAll('li'), step => step.textContent)).toEqual(['Read', 'Edit']);
    expect(target.textContent).toContain('1분 0초');
    expect(diffs).not.toHaveBeenCalled();
    target.querySelector('button')!.click();
    expect(diffs).toHaveBeenCalledWith('editor', Date.UTC(2026, 5, 2), Date.UTC(2026, 5, 2, 0, 1));
  });

  it('classifies calendar days at local midnight, not UTC midnight', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 5, 2, 0, 1));
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'timeline', title: 'June', items: [
        { date: '2026-06-01', label: 'One' }, { date: '2026-06-02', label: 'Two' },
        { date: '2026-06-03', label: 'Three' },
      ],
    }, true);
    expect(Array.from(target.querySelectorAll('time'), time => time.textContent)).toEqual([
      '2026-06-01 · 지난 일정', '2026-06-02 · 오늘', '2026-06-03 · 예정',
    ]);
  });

  it('draws stats with text values, a delta coloured by its good direction, a note and a bound value', () => {
    const database: DatabaseDef = { properties: [], views: [{ id: 'v', type: 'table', name: 'All', groupBy: null, dateProp: null, hidden: [], filters: [], sorts: [] } as never] };
    mountDatabase(database, [{ id: 'a' }, { id: 'b' }]);
    const target = document.createElement('div');
    const stop = renderCard(target, {
      kind: 'stats', items: [
        { label: 'Size', value: '33.7 MiB', delta: -1.5, good: 'down', note: 'Since May' },
        { label: 'Errors', value: 4, delta: 2, good: 'down' },
        { label: 'Plain', value: 1, delta: 2 },
        { label: 'Rows', from: { database: 'db', view: 'v', calc: 'countAll' } },
        { label: 'Gone', from: { database: 'db', view: 'missing', calc: 'countAll' } },
      ],
    }, false);
    const tiles = [...target.querySelectorAll('.rich-metric')];
    expect(tiles.map(tile => tile.querySelector('.rich-number')?.textContent)).toEqual(['33.7 MiB', '4', '1', '2', '—']);
    expect(tiles.map(tile => tile.querySelector<HTMLElement>('.rich-delta')?.dataset.tone)).toEqual(['good', 'bad', 'none', undefined, undefined]);
    expect(tiles[0]!.querySelector('.rich-note')?.textContent).toBe('Since May');
    mountDatabase(database, [{ id: 'a' }, { id: 'b' }, { id: 'c' }]);
    expect(target.querySelectorAll('.rich-number')[3]?.textContent).toBe('3');
    stop();
    mountDatabase(database, [{ id: 'a' }]);
    expect(target.querySelectorAll('.rich-number')[3]?.textContent).toBe('3');
  });

  it('draws timeline months, ranges and states, opens a link on click and reads rows from a view', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 17, 12));
    const open = vi.fn();
    const database: DatabaseDef = {
      properties: [{ id: 'd', name: 'Due', type: 'date', options: [] }],
      views: [{ id: 'v', type: 'table', name: 'All', groupBy: null, dateProp: null, hidden: [], filters: [{ id: 'f', prop: 'd', op: 'notEmpty', value: null }], sorts: [{ prop: 'd', dir: 'desc' }] } as never],
    };
    mountDatabase(database, [
      { id: 'a', title: 'Alpha', properties: { d: '2026-12-01' } }, { id: 'b', title: 'Beta', properties: { d: '2026-12-20' } },
    ], [{ id: 'g', path: 'Garden.md', title: 'Garden', icon: null, parent: null, kind: 'page' }]);
    setHost({ openPage: open } as unknown as EditorHost);
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'timeline', items: [
        { date: '2026-11', label: 'Month', state: 'done' }, { date: '2026-12-10..2026-12-24', label: 'Range' },
        { date: '2026-12-30', label: 'Launch', state: 'at risk', link: '[[Garden|The garden]]' },
      ],
    }, true);
    expect([...target.querySelectorAll('.rich-event')].map(row => [row.querySelector('time')?.textContent, (row as HTMLElement).dataset.state ?? null])).toEqual([
      ['2026-11 · 완료', 'done'], ['2026-12-10..2026-12-24 · 진행 중', null], ['2026-12-30 · 주의 필요', 'at risk'],
    ]);
    expect(target.querySelector('time')?.dateTime).toBe('2026-11-01');
    const link = target.querySelector<HTMLElement>('[role="link"]')!;
    expect(link.textContent).toBe('The garden');
    link.click();
    expect(open).toHaveBeenCalledWith('g', null, null);
    const bound = document.createElement('div');
    renderCard(bound, { kind: 'timeline', from: { database: 'db', view: 'v', date: 'd', label: TITLE_PROP } }, false);
    expect([...bound.querySelectorAll('.rich-event')].map(row => row.textContent)).toEqual([
      '2026-12-20 · plannedBeta', '2026-12-01 · pastAlpha',
    ]);
    bound.querySelector<HTMLElement>('[role="link"]')!.click();
    expect(open).toHaveBeenLastCalledWith('b', null, null);
  });

  it('puts options side by side with the pick marked, shared facts as rows and the rest in the option', () => {
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'compare', title: 'Library', pick: 'B', why: 'Fewer parts',
      options: [
        { name: 'A', summary: '<img src=x>', pros: ['Fast'], facts: { Size: 3, Licence: 'MIT' } },
        { name: 'B', cons: ['Large'], facts: { Size: '5 KiB', Origin: 'Local' } },
        { name: 'C' },
      ],
    }, false);
    const options = [...target.querySelectorAll<HTMLElement>('.rich-option')];
    expect(options.map(option => option.dataset.pick ?? null)).toEqual([null, 'true', null]);
    expect(options[1]!.querySelector('.rich-badge')?.textContent).toBe('Pick');
    expect(target.querySelector('.rich-options')?.getAttribute('data-count')).toBe('3');
    expect(target.querySelector('img')).toBeNull();
    expect([...target.querySelectorAll('.rich-facts tbody tr')].map(row => [...row.children].map(cell => cell.textContent))).toEqual([['Size', '3', '5 KiB', '—']]);
    expect(options[0]!.querySelector('.rich-fields')?.textContent).toBe('LicenceMIT');
    expect(options[1]!.querySelector('.rich-points')?.textContent).toBe('Large');
    expect(target.querySelector('.rich-why')?.textContent).toBe('WhyFewer parts');
  });

  it('draws a status with owner, due and updated dates, requests as chips and a read-only body', () => {
    const body = document.createElement('div');
    body.innerHTML = '<p>Free text.</p>';
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'status', title: 'Launch', state: 'paused', owner: 'Kim', due: '2026-12-24', updated: '2026-12-17',
      fields: [{ label: 'Next step', value: 'Sign-off' }], needs: ['Approve the budget'],
    }, true, body);
    expect(target.querySelector<HTMLElement>('.rich-badge')?.dataset.state).toBe('paused');
    expect(target.querySelector('.rich-meta')?.textContent).toBe('일시 중지담당 Kim기한 2026-12-24갱신 2026-12-17');
    expect(target.querySelector('.rich-needs')?.textContent).toBe('확인이 필요합니다Approve the budget');
    expect(target.querySelector('.rich-body')?.textContent).toBe('Free text.');
    renderCard(target, { kind: 'status', title: 'Plain', state: 'done', fields: [] }, false);
    expect(target.querySelector('.rich-meta')?.textContent).toBe('Done');
    expect(target.querySelector('.rich-needs, .rich-body, .rich-fields')).toBeNull();
  });

  it('shows when and how sure a source was read, and no quote block without a quote', () => {
    const target = document.createElement('div');
    renderCard(target, {
      kind: 'source', title: 'Guide', sourceKind: 'article', url: 'https://example.org/a', read: '2026-12-17', confidence: 'high',
    }, true);
    expect(target.querySelector('.rich-quote')).toBeNull();
    expect(target.querySelector('.rich-meta')?.textContent).toBe('articleexample.org읽은 날 2026-12-17신뢰도 높음');
    expect(target.querySelector<HTMLElement>('.rich-badge')?.dataset.confidence).toBe('high');
  });

  it('keeps incomplete run records descriptive rather than treating them as live work', () => {
    const target = document.createElement('div');
    for (const times of [{ start: '2026-06-02T09:00:00Z' }, { finish: '2026-06-02T09:00:00Z' }]) {
      renderCard(target, { kind: 'agent-run', agent: 'writer', result: 'Still checking', ...times }, false);
      expect(target.textContent).toContain('Recorded run');
      expect(target.textContent).toContain('Still checking');
      expect(target.textContent).toContain(times.start ? 'Started' : 'Finished');
      expect(target.querySelector('button, progress, [role="status"]')).toBeNull();
    }
  });

  it('draws an agent run without times and opens each changed page', () => {
    const open = vi.fn();
    setHost({ openPage: open } as unknown as EditorHost);
    applyMirror([{ id: 'g', path: 'Garden.md', title: 'Garden', icon: null, parent: null, kind: 'page' }]);
    const target = document.createElement('div');
    renderCard(target, { kind: 'agent-run', agent: 'editor', result: 'ok', changes: ['[[Garden]]', '[[Missing]]'] }, false);
    expect(target.querySelector('time, button.rich-action:not([role])')).toBeNull();
    expect([...target.querySelectorAll('.rich-change')].map(item => item.textContent)).toEqual(['Garden', 'Missing']);
    target.querySelector<HTMLElement>('[role="link"]')!.click();
    expect(open).toHaveBeenCalledWith('g', null, null);
  });
});
