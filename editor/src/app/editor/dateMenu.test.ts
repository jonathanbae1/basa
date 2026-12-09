// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest';
import { setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import type { MenuEntry } from '../components/Menu';
import { dateMenuEntries } from './PageEditor';

const NOTIFICATIONS = 'x-apple.systempreferences:com.apple.Notifications-Settings.extension';

function mount(preferences: Record<string, unknown>) {
  const openExternal = vi.fn();
  setHost({ getPreferences: () => ({ locale: 'en', reminders: [], ...preferences }), openExternal, toast: vi.fn() } as unknown as EditorHost);
  return openExternal;
}

// a day a few days ahead, so every time of day is still to come
const day = () => new Date(Date.now() + 3 * 24 * 60 * 60 * 1000);

const texts = (entries: MenuEntry[]) =>
  entries.map((entry) => ('heading' in entry ? entry.heading : 'label' in entry ? entry.label : ''));

describe('the reminder menu of a date', () => {
  it('says notifications are off and links to System Settings when the shell reports them off', () => {
    const openExternal = mount({ notificationsAllowed: false });
    const entries = dateMenuEntries('p1', day(), () => {});
    expect(texts(entries)).toContain('Notifications are off, so reminders will not appear.');
    const link = entries.find((entry) => 'label' in entry && entry.label === 'Open System Settings');
    expect(link).toBeTruthy();
    if (link && 'onSelect' in link) link.onSelect();
    expect(openExternal).toHaveBeenCalledWith(NOTIFICATIONS);
  });

  it('says nothing about notifications while they are allowed or the shell has not said', () => {
    for (const preferences of [{ notificationsAllowed: true }, {}]) {
      mount(preferences);
      const labels = texts(dateMenuEntries('p1', day(), () => {}));
      expect(labels.join('|')).not.toContain('Notifications are off');
      expect(labels).not.toContain('Open System Settings');
      // the menu is otherwise whole: the reminder times are still offered
      expect(labels).toContain('Remind me');
    }
  });

  it('offers just the daily note on a past date', () => {
    mount({ notificationsAllowed: false });
    expect(texts(dateMenuEntries('p1', new Date(2000, 0, 1), () => {}))).toEqual(['Open this day’s note']);
  });
});
