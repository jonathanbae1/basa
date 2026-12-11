import { toast } from '../../host/ui';
import { t } from '../i18n';

// a day at a time of day, in local time
export function momentOn(day: Date, hour: number, minute = 0): Date {
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), hour, minute);
}

export function timeLabel(time: Date, locale: string): string {
  return time.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
}

// false, with the refusal shown, when the time has already passed: no reminder is set for it
export function notPast(time: Date): boolean {
  if (time.getTime() > Date.now()) return true;
  toast(t('reminders.inThePast'), { tone: 'error' });
  return false;
}
