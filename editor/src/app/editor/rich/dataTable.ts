import { dateKey } from '../../../core/daily';
import { canonicalRich, parseRich, type ChartBlock, type ChartRow, type CompareBlock, type RichBlock } from '../../../core/richBlocks';

// The table that edits the rows of a block: a chart's inline `data`, the items of stats and of a timeline, the options of
// a comparison. The block is the one source of truth: a cell that passes the core's check is written back as the block's
// normal text, the block is drawn again from that text, and the table is rebuilt with the focus on the cell the person
// was in. `GridState` outlives each of those rebuilds.
// `order` keeps a comparison's fact columns where they were while the table stays open, though emptying an option's
// first fact would put another first.
export type GridState = { open: boolean; cell: { row: number; col: number } | null; order?: readonly string[] };

export type GridHost = {
  // the person's closing of the table with Escape
  close(): void;
  write(text: string): void;
  undo(): void;
  redo(): void;
};

type Row = Record<string, unknown>;
// text as typed; a number; a date (a placeholder only, the core checks it); a number when it reads as one, else text;
// one of `choices`; a list written with `;` between its items; the one row that is picked
type Kind = 'text' | 'number' | 'date' | 'auto' | 'choice' | 'list' | 'pick';
type Column = {
  head: string; kind: Kind; optional: boolean;
  choices?: { value: string; label: string }[];
  get(row: Row): string;
  set(row: Row, value: string | number | string[] | undefined): void;
  // why this cell of `row` cannot be edited here, when it cannot
  locked?(row: Row): string | undefined;
};

// What a block gives the table: its rows, how to read and write them, how many it may have, and the block with new rows
export type Grid = {
  kind: string;
  rows: Row[];
  columns: Column[];
  order?: readonly string[];
  min: number;
  max: number;
  full: string;
  blank(rows: Row[]): Row;
  block(rows: Row[]): RichBlock;
};

const NUMBER = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i;
// the core's own limits on each block's rows (`rich_blocks.rs`)
export const MAX_ROWS = 256;
const PICK = '\u0000pick';

