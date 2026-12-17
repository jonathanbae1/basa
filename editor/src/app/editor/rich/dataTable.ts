import { dateKey } from '../../../core/daily';
import { canonicalRich, parseRich, type ChartBlock, type ChartRow } from '../../../core/richBlocks';

// The table that edits the inline `data` of a chart. The block is the one source of truth: a cell that passes the core's
// check is written back as the block's normal text, the block is drawn again from that text, and the table is rebuilt
// with the focus on the cell the person was in. `GridState` outlives each of those rebuilds.
export type GridState = { open: boolean; cell: { row: number; col: number } | null };

export type GridHost = {
  // the person's closing of the table with Escape
  close(): void;
  write(text: string): void;
  undo(): void;
  redo(): void;
};

export type DataChart = ChartBlock & { data: ChartRow[]; from?: undefined };

// What the table can edit: a chart that holds its own rows, not one that reads a table or a database
export function hasInlineData(block: ChartBlock): block is DataChart {
  return !block.from && Array.isArray(block.data) && block.data.length > 0;
}

export const MAX_ROWS = 256;

type Row = Record<string, unknown> & { values?: number[] };
type Kind = 'text' | 'number' | 'date';
type Column = {
  head: string; kind: Kind; optional: boolean;
  get(row: Row): string;
  set(row: Row, value: string | number | undefined): void;
};

const NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i;

function field(head: string, key: string, kind: Kind, optional = false): Column {
  return {
    head, kind, optional,
    get: row => row[key] === undefined ? '' : String(row[key]),
    set(row, value) {
      if (value === undefined) delete row[key];
      else row[key] = value;
    },
  };
}

// The columns of a chart's rows (the row shapes are in the format document, under `chart`)
export function columnsOf(block: ChartBlock, ko: boolean): Column[] {
  const label = field(ko ? '항목' : 'Label', 'label', 'text');
  if (block.series?.length) {
    return [label, ...block.series.map((name, at): Column => ({
      head: name, kind: 'number', optional: false,
      get: row => row.values?.[at] === undefined ? '' : String(row.values[at]),
      set(row, value) {
        row.values ??= [];
        row.values[at] = value as number;
      },
    }))];
  }
  const x = field('X', 'x', 'number');
  const y = field('Y', 'y', 'number');
  const size = (optional: boolean) => field(ko ? '크기' : 'Size', 'size', 'number', optional);
  const name = field(ko ? '항목' : 'Label', 'label', 'text', true);
  switch (block.type) {
    case 'scatter': return [x, y, size(true), name];
    case 'bubble': return [x, y, size(false), name];
    case 'heatmap': return [field('X', 'x', 'text'), field('Y', 'y', 'text'), field(ko ? '값' : 'Value', 'value', 'number')];
    case 'calendar': return [field(ko ? '날짜' : 'Date', 'date', 'date'), field(ko ? '값' : 'Value', 'value', 'number')];
    default: return [label, field(ko ? '값' : 'Value', 'value', 'number')];
  }
}

// A row to add that the format accepts, whatever the chart's type
function blankRow(block: ChartBlock, ko: boolean): ChartRow {
  const label = ko ? '새 항목' : 'New';
  if (block.series?.length) return { label, values: block.series.map(() => 0) };
  switch (block.type) {
    case 'scatter': return { x: 0, y: 0 };
    case 'bubble': return { x: 0, y: 0, size: 0 };
    case 'heatmap': return { x: label, y: label, value: 0 };
    case 'calendar': return { date: dateKey(new Date()), value: 0 };
    default: return { label, value: 0 };
  }
}

// The normal text of the block with these rows, or the core's reason that the block would not be valid
function check(block: ChartBlock, rows: ChartRow[]): { text: string } | { message: string } {
  const text = canonicalRich({ ...block, data: rows });
  if (text === null) return { message: 'This block cannot be written.' };
  const parsed = parseRich('chart', text);
  return 'warning' in parsed ? { message: parsed.warning } : { text };
}

