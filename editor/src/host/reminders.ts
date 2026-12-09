import type { Reminder } from './preferences';
import { getPreferences, setPreferences } from './preferences';
import { parseDateKey } from '../core/daily';
import { newId } from './files';

const sameDay = (reminder: Reminder, pageId: string, date: string): boolean =>
  reminder.pageId === pageId && reminder.date === date;

export function remindersFor(pageId: string, date: string): Reminder[] {
  return getPreferences().reminders.filter((reminder) => sameDay(reminder, pageId, date));
}

// one reminder per page and day: it fires at `hour`:`minute` local time on the day `date` (YYYY-MM-DD) names, and
// replaces the one the page had for that day. A date the core cannot read adds nothing.
export function addReminder(pageId: string, date: string, hour: number, minute = 0): void {
  const midnight = parseDateKey(date);
  if (midnight === null) return;
  const at = new Date(midnight.getFullYear(), midnight.getMonth(), midnight.getDate(), hour, minute).getTime();
  const others = getPreferences().reminders.filter((reminder) => !sameDay(reminder, pageId, date));
  setPreferences({ reminders: [...others, { id: newId(), pageId, date, at }] });
}

export function removeReminders(pageId: string, date: string): void {
  setPreferences({ reminders: getPreferences().reminders.filter((reminder) => !sameDay(reminder, pageId, date)) });
}
