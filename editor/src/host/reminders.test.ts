import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { getHost, setHost } from './EditorHost';
import type { EditorHost } from './EditorHost';
import type { Preferences, Reminder } from './preferences';
import { addReminder, remindersFor, removeReminders } from './reminders';

const original = getHost();
const setPreferences = vi.fn();
let reminders: Reminder[];
const zone = process.env.TZ;

beforeEach(() => {
  process.env.TZ = 'Asia/Seoul';
  reminders = [];
  setPreferences.mockReset();
  setHost({ getPreferences: () => ({ reminders }) as unknown as Preferences, setPreferences } as unknown as EditorHost);
});

afterEach(() => {
  setHost(original);
  if (zone === undefined) delete process.env.TZ;
  else process.env.TZ = zone;
});

const written = (): Reminder[] => (setPreferences.mock.calls.at(-1)![0] as { reminders: Reminder[] }).reminders;

describe('addReminder', () => {
  it.each([
    ['2026-03-05', 9, 0, 1772668800000],
    ['2026-03-05', 14, 30, 1772688600000],
    ['2026-12-31', 23, 59, 1798729140000],
    // an hour past the end of the day rolls into the next, as Date does
    ['2026-03-05', 25, 0, 1772726400000],
    ['2026-03-05', -1, 0, 1772632800000],
    ['2026-03-05', 9.5, 0, 1772668800000],
    // the core accepts a day that does not exist, and Date moves it on
    ['2026-02-30', 9, 0, 1772409600000],
  ])('puts the reminder of %s at %s:%s local time on instant %s', (date, hour, minute, at) => {
    addReminder('p1', date, hour, minute);
    expect(setPreferences).toHaveBeenCalledTimes(1);
    const [added] = written();
    expect(Object.keys(added!)).toEqual(['id', 'pageId', 'date', 'at']);
    expect(added).toMatchObject({ pageId: 'p1', date, at });
    expect(added!.id).toMatch(/^[A-Za-z0-9_-]{16}$/);
    expect(Object.keys(setPreferences.mock.calls[0]![0] as object)).toEqual(['reminders']);
  });

  it('adds nothing for a day the core cannot read', () => {
    addReminder('p1', 'bogus', 9);
    addReminder('p1', '', 9);
    expect(setPreferences).not.toHaveBeenCalled();
  });

  it('replaces the reminder the page has for that day and keeps the others', () => {
    reminders = [
      { id: 'x', pageId: 'p1', date: '2026-03-05', at: 1 },
      { id: 'y', pageId: 'p2', date: '2026-03-05', at: 2 },
      { id: 'z', pageId: 'p1', date: '2026-03-06', at: 3 },
    ];
    addReminder('p1', '2026-03-05', 8, 15);
    expect(written().map((item) => [item.id === 'x', item.pageId, item.date])).toEqual([
      [false, 'p2', '2026-03-05'],
      [false, 'p1', '2026-03-06'],
      [false, 'p1', '2026-03-05'],
    ]);
    expect(written().map((item) => item.id).slice(0, 2)).toEqual(['y', 'z']);
  });
});

describe('remindersFor and removeReminders', () => {
  beforeEach(() => {
    reminders = [
      { id: 'a', pageId: 'p1', date: '2026-03-05', at: 1 },
      { id: 'b', pageId: 'p2', date: '2026-03-05', at: 2 },
      { id: 'c', pageId: 'p1', date: '2026-03-05', at: 3 },
    ];
  });

  it('reads the reminders of a page on a day in stored order, as a new array', () => {
    const found = remindersFor('p1', '2026-03-05');
    expect(found.map((item) => item.id)).toEqual(['a', 'c']);
    expect(found).not.toBe(reminders);
    expect(remindersFor('p1', '2026-03-07')).toEqual([]);
  });

  it('writes the list without them, and writes also when none matched', () => {
    removeReminders('p1', '2026-03-05');
    expect(written().map((item) => item.id)).toEqual(['b']);
    removeReminders('p9', '2026-03-05');
    expect(setPreferences).toHaveBeenCalledTimes(2);
    expect(written()).toHaveLength(3);
  });

  it('needs the list the host always sends', () => {
    setHost({ getPreferences: () => ({}) as Preferences } as unknown as EditorHost);
    expect(() => remindersFor('p1', '2026-03-05')).toThrow(TypeError);
  });
});