const KEY_EVENTS = ['keydown', 'keyup', 'keypress', 'beforeinput', 'input', 'compositionstart', 'compositionupdate', 'compositionend', 'paste', 'cut', 'copy'];

type Outcome = 'none' | 'wrote' | 'invalid';
type Options = { current: string; ko: boolean; state: GridState; host: GridHost };

// Draws the table into `parent` and gives focus to `state.cell`. `flush` writes what is typed and not yet committed;
// `dispose` must run before the table's elements are removed, so that their blur is not taken for a commit.
export function mountDataTable(parent: HTMLElement, block: DataChart, { current, ko, state, host }: Options) {
  const columns = columnsOf(block, ko);
  const root = document.createElement('div');
  root.className = 'rich-grid';
  const scroll = document.createElement('div');
  scroll.className = 'rich-grid-scroll';
  const table = document.createElement('table');
  const note = document.createElement('div');
  note.className = 'rich-grid-note';
  note.setAttribute('role', 'status');
  const add = document.createElement('button');
  add.type = 'button';
  add.className = 'rich-grid-add';
  add.textContent = ko ? '행 추가' : 'Add row';
  add.disabled = block.data.length >= MAX_ROWS;
  if (add.disabled) add.title = ko ? `행은 ${MAX_ROWS}개까지 둘 수 있습니다.` : `A chart holds up to ${MAX_ROWS} rows.`;
  let dead = false;

  const head = table.createTHead().insertRow();
  for (const column of columns) {
    const cell = document.createElement('th');
    cell.scope = 'col';
    cell.textContent = column.head;
    head.append(cell);
  }
  head.append(document.createElement('th'));
  const body = table.createTBody();
  block.data.forEach((data, row) => {
    const line = body.insertRow();
    columns.forEach((column, col) => {
      const input = document.createElement('input');
      input.type = 'text';
      input.value = column.get(data as Row);
      input.defaultValue = input.value;
      input.dataset.row = String(row);
      input.dataset.col = String(col);
      input.autocomplete = 'off';
      input.spellcheck = false;
      input.setAttribute('aria-label', ko ? `${row + 1}행 ${column.head}` : `Row ${row + 1}, ${column.head}`);
      if (column.kind === 'number') { input.inputMode = 'decimal'; input.dataset.number = 'true'; }
      if (column.kind === 'date') input.placeholder = 'YYYY-MM-DD';
      if (column.optional) input.placeholder = ko ? '선택' : 'optional';
      line.insertCell().append(input);
    });
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.className = 'rich-grid-remove';
    remove.textContent = '×';
    remove.dataset.row = String(row);
    remove.dataset.col = String(columns.length);
    remove.disabled = block.data.length <= 1;
    remove.setAttribute('aria-label', ko ? `${row + 1}행 삭제` : `Delete row ${row + 1}`);
    line.insertCell().append(remove);
  });
  scroll.append(table);
  root.append(scroll, add, note);
  parent.append(root);

  const dirty = () => [...root.querySelectorAll<HTMLInputElement>('input[data-row]')].filter(input => input.value !== input.defaultValue);
  function mark(input: HTMLInputElement | null, message: string) {
    input?.setAttribute('aria-invalid', 'true');
    input?.setAttribute('title', message);
    input?.setAttribute('aria-description', message);
    note.textContent = message;
  }
  function clear(input: HTMLInputElement) {
    input.removeAttribute('aria-invalid');
    input.removeAttribute('title');
    input.removeAttribute('aria-description');
    note.textContent = '';
  }

  // The rows with every typed cell applied, or the cell that does not hold what its column needs
  function collect(): { rows: ChartRow[] } | { input: HTMLInputElement; message: string } {
    const rows = structuredClone(block.data) as Row[];
    for (const input of dirty()) {
      const column = columns[Number(input.dataset.col)]!;
      const text = input.value.trim();
      let value: string | number | undefined = text;
      if (!text && column.optional) value = undefined;
      else if (column.kind === 'number') {
        if (!NUMBER.test(text) || !Number.isFinite(Number(text))) return { input, message: ko ? '숫자를 입력하세요.' : 'Enter a number.' };
        value = Number(text);
      }
      column.set(rows[Number(input.dataset.row)]!, value);
    }
    return { rows: rows as ChartRow[] };
  }

  // Writes `rows` when the core takes them. The state names where the focus goes once the table is drawn again.
  function apply(rows: ChartRow[], cell: GridState['cell'], culprit: HTMLInputElement | null): Outcome {
    const result = check(block, rows);
    if ('message' in result) {
      mark(culprit, result.message);
      return 'invalid';
    }
    if (result.text === current) return 'none';
    state.cell = cell;
    host.write(result.text);
    return 'wrote';
  }

  function commit(cell: GridState['cell']): Outcome {
    const changed = dirty();
    if (!changed.length) return 'none';
    const rows = collect();
    if ('input' in rows) {
      mark(rows.input, rows.message);
      return 'invalid';
    }
    return apply(rows.rows, cell, changed[0]!);
  }

  function focus(cell: { row: number; col: number } | null) {
    if (!cell) return;
    const row = Math.min(cell.row, block.data.length - 1);
    const target = root.querySelector<HTMLElement>(`[data-row="${row}"][data-col="${Math.min(cell.col, columns.length)}"]`);
    target?.focus();
    if (target instanceof HTMLInputElement) target.select();
  }
  const coords = (element: EventTarget | null) => {
    if (!(element instanceof HTMLElement) || !root.contains(element) || element.dataset.row === undefined) return null;
    return { row: Number(element.dataset.row), col: Number(element.dataset.col) };
  };

  // the person's hand on a button must not move the focus, or the cell being typed in would be committed and the
  // table drawn again under the pointer before the click is made
  root.addEventListener('mousedown', event => {
    if ((event.target as HTMLElement).closest('button')) event.preventDefault();
  });
  root.addEventListener('input', event => {
    const input = event.target as HTMLInputElement;
    if (input.getAttribute('aria-invalid')) clear(input);
  });
  root.addEventListener('focusin', event => {
    if (!dead) state.cell = coords(event.target);
  });
  root.addEventListener('focusout', event => {
    if (dead) return;
    const to = coords((event as FocusEvent).relatedTarget);
    state.cell = to;
    commit(to);
  });
  root.addEventListener('keydown', event => {
    const input = event.target as HTMLElement;
    if (!(input instanceof HTMLInputElement)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      host.close();
    } else if (event.key === 'Enter' && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      const at = coords(input)!;
      const to = { row: Math.max(0, Math.min(block.data.length - 1, at.row + (event.shiftKey ? -1 : 1))), col: at.col };
      if (commit(to) !== 'invalid' && !dead) focus(to);
    } else if ((event.metaKey || event.ctrlKey) && !event.altKey && !dirty().length) {
      const key = event.key.toLowerCase();
      if (key === 'z' || key === 'y') {
        event.preventDefault();
        if (key === 'y' || event.shiftKey) host.redo();
        else host.undo();
      }
    }
  });
  add.onclick = () => {
    const rows = collect();
    if ('input' in rows) return mark(rows.input, rows.message);
    rows.rows.push(blankRow(block, ko));
    apply(rows.rows, { row: rows.rows.length - 1, col: 0 }, null);
  };
  root.addEventListener('click', event => {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('.rich-grid-remove');
    if (!button) return;
    const rows = collect();
    if ('input' in rows) return mark(rows.input, rows.message);
    const at = Number(button.dataset.row);
    rows.rows.splice(at, 1);
    apply(rows.rows, { row: Math.min(at, rows.rows.length - 1), col: 0 }, null);
  });
  // The person's typing and the clipboard are the table's: nothing of it reaches the editor around it
  for (const type of KEY_EVENTS) root.addEventListener(type, event => event.stopPropagation());

  focus(state.cell);
  return {
    // writes what was typed; 'invalid' means a cell was marked and nothing was written
    flush(): Outcome {
      return commit(state.cell);
    },
    dispose() {
      dead = true;
    },
    element: root,
  };
}
