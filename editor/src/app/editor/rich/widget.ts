import type { Editor } from '@tiptap/core';
import {
  canonicalRich, parseRich, type WidgetBlock, type WidgetComponent, type WidgetValue,
} from '../../../core/richBlocks';
import { resolveLinkTarget } from '../../../core/search';
import { getHost } from '../../../host/EditorHost';
import { getMirror, subscribeMirror } from '../../../host/mirror';
import { runPageButton } from '../Button';
import { readWikiLink } from './bound';
import { add, metric, pageLink, pick } from './cards';
import { renderChart } from './chart';
import { KEY_EVENTS } from './dataTable';
import { mountIcon, widgetIcons } from './widgetIcons';
import './widget.css';

// A `ui` block: labelled native controls over the block's own `data`. What a person changes is shown at once, with every
// calculation and the summary worked out by the core, and written into the block's text as one step that can be undone.
// Nothing here runs or fetches what the page says: text is only ever text, and a button does its actions when pressed.

// What outlives a redraw. `draft` holds changes not yet written, by the JSON Pointer they go to, and `held` what a person
// typed that the block does not take: it stays in its field, and no button runs, until it is corrected. `running` is the
// button at work and `touched` the pointers changed since it was pressed; `finish` hands the drawn widget what that
// button leaves in the data, null when it failed. `tabs` is the open tab of each Tabs component, and `focus` the component
// that had the focus when it was taken away.
export type WidgetState = {
  draft: Map<string, WidgetValue>;
  held: Map<string, { value?: WidgetValue; message: string }>;
  touched: Set<string>;
  running: string | null;
  finish?: (changes: Map<string, WidgetValue> | null) => void;
  tabs: Map<string, number>;
  focus: string | null;
};

export type WidgetHost = {
  // the text the block has now
  text(): string;
  // writes the block's text; the change comes back through `update` before this returns
  write(text: string): void;
  // the position after the block
  end(): number | undefined;
};

type Options = { editor: Editor; ko: boolean; state: WidgetState; host: WidgetHost };
export type Widget = {
  // takes the block another write left; false when its components changed and it must be drawn again
  update(next: WidgetBlock): boolean;
  // writes what was changed and not yet written
  flush(): void;
  dispose(): void;
};
type Kind<K extends WidgetComponent['component']> = Extract<WidgetComponent, { component: K }>;
type Control = HTMLInputElement | HTMLTextAreaElement;

// a pause in typing long enough to write what was typed, and the shorter one that ends a move of a slider
const TYPING_PAUSE = 700;
const SLIDER_PAUSE = 300;

const JUSTIFY = {
  start: 'flex-start', center: 'center', end: 'flex-end', stretch: 'stretch',
  spaceBetween: 'space-between', spaceAround: 'space-around', spaceEvenly: 'space-evenly',
} as const;

const unescape = (key: string) => key.replaceAll('~1', '/').replaceAll('~0', '~');
const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);

// The part of a block its controls are drawn from. The normal text of a block orders its keys anew, which changes nothing
// a control shows.
function structureOf(block: WidgetBlock): string {
  return JSON.stringify([block.title, block.components], (_key, value: unknown) =>
    typeof value === 'object' && value !== null && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => a < b ? -1 : 1)) : value);
}

// `data` with the value at a JSON Pointer replaced; what is not on the way to it is shared, and a place that is not there
// is not made
function put(data: unknown, keys: string[], value: WidgetValue): unknown {
  const [key, ...rest] = keys;
  if (key === undefined) return value;
  if (typeof data !== 'object' || data === null || !Object.hasOwn(data, key)) return data;
  const copy = (Array.isArray(data) ? [...data] : { ...data }) as Record<string, unknown>;
  copy[key] = put(copy[key], rest, value);
  return copy;
}

function withDraft(block: WidgetBlock, draft: WidgetState['draft']): Record<string, unknown> {
  let data: unknown = block.data;
  for (const [pointer, value] of draft) data = put(data, pointer.slice(1).split('/').map(unescape), value);
  return data as Record<string, unknown>;
}

let widgets = 0;

