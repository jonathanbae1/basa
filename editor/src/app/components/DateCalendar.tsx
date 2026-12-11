import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import { dateKey, parseDateKey } from '../../core/daily';
import { dateLocale, t } from '../i18n';
import { monthGrid } from './calendarGrid';

export const addDays = (day: Date, count: number) => new Date(day.getFullYear(), day.getMonth(), day.getDate() + count);

// the same day of another month, or its last day where that month is shorter
function addMonths(day: Date, count: number): Date {
  const last = new Date(day.getFullYear(), day.getMonth() + count + 1, 0).getDate();
  return new Date(day.getFullYear(), day.getMonth() + count, Math.min(day.getDate(), last));
}

// the Monday of the week of a day, where the calendar's weeks begin
export const weekStart = (day: Date) => addDays(day, -((day.getDay() + 6) % 7));

// where each key moves the day that has focus; Enter is no move
function moved(day: Date, event: KeyboardEvent): Date | null {
  switch (event.key) {
    case 'ArrowLeft': return addDays(day, -1);
    case 'ArrowRight': return addDays(day, 1);
    case 'ArrowUp': return addDays(day, -7);
    case 'ArrowDown': return addDays(day, 7);
    case 'Home': return weekStart(day);
    case 'End': return addDays(weekStart(day), 6);
    case 'PageUp': return addMonths(day, event.shiftKey ? -12 : -1);
    case 'PageDown': return addMonths(day, event.shiftKey ? 12 : 1);
    default: return null;
  }
}

// The month calendar of the date popovers: a header with the month and its two buttons, then the days as a grid. A click or
// Enter on a day picks it; the arrow, Home, End and Page keys move the day that has focus. What picking does, including
// whether the popover closes, is the caller's.
export function DateCalendar({ value, onPick }: {
  // the day the calendar shows as chosen, as YYYY-MM-DD; anything else, the empty text included, means none is chosen
  value: string;
  onPick: (day: string) => void;
}) {
  const locale = dateLocale();
  const today = dateKey(new Date());
  const chosen = parseDateKey(value) ? value : null;
  // the day the keys act on: the chosen one, else today; its month is the month drawn
  const [focus, setFocus] = useState(() => parseDateKey(chosen ?? today)!);
  const grid = useRef<HTMLDivElement>(null);
  // set by a key that moves the day, so that focus follows it once the day is drawn (a month button keeps its own focus)
  const follow = useRef(false);
  useEffect(() => {
    if (!follow.current) return;
    follow.current = false;
    grid.current?.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
  }, [focus]);

  // a day picked from elsewhere (the shortcuts above the calendar) brings its month into view
  useEffect(() => { if (chosen) setFocus(parseDateKey(chosen)!); }, [chosen]);

  const month = monthGrid(focus, locale);
  const focusKey = dateKey(focus);
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      onPick(focusKey);
      return;
    }
    const next = moved(focus, event);
    if (!next) return;
    event.preventDefault();
    follow.current = true;
    setFocus(next);
  };
  const full: Intl.DateTimeFormatOptions = { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' };
  return (
    <>
      <header className="date-head">
        <h3 className="date-title" aria-live="polite">{month.title}</h3>
        <button className="icon-button small" type="button" aria-label={t('database.previousMonth')} onClick={() => setFocus(addMonths(focus, -1))}><ChevronLeft size={14} /></button>
        <button className="icon-button small" type="button" aria-label={t('database.nextMonth')} onClick={() => setFocus(addMonths(focus, 1))}><ChevronRight size={14} /></button>
      </header>
      <div ref={grid} className="date-grid" role="grid" aria-label={month.title} onKeyDown={onKeyDown}>
        <div className="date-week" role="row">
          {month.weekdays.map((name, i) => <div key={i} className="date-weekday" role="columnheader">{name}</div>)}
        </div>
        {Array.from({ length: 6 }, (_, week) => (
          <div key={week} className="date-week" role="row">
            {month.days.slice(week * 7, week * 7 + 7).map((day) => {
              const key = dateKey(day);
              const roving = key === focusKey;
              return (
                <div key={key} role="gridcell" aria-selected={key === chosen}>
                  <button
                    type="button"
                    className={`date-day${day.getMonth() !== month.index ? ' is-outside' : ''}${key === today ? ' is-today' : ''}${key === chosen ? ' is-chosen' : ''}`}
                    data-day={key}
                    data-autofocus={roving ? '' : undefined}
                    tabIndex={roving ? 0 : -1}
                    aria-label={day.toLocaleDateString(locale, full)}
                    aria-current={key === today ? 'date' : undefined}
                    onClick={() => onPick(key)}
                  >
                    {day.getDate()}
                  </button>
                </div>
              );
            })}
          </div>
        ))}
      </div>
    </>
  );
}
