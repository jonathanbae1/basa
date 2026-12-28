import { parseRich } from '../../../core/richBlocks';
import { t } from '../../i18n';
import { confidences, states } from './cards';
import { KEY_EVENTS } from './dataTable';

// The form that edits the header of a status or a source callout: its title, and the `key:value` fields of the
// `[!kind|...]` line. The callout's own text is edited in place while the form is open. A field is written back as the
// callout's `title` and `meta` attributes once the core accepts the header; `CardState` outlives each redraw.
export type CardState = { open: boolean; field: string | null };

export type CardHost = {
  write(attrs: { title: string | null; meta: string | null }): void;
  // the person's closing of the form with Escape
  close(): void;
  undo(): void;
  redo(): void;
};

export type CardKind = 'status' | 'source';
type Field = { key: string; label: string; kind: 'text' | 'date' | 'url' | 'choice'; choices?: { value: string; label: string }[] };
type Control = HTMLInputElement | HTMLSelectElement;
type Outcome = 'none' | 'wrote' | 'invalid';

const TITLE = 'title';
let forms = 0;

function fieldsOf(kind: CardKind, ko: boolean): Field[] {
  const name = (en: string, kor: string) => ko ? kor : en;
  const title: Field = { key: TITLE, label: name('Title', '제목'), kind: 'text' };
  if (kind === 'status') {
    return [
      title,
      { key: 'state', label: name('State', '상태'), kind: 'choice',
        choices: Object.entries(states).map(([value, names]) => ({ value, label: names[ko ? 1 : 0] })) },
      { key: 'owner', label: name('Owner', '담당'), kind: 'text' },
      { key: 'due', label: name('Due', '기한'), kind: 'date' },
      { key: 'updated', label: name('Updated', '갱신'), kind: 'date' },
    ];
  }
  return [
    title,
    { key: 'url', label: name('Link', '링크'), kind: 'url' },
    { key: 'kind', label: name('Kind', '종류'), kind: 'text' },
    { key: 'read', label: name('Read', '읽은 날'), kind: 'date' },
    { key: 'confidence', label: name('Confidence', '신뢰도'), kind: 'choice',
      choices: [{ value: '', label: '—' }, ...Object.entries(confidences).map(([value, names]) => ({ value, label: names[ko ? 1 : 0] }))] },
  ];
}

// The `key:value` pairs of a header, in their order
export function readMeta(meta: string): [string, string][] {
  if (!meta) return [];
  return meta.split('|').map(pair => {
    const at = pair.indexOf(':');
    return at < 0 ? [pair.trim(), ''] : [pair.slice(0, at).trim(), pair.slice(at + 1).trim()];
  });
}

// The header with these values: a key keeps its place, an emptied key goes, a new key comes after the others in the
// order of the form
export function writeMeta(meta: string, values: Record<string, string>, order: readonly string[]): string {
  const pairs = readMeta(meta).filter(([key]) => !(key in values) || values[key]);
  const out = pairs.map(([key, value]) => [key, key in values ? values[key]! : value] as const);
  for (const key of order) if (values[key] && !out.some(([had]) => had === key)) out.push([key, values[key]]);
  return out.map(([key, value]) => `${key}:${value}`).join('|');
}

type Options = { kind: CardKind; title: string; meta: string; ko: boolean; state: CardState; host: CardHost };
export type CardForm = { flush(): Outcome; dispose(): void };

