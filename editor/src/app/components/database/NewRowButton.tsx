import { ChevronDown, FilePlus2, FileText, Plus, Star } from 'lucide-react';
import { useState } from 'react';
import { templatesOf, templateTitle } from '../../../core/database';
import type { PageId } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { Menu, type MenuEntry } from '../Menu';
import { createDefaultRow, createRow, createRowFromTemplate, createTemplate, setDefaultTemplate } from './actions';

export function NewRowButton({ dbId, onCreated }: { dbId: PageId; onCreated: (id: PageId) => void }) {
  const state = useWorkspace();
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const created = (id: PageId | null) => { if (id !== null) onCreated(id); };
  const optionsLabel = t('database.newOptions');
  const entries: MenuEntry[] = [];
  if (anchor) {
    const templates = templatesOf(state, dbId);
    const selected = state.pages[dbId]?.database?.defaultTemplate;
    const label = (title: string) => templateTitle({ title }) ?? t('database.untitledTemplate');
    if (templates.length) entries.push({ heading: t('database.templates') }, ...templates.map(({ id, title }) => ({
      label: label(title), icon: FileText, checked: id === selected,
      onSelect: () => created(createRowFromTemplate(dbId, id)),
    })));
    entries.push({ label: t('database.emptyPage'), icon: Plus, onSelect: () => created(createRow(dbId)) });
    if (templates.length) entries.push({ separator: true });
    entries.push({ label: t('database.newTemplate'), icon: FilePlus2, onSelect: () => {
      const id = createTemplate(dbId);
      if (id !== null) openPage(id);
    } });
    if (templates.length) entries.push({ label: t('database.setAsDefault'), icon: Star, submenu: [
      ...templates.map(({ id, title }) => ({ label: label(title), checked: id === selected, onSelect: () => setDefaultTemplate(dbId, id) })),
      { label: t('database.noDefault'), checked: !selected, onSelect: () => setDefaultTemplate(dbId, null) },
    ] });
  }
  return <span className="db-new-split">
    <button className="db-new-row" type="button" onClick={() => created(createDefaultRow(dbId))}><Plus size={14} /> {t('database.new')}</button>
    <button className="db-new-caret" type="button" aria-label={optionsLabel} aria-haspopup="menu" onClick={(e) => setAnchor(e.currentTarget)}><ChevronDown size={14} /></button>
    {anchor && <Menu anchor={anchor} label={optionsLabel} entries={entries} onClose={() => setAnchor(null)} />}
  </span>;
}