function field(head: string, key: string, kind: Kind, optional = false, choices?: Column['choices']): Column {
  return {
    head, kind, optional, choices,
    get: row => row[key] === undefined ? '' : Array.isArray(row[key]) ? (row[key] as string[]).join('; ') : String(row[key]),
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
      get: row => (row.values as number[] | undefined)?.[at] === undefined ? '' : String((row.values as number[])[at]),
      set(row, value) {
        const values = (row.values as number[] | undefined) ?? [];
        values[at] = value as number;
        row.values = values;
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

// A chart row the format accepts, whatever the chart's type
function blankChartRow(block: ChartBlock, ko: boolean): ChartRow {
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

// A name no other option has: `Option 3`, or `Option 3 (2)` when that one is taken
function freshName(rows: Row[], ko: boolean): string {
  const base = ko ? `선택지 ${rows.length + 1}` : `Option ${rows.length + 1}`;
  const taken = new Set(rows.map(row => row.name));
  let name = base;
  for (let n = 2; taken.has(name); n++) name = `${base} (${n})`;
  return name;
}

// The table for a block, or null when the block has no rows of its own to edit: a chart or a timeline that reads a
// table or a database, and the blocks the table does not cover
export function gridOf(block: RichBlock, ko: boolean, order?: readonly string[]): Grid | null {
  switch (block.kind) {
    case 'chart': {
      if (block.from || !Array.isArray(block.data) || !block.data.length) return null;
      return {
        kind: 'chart', rows: block.data as Row[], columns: columnsOf(block, ko), min: 1, max: MAX_ROWS,
        full: ko ? `행은 ${MAX_ROWS}개까지 둘 수 있습니다.` : `A chart holds up to ${MAX_ROWS} rows.`,
        blank: () => blankChartRow(block, ko) as Row,
        block: rows => ({ ...block, data: rows as ChartRow[] }),
      };
    }
    case 'stats': {
      const fromDatabase = ko ? '데이터베이스에서 계산된 값입니다.' : 'This value comes from a database.';
      const value = field(ko ? '값' : 'Value', 'value', 'auto');
      value.locked = row => row.from ? fromDatabase : undefined;
      return {
        kind: 'stats', rows: block.items as Row[], min: 1, max: 6,
        columns: [
          field(ko ? '항목' : 'Label', 'label', 'text'),
          value,
          field(ko ? '단위' : 'Unit', 'unit', 'text', true),
          field(ko ? '변화' : 'Change', 'delta', 'number', true),
          field(ko ? '좋은 방향' : 'Better when', 'good', 'choice', true, [
            { value: '', label: '—' },
            { value: 'up', label: ko ? '올라갈 때' : 'Up' },
            { value: 'down', label: ko ? '내려갈 때' : 'Down' },
          ]),
          field(ko ? '메모' : 'Note', 'note', 'text', true),
        ],
        full: ko ? '수치는 6개까지 둘 수 있습니다.' : 'Stats hold up to 6 items.',
        blank: () => ({ label: ko ? '새 항목' : 'New', value: 0 }),
        block: rows => ({ ...block, items: rows as typeof block.items }),
      };
    }
    case 'timeline': {
      if (!block.items?.length) return null;
      return {
        kind: 'timeline', rows: block.items as Row[], min: 1, max: 128,
        columns: [
          field(ko ? '날짜' : 'Date', 'date', 'date'),
          field(ko ? '항목' : 'Label', 'label', 'text'),
          field(ko ? '상태' : 'State', 'state', 'choice', true, [
            { value: '', label: '—' },
            { value: 'done', label: ko ? '완료' : 'Done' },
            { value: 'planned', label: ko ? '예정' : 'Planned' },
            { value: 'at risk', label: ko ? '위험' : 'At risk' },
            { value: 'blocked', label: ko ? '막힘' : 'Blocked' },
          ]),
          field(ko ? '설명' : 'Detail', 'detail', 'text', true),
          field(ko ? '링크' : 'Link', 'link', 'text', true),
        ],
        full: ko ? '타임라인 항목은 128개까지 둘 수 있습니다.' : 'A timeline holds up to 128 items.',
        blank: () => ({ date: dateKey(new Date()), label: ko ? '새 항목' : 'New' }),
        block: rows => ({ ...block, items: rows as NonNullable<typeof block.items> }),
      };
    }
    case 'compare': {
      // the picked option is a mark on its row, so that renaming it renames the pick
      const rows = block.options.map(option => ({ ...option, [PICK]: option.name === block.pick })) as Row[];
      const seen = [...new Set(block.options.flatMap(option => Object.keys(option.facts ?? {})))];
      const keys = order ? [...order.filter(key => seen.includes(key)), ...seen.filter(key => !order.includes(key))] : seen;
      const facts = keys.map((key): Column => ({
        head: key, kind: 'auto', optional: true,
        get: row => {
          const value = (row.facts as Record<string, unknown> | undefined)?.[key];
          return value === undefined ? '' : String(value);
        },
        set(row, value) {
          const map = { ...(row.facts as Record<string, unknown> | undefined) };
          if (value === undefined) delete map[key];
          else map[key] = value;
          if (Object.keys(map).length) row.facts = map;
          else delete row.facts;
        },
      }));
      // a list is written with `;` between its items, so an item that holds a `;` is left to the source
      const list = (head: string, key: string) => {
        const column = field(head, key, 'list', true);
        column.locked = row => (row[key] as string[] | undefined)?.some(item => item.includes(';'))
          ? (ko ? '항목에 ;가 있어 원본에서 편집합니다.' : 'An item holds a ;, so edit it in the source.')
          : undefined;
        return column;
      };
      return {
        kind: 'compare', rows, order: keys, min: 2, max: 4,
        columns: [
          {
            head: ko ? '선택' : 'Pick', kind: 'pick', optional: false,
            get: row => row[PICK] ? 'true' : '',
            set(row, value) { row[PICK] = value === 'true'; },
          },
          field(ko ? '이름' : 'Name', 'name', 'text'),
          field(ko ? '요약' : 'Summary', 'summary', 'text', true),
          list(ko ? '장점' : 'Pros', 'pros'),
          list(ko ? '단점' : 'Cons', 'cons'),
          ...facts,
        ],
        full: ko ? '선택지는 4개까지 둘 수 있습니다.' : 'A comparison holds up to 4 options.',
        blank: current => ({ name: freshName(current, ko), [PICK]: false }),
        block: next => ({
          ...block,
          pick: String(next.find(row => row[PICK])?.name ?? ''),
          options: next.map(row => {
            const { [PICK]: _picked, ...option } = row;
            return option;
          }) as CompareBlock['options'],
        }),
      };
    }
    default:
      return null;
  }
}

// The normal text of the block with these rows, or the core's reason that the block would not be valid
function check(grid: Grid, rows: Row[]): { text: string } | { message: string } {
  const text = canonicalRich(grid.block(rows));
  if (text === null) return { message: 'This block cannot be written.' };
  const parsed = parseRich(grid.kind, text);
  return 'warning' in parsed ? { message: parsed.warning } : { text };
}

const KEY_EVENTS = ['keydown', 'keyup', 'keypress', 'beforeinput', 'input', 'compositionstart', 'compositionupdate', 'compositionend', 'paste', 'cut', 'copy'];

type Outcome = 'none' | 'wrote' | 'invalid';
type Options = { current: string; ko: boolean; state: GridState; host: GridHost };
type Control = HTMLInputElement | HTMLSelectElement;

let tables = 0;

// Draws the table into `parent` and gives focus to `state.cell`. `flush` writes what is typed and not yet committed;
// `dispose` must run before the table's elements are removed, so that their blur is not taken for a commit.
export function mountDataTable(parent: HTMLElement, grid: Grid, { current, ko, state, host }: Options) {
  const { columns } = grid;
  const count = grid.rows.length;
  state.order = grid.order;
  const group = `rich-grid-pick-${++tables}`;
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
  add.disabled = count >= grid.max;
  if (add.disabled) add.title = grid.full;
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
  grid.rows.forEach((data, row) => {
    const line = body.insertRow();
    columns.forEach((column, col) => {
      const label = ko ? `${row + 1}행 ${column.head}` : `Row ${row + 1}, ${column.head}`;
      let control: Control;
      if (column.kind === 'choice') {
        const select = document.createElement('select');
        for (const choice of column.choices!) {
          const option = document.createElement('option');
          option.value = choice.value;
          option.textContent = choice.label;
          select.append(option);
        }
        select.value = column.get(data);
        control = select;
      } else {
        const input = document.createElement('input');
        if (column.kind === 'pick') {
          input.type = 'radio';
          input.name = group;
          input.checked = input.defaultChecked = column.get(data) === 'true';
        } else {
          input.type = 'text';
          input.value = column.get(data);
          input.autocomplete = 'off';
          input.spellcheck = false;
          if (column.kind === 'number') { input.inputMode = 'decimal'; input.dataset.number = 'true'; }
          if (column.kind === 'date') input.placeholder = 'YYYY-MM-DD';
          else if (column.optional) input.placeholder = ko ? '선택' : 'optional';
        }
        control = input;
      }
      control.dataset.initial = initial(control);
      control.dataset.row = String(row);
      control.dataset.col = String(col);
      control.setAttribute('aria-label', label);
      const reason = column.locked?.(data);
      if (reason) {
        control.disabled = true;
        control.title = reason;
      }
      line.insertCell().append(control);
    });
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.className = 'rich-grid-remove';
    remove.textContent = '×';
    remove.dataset.row = String(row);
    remove.dataset.col = String(columns.length);
    remove.disabled = count <= grid.min;
    remove.setAttribute('aria-label', ko ? `${row + 1}행 삭제` : `Delete row ${row + 1}`);
    line.insertCell().append(remove);
  });
  scroll.append(table);
  root.append(scroll, add, note);
  parent.append(root);

  function initial(control: Control) {
    return control instanceof HTMLInputElement && control.type === 'radio' ? String(control.checked) : control.value;
  }
  const controls = () => [...root.querySelectorAll<Control>('input[data-row], select[data-row]')];
  const dirty = () => controls().filter(control => !control.disabled && initial(control) !== control.dataset.initial);
  function mark(control: Control | null, message: string) {
    control?.setAttribute('aria-invalid', 'true');
    control?.setAttribute('title', message);
    control?.setAttribute('aria-description', message);
    note.textContent = message;
  }
  function clear(control: Control) {
    control.removeAttribute('aria-invalid');
    control.removeAttribute('title');
    control.removeAttribute('aria-description');
    note.textContent = '';
  }

  // The rows with every changed cell applied, or the cell that does not hold what its column needs
  function collect(): { rows: Row[] } | { input: Control; message: string } {
    const rows = structuredClone(grid.rows);
    for (const control of dirty()) {
      const column = columns[Number(control.dataset.col)]!;
      const row = rows[Number(control.dataset.row)]!;
      if (column.kind === 'pick') {
        column.set(row, String((control as HTMLInputElement).checked));
        continue;
      }
      const text = control.value.trim();
      let value: string | number | string[] | undefined = text;
      if (!text && column.optional) value = undefined;
      else if (column.kind === 'number') {
        if (!NUMBER.test(text) || !Number.isFinite(Number(text))) return { input: control, message: ko ? '숫자를 입력하세요.' : 'Enter a number.' };
        value = Number(text);
      } else if (column.kind === 'auto' && NUMBER.test(text) && Number.isFinite(Number(text))) value = Number(text);
      else if (column.kind === 'list') {
        const items = text.split(';').map(item => item.trim()).filter(Boolean);
        value = items.length ? items : undefined;
      }
      column.set(row, value);
    }
    return { rows };
  }

  // Writes `rows` when the core takes them. The state names where the focus goes once the table is drawn again.
  function apply(rows: Row[], cell: GridState['cell'], culprit: Control | null): Outcome {
    const result = check(grid, rows);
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
    return apply(rows.rows, cell, changed.find(control => !(control instanceof HTMLInputElement && control.type === 'radio')) ?? changed[0]!);
  }

  function focus(cell: { row: number; col: number } | null) {
    if (!cell) return;
    const row = Math.min(cell.row, count - 1);
    const target = root.querySelector<HTMLElement>(`[data-row="${row}"][data-col="${Math.min(cell.col, columns.length)}"]`);
    target?.focus();
    if (target instanceof HTMLInputElement && target.type === 'text') target.select();
  }
  const coords = (element: EventTarget | null) => {
    if (!(element instanceof HTMLElement) || !root.contains(element) || element.dataset.row === undefined) return null;
    return { row: Number(element.dataset.row), col: Number(element.dataset.col) };
  };

  // the person's hand on a button must not move the focus, or the cell being typed in would be committed and the
  // table drawn again under the pointer before the click is made. A choice and a pick cannot keep the focus where it
  // is, so the commit the focus leaving would make waits for the choice, which writes the typing with it.
  let choosing = false;
  const isChoice = (element: EventTarget | null) =>
    element instanceof HTMLSelectElement || (element instanceof HTMLInputElement && element.type === 'radio');
  root.addEventListener('mousedown', event => {
    if ((event.target as HTMLElement).closest('button')) event.preventDefault();
    choosing = isChoice(event.target);
  });
  root.addEventListener('input', event => {
    const control = event.target as Control;
    if (control.getAttribute('aria-invalid')) clear(control);
  });
  // a choice and a pick are made at once, not when the focus leaves them
  root.addEventListener('change', event => {
    if (dead || !isChoice(event.target)) return;
    choosing = false;
    commit(coords(event.target));
  });
  // a pick of the option already picked changes nothing, but writes what was typed before it
  root.addEventListener('click', event => {
    if (dead || !(event.target instanceof HTMLInputElement) || event.target.type !== 'radio') return;
    choosing = false;
    commit(coords(event.target));
  });
  root.addEventListener('focusin', event => {
    if (!dead) state.cell = coords(event.target);
  });
  root.addEventListener('focusout', event => {
    if (dead) return;
    const to = coords((event as FocusEvent).relatedTarget);
    state.cell = to;
    if (choosing) {
      choosing = false;
      return;
    }
    commit(to);
  });
  root.addEventListener('keydown', event => {
    const input = event.target as HTMLElement;
    if (!(input instanceof HTMLInputElement) && !(input instanceof HTMLSelectElement)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      host.close();
    } else if (event.key === 'Enter' && input instanceof HTMLInputElement && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      const at = coords(input)!;
      const to = { row: Math.max(0, Math.min(count - 1, at.row + (event.shiftKey ? -1 : 1))), col: at.col };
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
    rows.rows.push(grid.blank(rows.rows));
    apply(rows.rows, { row: rows.rows.length - 1, col: columns.findIndex(column => column.kind !== 'pick') }, null);
  };
  root.addEventListener('click', event => {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('.rich-grid-remove');
    if (!button) return;
    const rows = collect();
    if ('input' in rows) return mark(rows.input, rows.message);
    const at = Number(button.dataset.row);
    const [removed] = rows.rows.splice(at, 1);
    // removing the picked option picks the first one left, so that the comparison stays valid
    if (removed?.[PICK]) rows.rows[0]![PICK] = true;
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
