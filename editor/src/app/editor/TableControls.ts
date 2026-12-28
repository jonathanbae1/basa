import { Extension } from '@tiptap/core';
import { TableMap } from '@tiptap/pm/tables';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { t } from '../i18n';
import { cellAt, insertColumn, insertRow, tableShape } from './tableCommands';

export interface TableMenuRequest {
  axis: 'row' | 'column';
  tablePos: number;
  index: number;
  rect: DOMRect;
}

const GRIP_ROW = `<svg width="8" height="12" viewBox="0 0 8 12" aria-hidden="true"><g fill="currentColor"><circle cx="2" cy="2" r="1.1"/><circle cx="6" cy="2" r="1.1"/><circle cx="2" cy="6" r="1.1"/><circle cx="6" cy="6" r="1.1"/><circle cx="2" cy="10" r="1.1"/><circle cx="6" cy="10" r="1.1"/></g></svg>`;
const GRIP_COLUMN = `<svg width="12" height="8" viewBox="0 0 12 8" aria-hidden="true"><g fill="currentColor"><circle cx="2" cy="2" r="1.1"/><circle cx="6" cy="2" r="1.1"/><circle cx="10" cy="2" r="1.1"/><circle cx="2" cy="6" r="1.1"/><circle cx="6" cy="6" r="1.1"/><circle cx="10" cy="6" r="1.1"/></g></svg>`;
const PLUS = `<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M5 1v8M1 5h8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/></svg>`;

// the pointer crossing the gap between the table and a control must not make the control vanish under it
const HIDE_DELAY = 150;
// sizes the stylesheet gives the grips, used only when the browser reports none yet
const GRIP_LONG = 22;
const GRIP_SHORT = 12;

const coarse = () => window.matchMedia?.('(pointer: coarse)').matches ?? false;

function control(className: string, label: string, icon: string): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = className;
  button.tabIndex = -1;
  button.setAttribute('aria-label', label);
  button.innerHTML = icon;
  // the editor keeps its caret and focus while the control is pressed
  button.addEventListener('mousedown', (event) => event.preventDefault());
  return button;
}

type TableButtons = readonly [
  rowGrip: HTMLButtonElement, columnGrip: HTMLButtonElement, addColumn: HTMLButtonElement, addRow: HTMLButtonElement,
];

