import { useState } from 'react';
import { t } from '../i18n';
import { DatePopover } from './DatePopover';

// The control of a date, in a table cell, among the properties of a page and in a filter rule: a button with the date as
// text that opens the calendar. The caller says what the property holds and what to store; picking the day it already holds stores
// nothing, as the field this replaces fired no change for it. A press focuses the button first, which WebKit does not do
// for a button, so that Escape and a pick give focus back to it as they do after a key opened the calendar.
export function DateField({ label, day, display, editable, onPick, onClear, className = 'prop-date-text prop-date-picker', placeholder }: {
  label: string;
  // the day the property holds (the start of a range), or the empty text
  day: string;
  // the property's value as the person reads it; empty when there is none
  display: string;
  editable: boolean;
  onPick: (day: string) => void;
  onClear: () => void;
  // the look of the button; a cell's by default
  className?: string;
  // what the button says while there is no date; "Empty" by default
  placeholder?: string;
}) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  return <>
    <button className={className} type="button" aria-label={label} aria-haspopup="dialog" aria-expanded={anchor !== null} disabled={!editable} onClick={(event) => { event.currentTarget.focus(); setAnchor(event.currentTarget); }}>
      {display || <span className="prop-empty">{placeholder ?? t('database.empty')}</span>}
    </button>
    {anchor && editable && <DatePopover
      anchor={anchor} label={label} value={day}
      onPick={(next) => { if (next !== day) onPick(next); }}
      onClear={display ? onClear : undefined}
      onClose={() => setAnchor(null)} />}
  </>;
}
