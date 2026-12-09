import type { PageMeta, ViewDef } from '../../../core/model';
import { ownIcon } from '../ownIcon';
import { PageIcon } from '../PageIcon';

export function RowPageIcon({ row, view }: { row: PageMeta; view: ViewDef }) {
  if (!view.pageIcons && !ownIcon(row.icon) && !row.encrypted) return null;
  return (
    <span className="tree-icon">
      <PageIcon page={row} />
    </span>
  );
}
