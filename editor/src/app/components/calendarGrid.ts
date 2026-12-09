// The month a calendar draws, shared by the calendar view of a database and the date popover: six weeks that start on
// Monday and hold the whole month, with the days of the weeks before and after it that fill the first and last row.
export interface MonthGrid {
  year: number;
  index: number;
  title: string;
  weekdays: string[];
  days: Date[];
}

// `month` is any day of the month to draw
export function monthGrid(month: Date, locale: string): MonthGrid {
  const year = month.getFullYear();
  const index = month.getMonth();
  const first = 1 - (new Date(year, index, 1).getDay() + 6) % 7;
  const weekday = new Intl.DateTimeFormat(locale, { weekday: 'short' });
  return {
    year,
    index,
    title: month.toLocaleDateString(locale, { month: 'long', year: 'numeric' }),
    weekdays: Array.from({ length: 7 }, (_, i) => weekday.format(new Date(year, index, first + i))),
    days: Array.from({ length: 42 }, (_, i) => new Date(year, index, first + i)),
  };
}
