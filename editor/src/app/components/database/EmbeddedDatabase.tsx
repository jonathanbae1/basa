import { Maximize2 } from 'lucide-react';
import { displayTitle } from '../../../core/model';
import type { PageId } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { viewName } from '../../i18n/labels';
import { PageIcon } from '../PageIcon';
import { DatabaseView, findViewByRef } from './DatabaseView';

export function EmbeddedDatabase({ pageId, editable, view }: { pageId: PageId; editable: boolean; view?: string | null }) {
  const page = useWorkspace().pages[pageId];
  if (!page) return null;
  const { database } = page;
  if (!database) return null;
  const linked = findViewByRef(database, view);
  const openLabel = t('database.openAsAFullPage');
  const open = () => openPage(pageId);
  return <div className="inline-database" onMouseDown={(event) => {
    // In WebKit a mouse press on a button inside a non-editable atom can
    // focus the surrounding editor instead, revealing its offscreen caret
    // before click even runs. Leave selection in actual text fields alone.
    if (event.button !== 0 || event.defaultPrevented || !(event.target instanceof Element)) return;
    const button = event.target.closest('button');
    if (!button || button.disabled || !event.currentTarget.contains(button)) return;
    event.preventDefault();
    button.focus({ preventScroll: true });
  }}>
    <div className="inline-database-head">
      <button className="inline-database-title" type="button" onClick={open}>
        <PageIcon page={page} />
        <span>{displayTitle(page)}</span>
        {linked && <span className="muted"> › {viewName(linked)}</span>}
      </button>
      <button className="icon-button" type="button" aria-label={openLabel} title={openLabel} onClick={open}><Maximize2 size={14} /></button>
    </div>
    <DatabaseView page={page} editable={editable} linkedView={view} embedded />
  </div>;
}
