import { ChevronDown } from 'lucide-react';
import { useState } from 'react';
import type { DatabaseDef, DocNode, PageMeta, PropDef, ViewDef } from '../../../core/model';
import { openPage } from '../../../host/router';
import { useWorkspace } from '../../../host/workspace';
import { t } from '../../i18n';
import { Emoji } from '../Emoji';
import { ownIcon } from '../ownIcon';
import { useCellValue } from './actions';
import { hasDisplay, PropertyDisplay } from './PropertyValue';
import { RowPageIcon } from './RowPageIcon';

// rows dragged between board columns and onto calendar days carry their id under this type
export const DRAG = 'application/x-basa-row';

// a property on a card or a list row; `named` puts its name before the value, and a property with nothing to show is left out
function CardProp({ prop, row, database, named }: { prop: PropDef; row: PageMeta; database: DatabaseDef; named?: boolean }) {
  const value = useCellValue(database, prop, row);
  if (!hasDisplay(prop, value)) return null;
  const check = prop.type === 'checkbox' || (prop.type === 'formula' && prop.result === 'checkbox');
  return <span className="db-card-prop" title={prop.name} data-kind={prop.type}>
    {named && !check && <span className="db-card-label">{prop.name}</span>}
    <PropertyDisplay prop={prop} value={value} />
  </span>;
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
export function Card({ row, props, database, list, named }: { row: PageMeta; props: PropDef[]; database: DatabaseDef; list?: ViewDef; named?: boolean }) {
  const doc = useWorkspace().docs[row.id];
  const [expanded, setExpanded] = useState(false);
  const title = row.title || t('page.untitled');
  const Wrapper = list ? 'li' : 'div';
  return <Wrapper className={list ? 'link-row' : 'db-card'} data-database-row-id={row.id}>
    <button className={list ? 'link-row-title' : 'db-card-title'} type="button" title={title}
      aria-label={t('database.openTitle', { title })} onClick={() => openPage(row.id)}>
      {list ? <RowPageIcon row={row} view={list} /> : row.icon && ownIcon(row.icon) !== null && <Emoji emoji={row.icon} className="db-card-icon" />}
      {title}
    </button>
    <span className="db-card-props">{props.map((prop) => <CardProp key={prop.id} prop={prop} row={row} database={database} named={named} />)}</span>
    {props.length > 4 && <button className="db-card-more" type="button" aria-label={`${t('database.properties')}: ${title}`}
      aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
      <ChevronDown size={13} />{t('database.properties')}
    </button>}
    {!list && doc && <TaskProgress doc={doc} />}
  </Wrapper>;
}
