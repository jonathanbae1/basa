import { Tabs } from '@base-ui/react/tabs';
import { Calendar, ChartColumn, ChartGantt, Columns3, GalleryVerticalEnd, LayoutList, Plus, Table2, type LucideIcon } from 'lucide-react';
import { useLayoutEffect, useRef, useState } from 'react';
import type { ViewDef, ViewType } from '../../../core/model';
import { t } from '../../i18n';
import { Menu } from '../Menu';

export const VIEW_ICONS: Record<ViewType, LucideIcon> = {
  table: Table2, board: Columns3, calendar: Calendar, list: LayoutList, gallery: GalleryVerticalEnd, chart: ChartColumn, timeline: ChartGantt,
};

export function fitTabs(widths: number[], active: number, available: number, more: number, add: number): number[] | null {
  const gutter = 2;
  if (available <= 0 || widths.reduce((n, width) => n + width + gutter, add) <= available) return null;
  let left = available - add - more - gutter * 2 - (widths[active] ?? 0);
  const kept: number[] = [];
  for (let i = 0; i < widths.length; i++) {
    if (i === active) { kept.push(i); continue; }
    const occupied = widths[i]! + gutter;
    if (occupied > left) break;
    kept.push(i);
    left -= occupied;
  }
  if (!kept.includes(active)) kept.push(active);
  return kept;
}

export function TabLabel({ view }: { view: ViewDef }) {
  const Icon = VIEW_ICONS[view.type];
  return <><Icon size={14} /> <span className="db-tab-label">{view.name}</span></>;
}

export interface ViewTabsProps {
  views: ViewDef[]; active: ViewDef; editable: boolean; onChoose(id: string): void;
  onSettings(view: ViewDef, anchor: HTMLElement): void; onAdd(anchor: HTMLElement): void;
}

// The strip is on Base UI's Tabs and is not lazy: the tabs are on screen when a database page first draws, and a swap from
// plain tabs to the strip would be seen, and would be late in a web view that is read as soon as the page is drawn.
// Base UI keeps the arrow keys between tabs, and a sliding indicator behind the chosen one.
export function ViewTabs({ views, active, editable, onChoose, onSettings, onAdd }: ViewTabsProps) {
  const strip = useRef<HTMLDivElement>(null);
  const ruler = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState<number[] | null>(null);
  const [more, setMore] = useState<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    const measure = () => {
      const elements = ruler.current!.children;
      const width = (node?: Element) => node?.getBoundingClientRect().width ?? 0;
      const next = fitTabs(views.map((_, i) => width(elements[i])), views.findIndex((item) => item.id === active.id),
        width(strip.current!), width(elements[views.length]), editable ? width(elements[views.length + 1]) : 0);
      setVisible((previous) => previous?.join(',') === next?.join(',') ? previous : next);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(strip.current!);
    return () => observer.disconnect();
  }, [views, active.id, editable]);
  const hidden = visible ? views.filter((_, index) => !visible.includes(index)) : [];
  const label = t('database.moreViews', { count: hidden.length });
  const classes = (view: ViewDef) => `db-tab${view.id === active.id ? ' is-active' : ''}`;
  // Base UI's Tabs: the arrow keys move between the tabs, and a sliding indicator follows the chosen one. The buttons that
  // are not tabs sit in the same strip, as before.
  return <Tabs.Root className="db-tabs-root" value={active.id} onValueChange={(id) => onChoose(String(id))}>
    <Tabs.List ref={strip} className="db-tabs" aria-label={t('database.views')}>
    <Tabs.Indicator className="db-tab-indicator" />
    {views.map((view, index) => (!visible || visible.includes(index)) && <Tabs.Tab key={view.id} value={view.id} className={classes(view)}
      onDoubleClick={editable ? (e) => onSettings(view, e.currentTarget) : undefined}
      onContextMenu={editable ? (e) => { e.preventDefault(); onSettings(view, e.currentTarget); } : undefined}
    ><TabLabel view={view} /></Tabs.Tab>)}
    {hidden.length > 0 && <button className="db-tab" type="button" aria-haspopup="menu" aria-expanded={more !== null} onClick={(e) => setMore(more ? null : e.currentTarget)}>{label}</button>}
    {editable && <button className="icon-button small" type="button" aria-label={t('database.addAView')} onClick={(e) => onAdd(e.currentTarget)}><Plus size={14} /></button>}
    <div ref={ruler} className="db-tabs-ruler" aria-hidden="true">
      {views.map((view) => <span className={classes(view)} key={view.id}><TabLabel view={view} /></span>)}
      <span className="db-tab">{t('database.moreViews', { count: views.length })}</span>
      {editable && <span className="icon-button small"><Plus size={14} /></span>}
    </div>
    {more && hidden.length > 0 && <Menu anchor={more} label={label} onClose={() => setMore(null)} entries={hidden.map((view) => ({
      label: view.name, icon: VIEW_ICONS[view.type], onSelect: () => onChoose(view.id),
    }))} />}
    </Tabs.List>
  </Tabs.Root>;
}