// Draws the form into `parent` and gives focus to `state.field`. `flush` writes what is typed and not yet committed;
// `dispose` must run before the form's elements are removed, so that their blur is not taken for a commit.
export function mountCardForm(parent: HTMLElement, { kind, title, meta, ko, state, host }: Options): CardForm {
  const fields = fieldsOf(kind, ko);
  const current = Object.fromEntries(readMeta(meta));
  const root = document.createElement('div');
  root.className = 'rich-form';
  const note = document.createElement('div');
  note.className = 'rich-grid-note';
  note.setAttribute('role', 'status');
  const controls: Control[] = [];
  const form = ++forms;
  let dead = false;

  for (const field of fields) {
    const id = `rich-form-${form}-${field.key}`;
    const label = document.createElement('label');
    label.htmlFor = id;
    label.textContent = field.label;
    let control: Control;
    if (field.kind === 'choice') {
      const select = document.createElement('select');
      for (const choice of field.choices!) {
        const option = document.createElement('option');
        option.value = choice.value;
        option.textContent = choice.label;
        select.append(option);
      }
      control = select;
    } else {
      const input = document.createElement('input');
      input.type = field.kind === 'date' ? 'date' : field.kind === 'url' ? 'url' : 'text';
      input.autocomplete = 'off';
      input.spellcheck = false;
      control = input;
    }
    control.id = id;
    control.value = field.key === TITLE ? title : current[field.key] ?? '';
    control.dataset.initial = control.value;
    control.dataset.key = field.key;
    controls.push(control);
    root.append(label, control);
  }
  root.append(note);
  parent.append(root);

  const keyOf = (element: EventTarget | null) =>
    element instanceof HTMLElement && root.contains(element) ? element.dataset.key ?? null : null;
  const dirty = () => controls.filter(control => control.value !== control.dataset.initial);
  function mark(control: Control, message: string) {
    control.setAttribute('aria-invalid', 'true');
    control.setAttribute('aria-description', message);
    control.title = message;
    note.textContent = message;
  }
  function clear(control: Control) {
    control.removeAttribute('aria-invalid');
    control.removeAttribute('aria-description');
    control.title = '';
    note.textContent = '';
  }

  function commit(field: string | null): Outcome {
    const changed = dirty();
    if (!changed.length) return 'none';
    const values: Record<string, string> = {};
    for (const control of controls) {
      const value = control.value.trim();
      // the header is one line, and `|` and `]` end its fields
      if (control.dataset.key !== TITLE && /[|\]]/.test(value)) {
        mark(control, ko ? '| 와 ] 는 쓸 수 없습니다.' : 'This cannot hold | or ].');
        return 'invalid';
      }
      values[control.dataset.key!] = value;
    }
    const { [TITLE]: nextTitle = '', ...metaValues } = values;
    const nextMeta = writeMeta(meta, metaValues, fields.map(field => field.key));
    // the header is checked alone, so that a body being typed does not hold it back
    const parsed = parseRich(kind, '', nextMeta, nextTitle);
    if ('warning' in parsed) {
      const link = controls.find(control => control.dataset.key === 'url');
      if (link && parsed.warning.includes('.url')) mark(link, t('editor.bookmarkUrlInvalid'));
      else mark(changed[0]!, parsed.warning);
      return 'invalid';
    }
    if (nextTitle === title && nextMeta === meta) return 'none';
    state.field = field;
    host.write({ title: nextTitle || null, meta: nextMeta || null });
    return 'wrote';
  }

  // A choice cannot keep the focus where it is, so the commit the focus leaving would make waits for the choice, which
  // writes the typing with it (as in the data table)
  let choosing = false;
  root.addEventListener('mousedown', event => {
    choosing = event.target instanceof HTMLSelectElement;
  });
  root.addEventListener('input', event => {
    const control = event.target as Control;
    if (control.getAttribute('aria-invalid')) clear(control);
  });
  root.addEventListener('change', event => {
    if (dead || !(event.target instanceof HTMLSelectElement)) return;
    choosing = false;
    commit(keyOf(event.target));
  });
  root.addEventListener('focusin', event => {
    if (!dead) state.field = keyOf(event.target);
  });
  root.addEventListener('focusout', event => {
    if (dead) return;
    const to = keyOf((event as FocusEvent).relatedTarget);
    state.field = to;
    if (choosing) {
      choosing = false;
      return;
    }
    commit(to);
  });
  root.addEventListener('keydown', event => {
    const control = event.target;
    if (!(control instanceof HTMLInputElement) && !(control instanceof HTMLSelectElement)) return;
    if (event.key === 'Escape' && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      host.close();
    } else if (event.key === 'Enter' && control instanceof HTMLInputElement && !event.isComposing && event.keyCode !== 229) {
      event.preventDefault();
      if (commit(keyOf(control)) === 'none') control.select();
    } else if ((event.metaKey || event.ctrlKey) && !event.altKey && !dirty().length) {
      const key = event.key.toLowerCase();
      if (key === 'z' || key === 'y') {
        event.preventDefault();
        if (key === 'y' || event.shiftKey) host.redo();
        else host.undo();
      }
    }
  });
  // The person's typing and the clipboard are the form's: nothing of it reaches the editor around it
  for (const type of KEY_EVENTS) root.addEventListener(type, event => event.stopPropagation());

  const focused = controls.find(control => control.dataset.key === state.field);
  focused?.focus();
  if (focused instanceof HTMLInputElement && focused.type === 'text') focused.select();
  return {
    // writes what was typed; 'invalid' means a field was marked and nothing was written
    flush: (): Outcome => commit(state.field),
    dispose() {
      dead = true;
    },
  };
}
