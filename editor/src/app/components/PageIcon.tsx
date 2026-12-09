import { BookOpen, CalendarDays, FileText, LayoutDashboard, LayoutTemplate, Lock, Table2 } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import type { PageMeta } from '../../core/model';
import { Emoji } from './Emoji';
import { ownIcon } from './ownIcon';

const KIND_ICONS: Record<PageMeta['kind'], LucideIcon> = {
  page: FileText,
  journal: BookOpen,
  database: Table2,
  canvas: LayoutDashboard,
  templates: LayoutTemplate,
};

// The small icon of a page in lists and menus: a lock for an encrypted page, else the emoji the page chose (`ownIcon`), else an icon
// for its kind. A page of a day is marked as one, and a plain page of a day shows a calendar.
export function PageIcon({ page }: { page: PageMeta }) {
  if (page.encrypted) return <Lock size={15} strokeWidth={1.75} className="icon-kind-locked" />;
  const icon = ownIcon(page.icon);
  if (icon) return <Emoji emoji={icon} />;
  const Icon = page.dailyDate && page.kind === 'page' ? CalendarDays : KIND_ICONS[page.kind];
  return <Icon size={15} strokeWidth={1.75} className={page.dailyDate ? 'icon-kind-daily' : `icon-kind-${page.kind}`} />;
}
