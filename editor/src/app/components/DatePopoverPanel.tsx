import { dateKey } from '../../core/daily';
import { t } from '../i18n';
import { DateCalendar } from './DateCalendar';
import type { DatePopoverProps } from './DatePopover';
import PopoverPanel from './PopoverPanel';

export default function DatePopoverPanel({ label, anchor, value, onPick, onClear, onClose }: DatePopoverProps) {
  const today = dateKey(new Date());
  const pick = (day: string) => { onPick(day); onClose(); };
  return (
    <PopoverPanel label={t('database.chooseAria', { name: label })} anchor={anchor} placement="bottom-start" className="date-popover" onClose={onClose}>
      <DateCalendar value={value} onPick={pick} />
      <div className="popover-actions date-actions">
        <button className="button small" type="button" onClick={() => pick(today)}>{t('sidebar.today')}</button>
        {onClear && <button className="button small" type="button" onClick={() => { onClear(); onClose(); }}>{t('database.clear')}</button>}
      </div>
    </PopoverPanel>
  );
}
