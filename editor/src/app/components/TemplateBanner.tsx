import { FileText } from 'lucide-react';
import { displayTitle } from '../../core/model';
import type { DatabaseDef, PageId } from '../../core/model';
import { openPage } from '../../host/router';
import { useWorkspace } from '../../host/workspace';
import { t } from '../i18n';

// stands for the database in the translated sentence, which puts it where its language wants it
const DATABASE = '\u0001';

// under the title of a database's template: which database it belongs to, linked, and what the page does
// there, so a template is not taken for a page of its own
export function TemplateBanner({ database }: { database: { id: PageId; database: DatabaseDef } }) {
  const page = useWorkspace().pages[database.id];
  const [before = '', after = ''] = t('database.templateIn', { database: DATABASE }).split(DATABASE);
  return (
    <div className="banner template-banner" role="note" aria-label={t('database.templateBanner')}>
      <FileText size={16} aria-hidden="true" />
      <span>
        <strong>
          {before}
          <button type="button" className="link-button" onClick={() => openPage(database.id)}>
            {page ? displayTitle(page) : displayTitle({ title: '' })}
          </button>
          {after}
        </strong>
        <br />
        <span className="muted small">{t('database.templateNote')}</span>
      </span>
    </div>
  );
}