// Draws the block into `target`. `dispose` must run before its elements are removed, so that their blur is not taken for
// the end of an edit.
export function mountWidget(target: HTMLElement, initial: WidgetBlock, { editor, ko, state, host }: Options): Widget {
  const name = `rich-widget-${++widgets}`;
  const byId = new Map(initial.components.map(component => [component.id, component]));
  const structure = structureOf(initial);
  const formatter = new Intl.NumberFormat(ko ? 'ko-KR' : 'en-US', { maximumFractionDigits: 6 });
  // `block` is what the page holds, `shown` the same block with the draft in it
  let block = initial;
  let shown = initial;
  let editable = editor.isEditable;
  let dead = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const refreshers: (() => void)[] = [];
  const cleanups: (() => void)[] = [];
  // the pointers of the fields typed in, whose content is worth keeping when the block refuses it
  const typed = new Set<string>();

  const card = document.createElement('div');
  card.className = 'rich-card rich-widget';
  card.setAttribute('role', 'group');
  const heading = add(card, 'div', 'title', initial.title);
  heading.id = `${name}-title`;
  card.setAttribute('aria-labelledby', heading.id);

  const valuesOf = (id: string) => shown.values[id] ?? {};
  function numberText(value: number) {
    // a negative zero reads as a zero
    return formatter.format(value || 0);
  }
  // a value as people read it; `empty` stands for one that is not there
  function words(value: WidgetValue | undefined, empty = ''): string {
    if (value === null || value === undefined) return empty;
    if (typeof value === 'number') return numberText(value);
    if (typeof value === 'boolean') return value ? pick(ko, 'Yes', '예') : pick(ko, 'No', '아니요');
    return Array.isArray(value) ? value.join(', ') : value;
  }

  function refresh() {
    editable = editor.isEditable;
    for (const run of refreshers) run();
  }

  // The text of the block with these changes, or null when the block does not allow them
  function textWith(changes: WidgetState['draft']): string | null {
    return canonicalRich({ ...block, data: withDraft(block, changes), values: {} });
  }

  // The block with the draft in it as the core reads it, or null when the block does not allow a value of the draft
  function preview(): WidgetBlock | null {
    if (!state.draft.size) return block;
    const text = textWith(state.draft);
    const parsed = text === null ? null : parseRich('ui', text);
    return parsed && 'block' in parsed && parsed.block.kind === 'ui' ? parsed.block : null;
  }

  function unavailable(id: string): string {
    return (!ko && valuesOf(id).unavailable) || pick(ko, 'This button cannot be used with the current values.', '현재 값으로는 이 버튼을 쓸 수 없습니다.');
  }
  const refusal = pick(ko, 'This value cannot be saved here.', '이 값은 저장할 수 없습니다.');

  // Takes the draft into the block another write left. What the block no longer allows leaves the draft, and stays in its
  // field when a person typed it.
  function settle() {
    let next = preview();
    if (!next) {
      const draft = [...state.draft];
      state.draft.clear();
      next = block;
      for (const [pointer, value] of draft) {
        state.draft.set(pointer, value);
        const taken = preview();
        if (taken) next = taken;
        else {
          state.draft.delete(pointer);
          if (typed.has(pointer)) state.held.set(pointer, { value, message: refusal });
          note.textContent = refusal;
        }
      }
    }
    shown = next;
    refresh();
  }

  // Shows a change without writing it; false when the block does not allow it, and then nothing changes
  function edit(pointer: string, value: WidgetValue): boolean {
    const before = state.draft.get(pointer);
    state.draft.set(pointer, value);
    const next = preview();
    if (!next) {
      if (before === undefined) state.draft.delete(pointer);
      else state.draft.set(pointer, before);
      note.textContent = refusal;
      return false;
    }
    note.textContent = '';
    state.held.delete(pointer);
    state.touched.add(pointer);
    shown = next;
    refresh();
    return true;
  }

  function later(pause: number) {
    clearTimeout(timer);
    timer = setTimeout(commit, pause);
  }

  // Writes the draft; false when it could not be written, and then it stays a draft
  function commit(): boolean {
    clearTimeout(timer);
    if (dead || !state.draft.size) return true;
    const data = withDraft(block, state.draft);
    // controls that end where they started leave the text as it was written
    if (!same(data, block.data)) {
      const text = textWith(state.draft);
      if (text === null) {
        settle();
        return false;
      }
      const draft = [...state.draft];
      state.draft.clear();
      if (editor.isEditable && text !== host.text()) host.write(text);
      if (text !== host.text()) {
        for (const [pointer, value] of draft) state.draft.set(pointer, value);
        note.textContent = pick(ko, 'This page cannot be changed now. What you entered is not saved yet.', '지금은 페이지를 바꿀 수 없습니다. 입력한 내용은 아직 저장되지 않았습니다.');
        return false;
      }
    }
    state.draft.clear();
    shown = block;
    refresh();
    return true;
  }

  function discard() {
    clearTimeout(timer);
    state.draft.clear();
    state.held.clear();
    shown = block;
    note.textContent = '';
    refresh();
  }

  // ---- parts ----

  function icon(parent: HTMLElement, component: Kind<'Icon'>, label: boolean) {
    const [drawing, en, kor] = widgetIcons[component.name];
    const holder = add(parent, 'span', 'icon');
    cleanups.push(mountIcon(holder, drawing));
    if (label) {
      holder.setAttribute('role', 'img');
      holder.setAttribute('aria-label', pick(ko, en, kor));
    }
    return holder;
  }

  function text(parent: HTMLElement, component: Kind<'Text'>, tag: 'p' | 'span') {
    const holder = add(parent, tag, 'text');
    if (component.variant) holder.dataset.variant = component.variant;
    const bound = typeof component.text === 'object';
    // an answer a button gives is read out; a button's own label is not
    if (bound && tag === 'p') holder.setAttribute('aria-live', 'polite');
    const empty = typeof component.text === 'object' && '@call' in component.text ? '–' : '';
    refreshers.push(() => {
      const next = words(valuesOf(component.id).text, empty);
      if (holder.textContent !== next) holder.textContent = next;
    });
    return holder;
  }

  // Keeps a label current. A label left out or empty takes no room, and `fallback` names the control instead.
  function labelled(component: WidgetComponent, label: HTMLElement, control: HTMLElement, fallback: string) {
    refreshers.push(() => {
      const value = words(valuesOf(component.id).label);
      if (label.textContent !== value) label.textContent = value;
      label.hidden = !value;
      if (value) control.removeAttribute('aria-label');
      else control.setAttribute('aria-label', fallback);
    });
  }

  function mark(control: Control, message: string) {
    control.setAttribute('aria-invalid', 'true');
    control.title = message;
  }

  // A field a person types in: a text, a number, or a date and time. What is typed shows in the calculations at once and
  // is written after a pause, on Return and when the focus leaves.
  function field(parent: HTMLElement, component: Kind<'TextField' | 'DateTimeInput'>) {
    const wrap = add(parent, 'div', 'input');
    const label = add(wrap, 'label', 'label');
    const variant = component.component === 'TextField' ? component.variant ?? 'shortText' : 'date';
    const control: Control = add(wrap, variant === 'longText' ? 'textarea' : 'input', 'control');
    control.id = label.htmlFor = `${name}-${component.id}`;
    control.dataset.widgetId = component.id;
    control.autocomplete = 'off';
    if (control instanceof HTMLTextAreaElement) control.rows = 3;
    else if (component.component === 'DateTimeInput') {
      control.type = component.enableDate && component.enableTime ? 'datetime-local' : component.enableTime ? 'time' : 'date';
      control.min = component.min ?? '';
      control.max = component.max ?? '';
    } else if (variant === 'number') {
      // a number field keeps the minus sign on a phone's keyboard, which `inputmode=decimal` takes away
      control.type = 'number';
      control.step = 'any';
    } else control.type = 'text';
    labelled(component, label, control, component.component === 'DateTimeInput' ? pick(ko, 'Date', '날짜') : pick(ko, 'Text', '텍스트'));

    const pointer = component.value['@path'];
    typed.add(pointer);
    // the value the control stands for: only another one is put in it, so that `12.` typed on the way to `12.5` stays
    let last: WidgetValue | undefined;
    // undefined while the control holds something that is not a number or a date yet
    function read(): WidgetValue | undefined {
      if (control.validity?.badInput) return undefined;
      if (variant !== 'number') return control.value;
      const value = Number(control.value);
      return control.value.trim() === '' ? null : Number.isFinite(value) ? value : undefined;
    }
    function clear() {
      control.removeAttribute('aria-invalid');
      control.title = '';
    }
    control.addEventListener('input', () => {
      const value = read();
      if (value === undefined || (same(value, last) && !state.held.has(pointer))) return;
      last = value;
      if (edit(pointer, value)) later(TYPING_PAUSE);
      else {
        state.held.set(pointer, { value, message: refusal });
        mark(control, refusal);
      }
    });
    function done() {
      if (read() === undefined) {
        const message = variant === 'number' ? pick(ko, 'Enter a number.', '숫자를 입력하세요.') : pick(ko, 'Enter a complete date.', '날짜를 끝까지 입력하세요.');
        state.held.set(pointer, { message });
        note.textContent = message;
        mark(control, message);
      } else if (state.held.get(pointer)?.value === undefined && state.held.delete(pointer)) {
        // back at the value it had before something that was not a number or a date was typed
        note.textContent = '';
        clear();
      }
      commit();
    }
    control.addEventListener('focusout', () => { if (!dead) done(); });
    control.addEventListener('keydown', event => {
      if (!(event instanceof KeyboardEvent) || event.key !== 'Enter' || event.isComposing || event.keyCode === 229 || variant === 'longText') return;
      event.preventDefault();
      done();
    });
    refreshers.push(() => {
      const values = valuesOf(component.id);
      control.disabled = !editable;
      if (component.component === 'TextField') control.placeholder = words(values.placeholder);
      const held = state.held.get(pointer);
      if (held) mark(control, held.message);
      else clear();
      const value = held ? held.value : values.value ?? null;
      if (value === undefined || (last !== undefined && same(value ?? '', last ?? ''))) return;
      last = value;
      control.value = value === null ? '' : String(value);
    });
  }

  function checkBox(parent: HTMLElement, component: Kind<'CheckBox'>) {
    const wrap = add(parent, 'label', 'choice');
    const control = add(wrap, 'input', 'check');
    control.type = 'checkbox';
    control.dataset.widgetId = component.id;
    labelled(component, add(wrap, 'span', 'choice-text'), control, pick(ko, 'Checkbox', '체크박스'));
    control.addEventListener('change', () => {
      if (edit(component.value['@path'], control.checked)) commit();
      else control.checked = !control.checked;
    });
    refreshers.push(() => {
      control.disabled = !editable;
      control.checked = valuesOf(component.id).value === true;
    });
  }

  function choicePicker(parent: HTMLElement, component: Kind<'ChoicePicker'>) {
    const many = component.variant === 'multipleSelection';
    const set = add(parent, 'fieldset', 'choices');
    if (!many) set.setAttribute('role', 'radiogroup');
    labelled(component, add(set, 'legend', 'label'), set, pick(ko, 'Choices', '선택 항목'));
    const list = add(set, 'div', 'choice-list');
    const controls = component.options.map((option, index) => {
      const wrap = add(list, 'label', 'choice');
      const control = add(wrap, 'input', 'check');
      control.type = many ? 'checkbox' : 'radio';
      control.name = `${name}-${component.id}`;
      control.value = option.value;
      control.dataset.widgetId = `${component.id}:${index}`;
      add(wrap, 'span', 'choice-text', option.label);
      return control;
    });
    function show() {
      const value = valuesOf(component.id).value;
      for (const control of controls) {
        control.disabled = !editable;
        control.checked = Array.isArray(value) && value.includes(control.value);
      }
    }
    set.addEventListener('change', () => {
      if (edit(component.value['@path'], controls.filter(control => control.checked).map(control => control.value))) commit();
      else show();
    });
    refreshers.push(show);
  }

  function slider(parent: HTMLElement, component: Kind<'Slider'>) {
    const wrap = add(parent, 'div', 'input');
    const head = add(wrap, 'div', 'slider-head');
    const label = add(head, 'label', 'label');
    const amount = add(head, 'output', 'amount');
    const control = add(wrap, 'input', 'slider');
    control.type = 'range';
    control.id = label.htmlFor = `${name}-${component.id}`;
    amount.setAttribute('for', control.id);
    // the control says its value itself
    amount.setAttribute('aria-live', 'off');
    control.dataset.widgetId = component.id;
    const min = component.min ?? 0;
    control.min = String(min);
    control.max = String(component.max);
    control.step = String(initial.values[component.id]?.step ?? 1);
    labelled(component, label, control, pick(ko, 'Slider', '슬라이더'));
    let last: WidgetValue | undefined;
    control.addEventListener('input', () => {
      clearTimeout(timer);
      const value = Number(control.value);
      const before = last;
      last = value;
      if (!edit(component.value['@path'], value)) last = before;
    });
    control.addEventListener('change', () => later(SLIDER_PAUSE));
    control.addEventListener('focusout', commit);
    refreshers.push(() => {
      const value = valuesOf(component.id).value ?? null;
      control.disabled = !editable;
      amount.textContent = words(value, '–');
      control.setAttribute('aria-valuetext', value === null ? pick(ko, 'Empty', '비어 있음') : words(value));
      if (last !== undefined && same(value, last)) return;
      last = value;
      // a value outside the slider stands at its nearer end; the text beside it says the value
      control.value = String(typeof value === 'number' ? Math.min(Math.max(value, min), component.max) : min);
    });
  }

  async function press(component: Kind<'Button'>) {
    // One button at a time: what a second one would do depends on what the first leaves.
    if (state.running !== null) return;
    const [held] = state.held.values();
    if (held) {
      note.textContent = held.message;
      return;
    }
    if (!commit()) return;
    const { actions } = valuesOf(component.id);
    const changes = new Map<string, WidgetValue>();
    for (const action of actions ?? []) {
      if (action.do === 'setData') for (const [pointer, value] of Object.entries(action.values)) changes.set(pointer, value);
    }
    // Nothing outside the block changes unless the block can take what the button writes in it: a press that added a page
    // and could not empty its form would add the page again.
    if (!actions || (changes.size && textWith(changes) === null)) {
      note.textContent = unavailable(component.id);
      return;
    }
    note.textContent = '';
    const ask = actions.find(action => action.do === 'agent');
    if (ask) {
      getHost().askAgent(ask.prompt, ask.context ?? {});
      return;
    }
    state.touched.clear();
    const outside = actions.filter(action => action.do !== 'setData');
    if (outside.length) {
      state.running = component.id;
      refresh();
      const result = await runPageButton({ label: initial.title, actions: outside }, editor, title => resolveLinkTarget(getMirror(), title), host.end);
      state.running = null;
      if (!result.ok) getHost().toast(result.error, { tone: 'error' });
      // the widget may have been drawn again since
      state.finish?.(result.ok ? changes : null);
    } else finish(changes);
  }

  function finish(changes: Map<string, WidgetValue> | null) {
    if (changes) {
      const before = new Map(state.draft);
      // what a person changed while the button was at work is newer than what the button writes
      for (const [pointer, value] of changes) if (!state.touched.has(pointer)) state.draft.set(pointer, value);
      if (preview()) commit();
      else {
        state.draft = before;
        note.textContent = pick(ko, 'The button did its work, but this form could not be updated.', '버튼은 실행됐지만 이 양식을 바꾸지 못했습니다.');
      }
    }
    refresh();
  }

  function button(parent: HTMLElement, component: Kind<'Button'>) {
    const control = add(parent, 'button', 'press');
    control.classList.add('button');
    if (component.variant === 'primary') control.classList.add('primary');
    control.dataset.variant = component.variant ?? 'default';
    control.type = 'button';
    control.dataset.widgetId = component.id;
    const child = byId.get(component.child);
    if (child?.component === 'Icon') {
      icon(control, child, false);
      control.title = pick(ko, widgetIcons[child.name][1], widgetIcons[child.name][2]);
      control.setAttribute('aria-label', control.title);
    } else if (child?.component === 'Text') text(control, child, 'span');
    control.addEventListener('click', () => { void press(component); });
    refreshers.push(() => {
      // a page that cannot be changed can still open another one
      const { actions } = valuesOf(component.id);
      control.disabled = !editable && !actions?.every(action => action.do === 'open' || action.do === 'agent');
      control.setAttribute('aria-busy', String(state.running === component.id));
      // a button that cannot be pressed now keeps the focus and says why
      control.setAttribute('aria-disabled', String(!actions));
      if (actions) control.removeAttribute('aria-description');
      else control.setAttribute('aria-description', unavailable(component.id));
    });
  }

  function tabs(parent: HTMLElement, component: Kind<'Tabs'>) {
    const wrap = add(parent, 'div', 'tabs');
    const list = add(wrap, 'div', 'tab-list');
    list.setAttribute('role', 'tablist');
    const panels: HTMLElement[] = [];
    const buttons = component.tabs.map((tab, index) => {
      const control = add(list, 'button', 'tab', tab.title);
      control.type = 'button';
      control.id = `${name}-${component.id}-tab-${index}`;
      control.dataset.widgetId = `${component.id}:${index}`;
      control.setAttribute('role', 'tab');
      control.addEventListener('click', () => select(index));
      const panel = add(wrap, 'div', 'tab-panel');
      panel.id = `${name}-${component.id}-panel-${index}`;
      panel.setAttribute('role', 'tabpanel');
      panel.setAttribute('aria-labelledby', control.id);
      control.setAttribute('aria-controls', panel.id);
      panels.push(panel);
      build(panel, tab.child);
      return control;
    });
    function show(index: number) {
      buttons.forEach((control, at) => {
        control.setAttribute('aria-selected', String(at === index));
        control.tabIndex = at === index ? 0 : -1;
        panels[at]!.hidden = at !== index;
      });
    }
    function select(index: number) {
      state.tabs.set(component.id, index);
      show(index);
      // a chart in a panel that was closed is drawn now that it has a width
      refresh();
    }
    list.addEventListener('keydown', event => {
      const at = buttons.indexOf(event.target as HTMLButtonElement);
      const next = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: buttons.length - 1 }[event.key];
      if (at < 0 || next === undefined) return;
      event.preventDefault();
      const index = (next + buttons.length) % buttons.length;
      select(index);
      buttons[index]!.focus();
    });
    show(Math.min(state.tabs.get(component.id) ?? 0, buttons.length - 1));
  }

  function stat(parent: HTMLElement, component: Kind<'Stat'>) {
    const cell = add(parent, 'div', 'metric');
    let last: unknown;
    refreshers.push(() => {
      const values = valuesOf(component.id);
      if (last && same(values, last)) return;
      last = values;
      cell.replaceChildren();
      metric(cell, {
        label: words(values.label), unit: component.unit, note: words(values.note) || undefined, good: component.good,
        delta: typeof values.delta === 'number' ? values.delta : undefined,
      }, words(values.value, '–'), numberText);
    });
  }

  function link(parent: HTMLElement, component: Kind<'Link'>) {
    const holder = add(parent, 'div', 'link');
    let last: unknown;
    refreshers.push(() => {
      const caption = words(valuesOf(component.id).text);
      const { id } = readWikiLink(component.page);
      const next = [caption, id, id && getMirror().pages[id]?.title];
      if (last && same(next, last)) return;
      last = next;
      holder.replaceChildren();
      pageLink(holder, component.page, ko, caption);
    });
  }

  function chart(parent: HTMLElement, component: Kind<'Chart'>) {
    const holder = add(parent, 'div', 'plot');
    let last: unknown;
    let stop: (() => void) | undefined;
    cleanups.push(() => stop?.());
    refreshers.push(() => {
      const next = valuesOf(component.id).chart ?? null;
      if (holder.closest('.rich-tab-panel[hidden]') || (last !== undefined && same(next, last))) return;
      last = next;
      stop?.();
      stop = undefined;
      holder.replaceChildren();
      if (next) stop = renderChart(holder, next, editor, ko);
      else {
        delete holder.dataset.warning;
        add(holder, 'div', 'label', pick(ko, 'There is nothing to chart yet.', '차트로 그릴 값이 없습니다.'));
      }
    });
  }

  function group(parent: HTMLElement, component: Kind<'Row' | 'Column' | 'List'>) {
    const holder = add(parent, 'div', component.component === 'List' ? 'list' : component.component === 'Row' ? 'row' : 'column');
    if (component.align) holder.style.alignItems = JUSTIFY[component.align];
    const list = component.component === 'List';
    if (list) {
      holder.setAttribute('role', 'list');
      holder.dataset.direction = component.direction ?? 'vertical';
      // a list that scrolls sideways can be scrolled with a keyboard
      if (component.direction === 'horizontal') holder.tabIndex = 0;
    } else if (component.justify) {
      holder.style.justifyContent = JUSTIFY[component.justify];
      holder.dataset.justify = component.justify;
    }
    for (const id of component.children) {
      const slot = add(holder, 'div', 'slot');
      if (list) slot.setAttribute('role', 'listitem');
      const child = byId.get(id);
      if (child?.weight !== undefined && component.component === 'Row') {
        slot.style.flex = `${child.weight} 1 0`;
        slot.dataset.weight = '';
      }
      if (child) slot.dataset.component = child.component;
      build(slot, id);
    }
  }

  function build(parent: HTMLElement, id: string): void {
    const component = byId.get(id);
    switch (component?.component) {
      case 'Text': text(parent, component, 'p'); break;
      case 'Icon': icon(parent, component, true); break;
      case 'Divider': {
        const axis = component.axis ?? 'horizontal';
        const line = add(parent, 'div', 'divider');
        line.setAttribute('role', 'separator');
        line.setAttribute('aria-orientation', axis);
        break;
      }
      case 'Row': case 'Column': case 'List': group(parent, component); break;
      case 'Card': build(add(parent, 'div', 'inset'), component.child); break;
      case 'Tabs': tabs(parent, component); break;
      case 'Button': button(parent, component); break;
      case 'Stat': stat(parent, component); break;
      case 'Link': link(parent, component); break;
      case 'Chart': chart(parent, component); break;
      case 'TextField': case 'DateTimeInput': field(parent, component); break;
      case 'CheckBox': checkBox(parent, component); break;
      case 'ChoicePicker': choicePicker(parent, component); break;
      case 'Slider': slider(parent, component); break;
    }
  }

  build(card, 'root');
  const note = add(card, 'div', 'grid-note');
  note.setAttribute('role', 'status');

  card.addEventListener('keydown', event => {
    if (event.key === 'Escape' && (state.draft.size || state.held.size) && !event.isComposing) {
      event.preventDefault();
      discard();
    } else if ((event.metaKey || event.ctrlKey) && !event.altKey && !state.draft.size && !state.held.size) {
      // with nothing typed since the last write, undo is the page's: it takes back the write
      const key = event.key.toLowerCase();
      if (key !== 'z' && key !== 'y') return;
      event.preventDefault();
      if (key === 'y' || event.shiftKey) editor.commands.redo();
      else editor.commands.undo();
    }
  });
  // typing and the clipboard are the widget's: nothing of it reaches the editor around it
  for (const type of KEY_EVENTS) card.addEventListener(type, event => event.stopPropagation());

  target.replaceChildren(card);
  // a field that is no longer there keeps nothing
  for (const pointer of state.held.keys()) if (!typed.has(pointer)) state.held.delete(pointer);
  settle();
  state.finish = finish;
  if (state.draft.size) later(TYPING_PAUSE);
  if (state.focus !== null) {
    card.querySelector<HTMLElement>(`[data-widget-id="${state.focus}"]`)?.focus();
    state.focus = null;
  }

  const onUpdate = () => {
    if (editor.isEditable === editable) return;
    refresh();
    if (editable && state.draft.size) later(TYPING_PAUSE);
  };
  editor.on('update', onUpdate);
  cleanups.push(() => editor.off('update', onUpdate));
  if (initial.components.some(component => component.component === 'Link')) cleanups.push(subscribeMirror(refresh));

  return {
    update(next) {
      if (structureOf(next) !== structure) return false;
      block = next;
      settle();
      return true;
    },
    flush: () => { commit(); },
    dispose() {
      const active = document.activeElement;
      state.focus = active instanceof HTMLElement && card.contains(active) ? active.dataset.widgetId ?? null : null;
      dead = true;
      state.finish = undefined;
      clearTimeout(timer);
      for (const stop of cleanups) stop();
    },
  };
}
