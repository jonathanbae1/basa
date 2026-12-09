import { ArrowLeft } from 'lucide-react';
import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { DatabaseDef, PageId, PageMeta, ViewDef, WorkspaceState } from '../../../core/model';
import { foldText } from '../../../core/search';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { PageIcon } from '../PageIcon';
import { Popover } from '../Popover';
import { VIEW_ICONS } from './ViewTabs';

export function databasesMatching(state: WorkspaceState, query: string, limit = 30): PageMeta[] {
  const key = foldText(query.trim());
  const matches: { page: PageMeta; prefix: boolean }[] = [];
  for (const page of Object.values(state.pages)) {
    if (!page.database || page.trashedAt != null || page.archivedAt != null) continue;
    const title = foldText(page.title);
    if (title.includes(key)) matches.push({ page, prefix: title.startsWith(key) });
  }
  matches.sort((a, b) => Number(b.prefix) - Number(a.prefix) || a.page.title.localeCompare(b.page.title));
  return matches.slice(0, limit).map(({ page }) => page);
}

export function viewRefFor(database: DatabaseDef, view: ViewDef): string {
  const folded = view.name.trim().toLowerCase();
  return folded && !/[|\]#]/.test(view.name) && !database.views.some((other) => other.id !== view.id &&
    (other.id === view.name || other.name.trim().toLowerCase() === folded)) ? view.name : view.id;
}

type Pick = (id: PageId, label: string, view: string | null) => void;

function Picker({ anchor, pick, close, container }: { anchor: DOMRect; pick: Pick; close: () => void; container: HTMLElement }) {
  const state = useWorkspace();
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<PageId | null>(null);
  const page = selected && state.pages[selected];
  const database = page ? page.database : null;
  const search = t('database.searchDatabases');
  const matches = database ? [] : databasesMatching(state, query);
  const choose = (candidate: PageMeta) => {
    if ((candidate.database?.views.length ?? 0) > 1) setSelected(candidate.id);
    else pick(candidate.id, candidate.title, null);
  };
  return <Popover anchor={anchor} container={container} onClose={close} label={t('slash.items.linkedView.title')} className="db-panel relation-picker">
    {page && database ? <>
      <button className="link-button" type="button" onClick={() => setSelected(null)}><ArrowLeft size={14} /> {t('database.chooseViewOf', { title: page.title })}</button>
      <ul className="relation-list">
        <li><button className="relation-option" type="button" onClick={() => pick(page.id, page.title, null)}><PageIcon page={page} /><span>{t('database.allViews')}</span></button></li>
        {database.views.map((view) => {
          const Icon = VIEW_ICONS[view.type];
          return <li key={view.id}><button className="relation-option" type="button" onClick={() => pick(page.id, page.title, viewRefFor(database, view))}><Icon size={16} /><span>{view.name}</span></button></li>;
        })}
      </ul>
    </> : <>
      <input className="text-input small" data-autofocus="true" aria-label={search} placeholder={search} value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => {
        if (e.key === 'Enter' && matches[0]) { e.preventDefault(); choose(matches[0]); }
      }} />
      {matches.length ? <ul className="relation-list">{matches.map((item) => <li key={item.id}>
        <button className="relation-option" type="button" onClick={() => choose(item)}><PageIcon page={item} /><span>{item.title}</span></button>
      </li>)}</ul> : <p className="muted small">{t('database.noDatabasesMatch')}</p>}
    </>}
  </Popover>;
}

export function openLinkedViewPicker(anchor: DOMRect, onPick: Pick): () => void {
  const node = document.createElement('div');
  document.body.append(node);
  const root = createRoot(node);
  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    root.unmount();
    node.remove();
  };
  root.render(<Picker anchor={anchor} container={node} close={close} pick={(...args) => {
    if (closed) return;
    close();
    onPick(...args);
  }} />);
  return close;
}