function tablePlugin(onMenu: (request: TableMenuRequest) => void) {
  return new Plugin({
    key: new PluginKey('tableControls'),
    view(view) {
      const host = view.dom.parentElement;
      const win = view.dom.ownerDocument.defaultView!;
      // Plugin views are recreated during page setup, even for documents without a table.
      let controls: TableButtons | undefined;

      // the cell the controls stand for: the one under the pointer, or the caret's on a touch screen
      let active: HTMLElement | null = null;
      let placed: { tablePos: number; row: number; column: number } | null = null;
      let hideTimer: number | undefined;

      const cancelHide = () => {
        window.clearTimeout(hideTimer);
        hideTimer = undefined;
      };

      const hide = () => {
        cancelHide();
        active = null;
        placed = null;
        if (!controls) return;
        for (const element of controls) element.classList.remove('is-visible');
      };

      const scheduleHide = () => {
        if (hideTimer !== undefined || !active) return;
        hideTimer = window.setTimeout(hide, HIDE_DELAY);
      };

      const locate = (cell: HTMLElement) => {
        if (!cell.isConnected || !view.dom.contains(cell)) return null;
        return cellAt(view.state, view.posAtDOM(cell, 0));
      };

      // puts the controls on the active cell's row and column; rows change height while typing and a wide table
      // scrolls, so this runs again for each of them
      const place = () => {
        if (!host || !view.editable || !active) {
          hide();
          return;
        }
        const at = locate(active);
        const tableNode = at ? view.state.doc.nodeAt(at.tablePos) : null;
        const dom = at ? view.nodeDOM(at.tablePos) : null;
        if (!at || !tableNode || !(dom instanceof HTMLElement)) {
          hide();
          return;
        }
        const table = dom instanceof HTMLTableElement ? dom : dom.querySelector('table');
        const row = table?.rows.item(at.row);
        if (!table || !row) {
          hide();
          return;
        }
        controls ??= mountControls(host);
        const [rowGrip, columnGrip, addColumn, addRow] = controls;
        const wrapper = table.closest<HTMLElement>('.tableWrapper') ?? table;
        // the top cell of the column, which for a merged table is the one spanning it
        const offset = TableMap.get(tableNode).map[at.column];
        const top = offset === undefined ? null : view.nodeDOM(at.tablePos + 1 + offset);
        const columnCell = top instanceof HTMLElement ? top : active;

        const hostRect = host.getBoundingClientRect();
        const tableRect = table.getBoundingClientRect();
        // a table wider than the page scrolls inside its wrapper: what the grips may use is the part in view
        const clip = wrapper.getBoundingClientRect();
        const left = Math.max(tableRect.left, clip.left);
        const right = Math.min(tableRect.right, clip.right);

        const rowRect = row.getBoundingClientRect();
        // the middle of the part of a tall row that is on screen, so its grip is never out of reach
        const rowTop = Math.max(rowRect.top, 0);
        const rowBottom = Math.min(rowRect.bottom, window.innerHeight);
        const rowMiddle = rowBottom > rowTop ? (rowTop + rowBottom) / 2 : (rowRect.top + rowRect.bottom) / 2;
        const rowHeight = rowGrip.offsetHeight || GRIP_LONG;
        const rowWidth = rowGrip.offsetWidth || GRIP_SHORT;
        rowGrip.style.left = `${left - hostRect.left - rowWidth / 2}px`;
        rowGrip.style.top = `${rowMiddle - hostRect.top - rowHeight / 2}px`;

        const cellRect = columnCell.getBoundingClientRect();
        const columnLeft = Math.max(cellRect.left, clip.left);
        const columnRight = Math.min(cellRect.right, clip.right);
        const columnMiddle = columnRight > columnLeft ? (columnLeft + columnRight) / 2 : (cellRect.left + cellRect.right) / 2;
        const columnWidth = columnGrip.offsetWidth || GRIP_LONG;
        const columnHeight = columnGrip.offsetHeight || GRIP_SHORT;
        columnGrip.style.left = `${columnMiddle - hostRect.left - columnWidth / 2}px`;
        // never above the page body: a table that opens the page has the title right over it
        columnGrip.style.top = `${Math.max(tableRect.top - hostRect.top - columnHeight / 2, 0)}px`;

        // beside the table's own edges, clamped to the part of the wrapper in view when the table scrolls. the
        // wrapper is as wide as the page, so its edge is far from a table with set column widths. the strips
        // stay clear of the scrollbar and of the cells' resize zone
        addColumn.style.left = `${right - hostRect.left}px`;
        addColumn.style.top = `${tableRect.top - hostRect.top}px`;
        addColumn.style.height = `${tableRect.height}px`;
        addRow.style.left = `${left - hostRect.left}px`;
        addRow.style.top = `${clip.bottom - hostRect.top}px`;
        addRow.style.width = `${Math.max(right - left, 0)}px`;

        placed = at;
        for (const element of controls) element.classList.add('is-visible');
      };

      const caretCell = (): HTMLElement | null => {
        const { $from } = view.state.selection;
        for (let depth = $from.depth; depth > 0; depth--) {
          const name = $from.node(depth).type.name;
          if (name !== 'tableCell' && name !== 'tableHeader') continue;
          const dom = view.nodeDOM($from.before(depth));
          return dom instanceof HTMLElement ? dom : null;
        }
        return null;
      };

      const onMove = (event: MouseEvent) => {
        if (coarse() || !view.editable || !(event.target instanceof Element)) return;
        const target = event.target;
        if (controls?.some((element) => element.contains(target))) {
          cancelHide();
          return;
        }
        const cell = target.closest<HTMLElement>('td, th');
        // the table of a database shown in the page is not part of the document
        if (cell && view.dom.contains(cell) && !cell.closest('.inline-database')) {
          cancelHide();
          active = cell;
          place();
          return;
        }
        // the wrapper's padding and scrollbar still belong to the table
        if (active && target.closest('.tableWrapper')) {
          cancelHide();
          return;
        }
        scheduleHide();
      };

      function mountControls(parent: HTMLElement): TableButtons {
        const rowGrip = control('table-grip table-grip-row', t('editor.rowOptions'), GRIP_ROW);
        const columnGrip = control('table-grip table-grip-column', t('editor.columnOptions'), GRIP_COLUMN);
        const addColumn = control('table-add table-add-column', t('editor.addColumnAria'), PLUS);
        const addRow = control('table-add table-add-row', t('editor.addRowAria'), PLUS);
        const buttons = [rowGrip, columnGrip, addColumn, addRow] as const;
        // Keep the buttons outside both the clipping wrapper and ProseMirror's editable DOM.
        parent.append(...buttons);
        const menu = (axis: 'row' | 'column', grip: HTMLButtonElement) => {
          if (placed) onMenu({ axis, tablePos: placed.tablePos, index: placed[axis], rect: grip.getBoundingClientRect() });
        };
        const keepFocus = (event: MouseEvent) => {
          if (event.button === 0 && !win.matchMedia('(hover: hover)').matches) event.preventDefault();
        };
        for (const button of buttons) button.addEventListener('mousedown', keepFocus);
        rowGrip.addEventListener('click', () => menu('row', rowGrip));
        columnGrip.addEventListener('click', () => menu('column', columnGrip));
        const append = (axis: 'row' | 'column') => {
          const shape = placed ? tableShape(view.state, placed.tablePos) : null;
          if (!placed || !shape) return;
          const tr = axis === 'row'
            ? insertRow(view.state, placed.tablePos, shape.rows)
            : insertColumn(view.state, placed.tablePos, shape.columns);
          if (tr) view.dispatch(tr);
          view.focus();
        };
        addRow.addEventListener('click', () => append('row'));
        addColumn.addEventListener('click', () => append('column'));
        // A wrapper's own scrolling does not bubble.
        parent.addEventListener('scroll', place, true);
        window.addEventListener('resize', place);
        return buttons;
      }

      host?.addEventListener('mousemove', onMove);
      host?.addEventListener('mouseleave', scheduleHide);

      return {
        update() {
          if (coarse()) active = caretCell();
          place();
        },
        destroy() {
          cancelHide();
          host?.removeEventListener('mousemove', onMove);
          host?.removeEventListener('mouseleave', scheduleHide);
          if (!controls) return;
          host?.removeEventListener('scroll', place, true);
          window.removeEventListener('resize', place);
          for (const element of controls) element.remove();
        },
      };
    },
  });
}

export const TableControls = Extension.create<{ onMenu: (request: TableMenuRequest) => void }>({
  name: 'tableControls',
  addOptions() {
    return { onMenu: () => {} };
  },
  addProseMirrorPlugins() {
    return [tablePlugin(this.options.onMenu)];
  },
});
