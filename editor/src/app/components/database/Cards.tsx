import type { DatabaseDef, DocNode, PageMeta, PropDef } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { Emoji } from '../Emoji';
import { ownIcon } from '../ownIcon';
import { useCellValue } from './actions';
import { hasDisplay, PropertyDisplay } from './PropertyValue';

// rows dragged between board columns and onto calendar days carry their id under this type
export const DRAG = 'application/x-basa-row';

// a property on a card or a list row; `named` puts its name before the value, and a property with nothing to show is left out
export function CardProp({ prop, row, database, named }: { prop: PropDef; row: PageMeta; database: DatabaseDef; named?: boolean }) {
  const value = useCellValue(database, prop, row);
  if (!named || !hasDisplay(prop, value)) return <PropertyDisplay prop={prop} value={value} />;
  return <span className="db-card-prop"><span className="db-card-label">{prop.name}</span><PropertyDisplay prop={prop} value={value} /></span>;
}

function TaskProgress({ doc }: { doc: DocNode }) {
  let done = 0;
  let total = 0;
  const visit = (node: DocNode) => {
    if (node.type === 'taskItem') {
      total++;
      if (node.attrs?.checked === true) done++;
    }
    node.content?.forEach(visit);
  };
  visit(doc);
  if (!total) return null;
  return <span className="db-progress" title={t('database.tasksDone', { done, total })}>
    <span className="db-progress-bar"><span style={{ width: `${done / total * 100}%` }} /></span>
    <span className="db-progress-label">{done}/{total}</span>
  </span>;
}

// Workspace mirrors normally have no bodies; only count tasks when a body is available.
export function Card({ row, props, database, cover, named }: { row: PageMeta; props: PropDef[]; database: DatabaseDef; cover?: boolean; named?: boolean }) {
  const doc = useWorkspace().docs[row.id];
  return <button className="db-card" type="button" data-database-row-id={row.id} onClick={() => openPage(row.id)}>
    {cover && <span className="db-cover"><span className="db-cover-empty" /></span>}
    <span className="db-card-title">{row.icon && ownIcon(row.icon) !== null && <Emoji emoji={row.icon} className="db-card-icon" />}{row.title || t('page.untitled')}</span>
    <span className="db-card-props">{props.map((prop) => <CardProp key={prop.id} prop={prop} row={row} database={database} named={named} />)}</span>
    {doc && <TaskProgress doc={doc} />}
  </button>;
}
