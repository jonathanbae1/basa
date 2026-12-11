import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { dateKey, parseDateKey } from '../../core/daily';
import { getPreferences } from '../../host/preferences';
import { DateCalendar, addDays, weekStart } from '../components/DateCalendar';
import PopoverPanel from '../components/PopoverPanel';
import { t } from '../i18n';
import type { DuePickerProps } from './DuePicker';
import { lineText, selectedMarker, taskLine, writeDue } from './dueMarker';
import type { DueValue } from './dueMarker';
import { momentOn, notPast, timeLabel } from './reminderTime';

const HOURS = [9, 13, 18];
const clock = (hour: number, minute = 0) => `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`;

// the time of a day, or null when it is a time that has gone by (a reminder kept across a change of day only while it can
// still fire)
function futureTime(day: string, time: string | null): string | null {
  const date = parseDateKey(day);
  if (!date || !time) return null;
  const [hour, minute] = time.split(':').map(Number);
  return momentOn(date, hour!, minute).getTime() > Date.now() ? time : null;
}

export default function DuePickerPanel({ editor, pos, anchor, onClose }: DuePickerProps) {
  // the position follows the page, so that a longer or shorter line does not lose the to-do
  const at = useRef(pos);
  const doc = useSyncExternalStore(
    (notify) => {
      const changed = ({ transaction }: { transaction: { mapping: { map: (pos: number, assoc?: number) => number } } }) => {
        at.current = transaction.mapping.map(at.current, -1);
        notify();
      };
      editor.on('transaction', changed);
      return () => { editor.off('transaction', changed); };
    },
    () => editor.state.doc,
  );
  const line = taskLine(doc, at.current);
  const marker = line ? selectedMarker(lineText(line.paragraph)) : null;
  const [other, setOther] = useState(false);
  const gone = !line;
  useEffect(() => { if (gone) onClose(); }, [gone, onClose]);
  if (!line) return null;

  const now = new Date();
  const today = dateKey(now);
  const write = (value: DueValue | null) => writeDue(editor, at.current, value);
  const due = marker?.due ?? null;
  const day = due ? parseDateKey(due) : null;
  const pickDay = (key: string) => { write({ due: key, remindAt: futureTime(key, marker?.remindAt ?? null) }); };
  const setTime = (time: string | null): boolean => {
    if (!due) return false;
    if (time) {
      const [hour, minute] = time.split(':').map(Number);
      if (!notPast(momentOn(day!, hour!, minute))) return false;
    }
    write({ due, remindAt: time });
    return true;
  };
  const { locale, notificationsAllowed } = getPreferences();
  const shortcuts: Array<[string, string]> = [
    [t('daily.today'), today],
    [t('daily.tomorrow'), dateKey(addDays(now, 1))],
    [t('due.nextWeek'), dateKey(addDays(weekStart(now), 7))],
  ];
  // a reminder is offered for today and the days after it, never for a day that has gone by
  const remind = !!day && due! >= today;
  return (
    <PopoverPanel label={t('due.picker')} anchor={anchor} placement="bottom-start" className="date-popover due-popover" onClose={onClose}>
      <div className="due-shortcuts">
        {shortcuts.map(([label, key]) => (
          <button key={key} type="button" className="button small" aria-pressed={due === key} onClick={() => pickDay(key)}>{label}</button>
        ))}
      </div>
      <DateCalendar value={due ?? ''} onPick={pickDay} />
      {remind && (
        <div className="due-remind">
          <h4 className="due-heading">{t('due.remindAt')}</h4>
          {notificationsAllowed === false && <p className="due-note">{t('reminders.notificationsOff')}</p>}
          <div className="due-times">
            {HOURS.map((hour) => {
              const time = clock(hour);
              const chosen = marker?.remindAt === time;
              return (
                <button key={hour} type="button" className="button small" aria-pressed={chosen}
                  onClick={() => setTime(chosen ? null : time)}>
                  {timeLabel(momentOn(day!, hour), locale)}
                </button>
              );
            })}
            <button type="button" className="button small" aria-expanded={other} onClick={() => setOther(!other)}>{t('due.otherTime')}</button>
          </div>
          {other && (
            <form className="due-other" onSubmit={(event) => {
              event.preventDefault();
              if (setTime(new FormData(event.currentTarget).get('time') as string)) setOther(false);
            }}>
              <input type="time" name="time" className="text-input" aria-label={t('due.remindAt')} defaultValue={marker?.remindAt ?? '09:00'} required />
              <button type="submit" className="button small">{t('due.setTime')}</button>
            </form>
          )}
        </div>
      )}
      <div className="popover-actions date-actions">
        <button type="button" className="button small" disabled={!marker} onClick={() => { write(null); onClose(); }}>{t('database.clear')}</button>
      </div>
    </PopoverPanel>
  );
}
