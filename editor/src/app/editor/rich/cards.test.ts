// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getHost } from '../../../host/EditorHost';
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
});
