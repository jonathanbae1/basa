import { dateKey } from '../../../core/daily';
import type { ChartBlock, RichBlock, WidgetBlock } from '../../../core/richBlocks';
import { getHost } from '../../../host/EditorHost';
import { getMirror, subscribeMirror } from '../../../host/mirror';
import { openPage } from '../../../host/router';
import { calcText, readWikiLink, timelineEvents } from './bound';
import './cards.css';

type Card = Exclude<RichBlock, ChartBlock | WidgetBlock>;
type Kind<K extends Card['kind']> = Extract<Card, { kind: K }>;

export const pick = (ko: boolean, en: string, kor: string) => ko ? kor : en;

export function add<K extends keyof HTMLElementTagNameMap>(parent: HTMLElement, tag: K, name: string, text?: string) {
  const node = document.createElement(tag);
  node.className = `rich-${name}`;
  if (text !== undefined) node.textContent = text;
  parent.append(node);
  return node;
}

function action(parent: HTMLElement, label: string, run: () => void) {
  const button = add(parent, 'button', 'action', label);
  button.type = 'button';
  button.onclick = event => {
    event.stopPropagation();
    run();
  };
  return button;
}

// A wiki link (`[[Page|alias]]`, `[[Page#heading]]`) as a link that opens the page it names; a name that matches no
// page stays plain text.
export function pageLink(parent: HTMLElement, value: string, ko: boolean, text = '') {
  const { link, id } = readWikiLink(value);
  const label = text || link.alias || (id ? getMirror().pages[id]?.title : '') || link.target;
  if (!id) {
    const missing = add(parent, 'span', 'label', label);
    missing.title = pick(ko, 'No page has this name.', '이 이름의 페이지가 없습니다.');
    return missing;
  }
  const button = action(parent, label, () => openPage(id, null, link.anchor));
  button.setAttribute('role', 'link');
  return button;
}

type Metric = { label: string; unit?: string; delta?: number; good?: 'up' | 'down'; note?: string };

// One number that matters, with its label above it and its change and note under it; the result is the number's element.
export function metric(cell: HTMLElement, item: Metric, text: string, format: (value: number) => string = String) {
  add(cell, 'div', 'label', item.label);
  const number = add(cell, 'div', 'number', text);
  if (item.unit) add(number, 'span', 'unit', item.unit);
  if (item.delta != null) {
    const delta = add(cell, 'div', 'delta', `${item.delta > 0 ? '+' : ''}${format(item.delta)}`);
    delta.dataset.tone = !item.good || item.delta === 0 ? 'none' : (item.delta > 0) === (item.good === 'up') ? 'good' : 'bad';
  }
  if (item.note) add(cell, 'div', 'note', item.note);
  return number;
}

function sourceUrl(value: string): URL | null {
  if (!/^https?:\/\//i.test(value)) return null;
  try {
    return new URL(value);
  } catch {
    return null;
  }
}

// The names of a status card's states, a timeline item's states and a source's confidence, in English and Korean; the
// forms and tables that set them use the same names
export const states: Record<Kind<'status'>['state'], [string, string]> = {
  'on track': ['On track', '순조롭게 진행 중'],
  'at risk': ['At risk', '주의 필요'],
  blocked: ['Blocked', '진행 불가'],
  paused: ['Paused', '일시 중지'],
  done: ['Done', '완료'],
};

export const itemStates: Record<'done' | 'planned' | 'at risk' | 'blocked', [string, string]> = { done: ['Done', '완료'], planned: ['Planned', '예정'], 'at risk': states['at risk'], blocked: states.blocked };
export const confidences: Record<'low' | 'medium' | 'high', [string, string]> = { low: ['Low', '낮음'], medium: ['Medium', '보통'], high: ['High', '높음'] };

// The first and the last day a timeline date covers; a month runs to its last day (`-31` sorts after every real day).
function span(date: string): [string, string] {
  const [start = date, end = start] = date.split('..');
  const day = (value: string, edge: string) => value.length === 7 ? `${value}-${edge}` : value;
  return [day(start, '01'), day(end, '31')];
}

type TimelineEvent = { date: string; label: string; detail?: string; state?: keyof typeof itemStates; link?: string; page?: string };

function timeline(card: HTMLElement, items: readonly TimelineEvent[], ko: boolean) {
  const today = dateKey(new Date());
  const list = add(card, 'div', 'timeline');
  list.role = 'list';
  for (const item of items) {
    const row = add(list, 'div', 'event');
    row.role = 'listitem';
    const [start, end] = span(item.date);
    const when = end < today ? 'past' : start > today ? 'planned' : start === end ? 'today' : 'now';
    row.dataset.when = when;
    if (item.state) row.dataset.state = item.state;
    const phase = item.state ? itemStates[item.state][ko ? 1 : 0]
      : ko ? { past: '지난 일정', today: '오늘', planned: '예정', now: '진행 중' }[when] : when === 'now' ? 'ongoing' : when;
    add(row, 'time', 'label', `${item.date} · ${phase}`).dateTime = start;
    const page = item.page;
    if (page) action(row, item.label, () => openPage(page)).setAttribute('role', 'link');
    else add(row, 'div', 'title', item.label);
    if (item.detail) add(row, 'div', 'detail', item.detail);
    if (item.link) pageLink(row, item.link, ko);
  }
}

function compare(card: HTMLElement, block: Kind<'compare'>, ko: boolean) {
  const wrap = add(card, 'div', 'compare');
  const grid = add(wrap, 'div', 'options');
  grid.style.setProperty('--options', String(block.options.length));
  grid.dataset.count = String(block.options.length);
  const counts = new Map<string, number>();
  for (const { facts } of block.options) for (const key of Object.keys(facts ?? {})) counts.set(key, (counts.get(key) ?? 0) + 1);
  const shared = [...counts].filter(([, count]) => count > 1).map(([key]) => key);
  for (const option of block.options) {
    const column = add(grid, 'section', 'option');
    const chosen = option.name === block.pick;
    if (chosen) column.dataset.pick = 'true';
    const head = add(column, 'div', 'credit');
    add(head, 'span', 'title', option.name);
    if (chosen) add(head, 'span', 'badge', pick(ko, 'Pick', '선택'));
    if (option.summary) add(column, 'div', 'summary', option.summary);
    for (const [kind, label, texts] of [
      ['pro', pick(ko, 'Pros', '장점'), option.pros], ['con', pick(ko, 'Cons', '단점'), option.cons],
    ] as const) {
      if (!texts?.length) continue;
      add(column, 'div', 'label', label);
      const list = add(column, 'ul', 'points');
      list.dataset.kind = kind;
      for (const text of texts) add(list, 'li', 'point', text);
    }
    const own = Object.entries(option.facts ?? {}).filter(([key]) => !shared.includes(key));
    if (own.length) {
      const facts = add(column, 'dl', 'fields');
      for (const [key, value] of own) {
        const pair = add(facts, 'div', 'field');
        add(pair, 'dt', 'label', key);
        add(pair, 'dd', 'value', String(value));
      }
    }
  }
  if (shared.length) {
    const table = add(wrap, 'table', 'facts');
    const head = add(add(table, 'thead', 'facts-head'), 'tr', 'facts-row');
    add(head, 'td', 'label');
    for (const { name } of block.options) add(head, 'th', 'label', name).scope = 'col';
    const body = add(table, 'tbody', 'facts-body');
    for (const key of shared) {
      const row = add(body, 'tr', 'facts-row');
      add(row, 'th', 'label', key).scope = 'row';
      for (const { name, facts } of block.options) {
        const value = facts?.[key];
        const cell = add(row, 'td', 'value', value === undefined ? '—' : String(value));
        cell.dataset.option = name;
      }
    }
  }
  if (block.why) {
    const why = add(wrap, 'div', 'why');
    add(why, 'span', 'label', pick(ko, 'Why', '이유'));
    add(why, 'span', 'summary', block.why);
  }
}

function status(card: HTMLElement, block: Kind<'status'>, ko: boolean, body: Node | null) {
  const meta = add(card, 'div', 'meta');
  add(meta, 'span', 'badge', states[block.state][ko ? 1 : 0]).dataset.state = block.state;
  const labels = [
    [pick(ko, 'Owner', '담당'), block.owner, false], [pick(ko, 'Due', '기한'), block.due, true],
    [pick(ko, 'Updated', '갱신'), block.updated, true],
  ] as const;
  for (const [label, value, day] of labels) {
    if (!value) continue;
    const entry = add(meta, 'span', 'label', `${label} `);
    if (day) add(entry, 'time', 'stamp', value).dateTime = value;
    else entry.append(value);
  }
  if (block.fields.length) {
    const grid = add(card, 'dl', 'fields');
    for (const field of block.fields) {
      const pair = add(grid, 'div', 'field');
      if (field.label.trim().toLowerCase() === 'needs you') pair.classList.add('rich-needed');
      add(pair, 'dt', 'label', field.label);
      add(pair, 'dd', 'value', field.value);
    }
  }
  if (block.needs?.length) {
    const needs = add(card, 'div', 'needs');
    add(needs, 'div', 'label', pick(ko, 'Needs you', '확인이 필요합니다'));
    const list = add(needs, 'ul', 'chips');
    for (const text of block.needs) add(list, 'li', 'chip', text);
  }
  if (body) add(card, 'div', 'body').append(body.cloneNode(true));
}

// Draws `block` into `target` and keeps it current while it reads the vault: a database view, or a page a link names.
// `body` is the read-only content of a status block. The result stops that.
export function renderCard(target: HTMLElement, block: Card, ko: boolean, body: Node | null = null): () => void {
  function draw() {
    const card = document.createElement('div');
    card.className = 'rich-card';
    card.contentEditable = 'false';
    if (block.title) add(card, 'div', 'title', block.title);
    switch (block.kind) {
      case 'stats': {
        const grid = add(card, 'div', 'stats');
        for (const item of block.items) {
          const text = item.from ? calcText(item.from) : String(item.value);
          const number = metric(add(grid, 'div', 'metric'), item, text ?? '—');
          if (text === null) number.title = pick(ko, 'The database view is not available.', '데이터베이스 보기를 찾을 수 없습니다.');
        }
        break;
      }
      case 'timeline': {
        const items: readonly TimelineEvent[] | null = block.items ?? (block.from ? timelineEvents(block.from) : []);
        if (items?.length) timeline(card, items, ko);
        else add(card, 'div', 'detail', items
          ? pick(ko, 'The view has no rows with a date.', '날짜가 있는 행이 없습니다.')
          : pick(ko, 'The database view is not available.', '데이터베이스 보기를 찾을 수 없습니다.'));
        break;
      }
      case 'compare':
        compare(card, block, ko);
        break;
      case 'status':
        status(card, block, ko, body);
        break;
      case 'source': {
        if (block.quote) add(card, 'div', 'quote', block.quote);
        const meta = add(card, 'div', 'meta');
        if (block.sourceKind) add(meta, 'span', 'label', block.sourceKind);
        // Keep navigation in the host. No href for the web view to follow or prefetch.
        const url = sourceUrl(block.url);
        if (url) {
          const link = action(meta, url.host, () => getHost().openExternal(url.href));
          link.setAttribute('role', 'link');
          link.title = url.href;
        } else add(meta, 'span', 'label', block.url);
        if (block.read) {
          const read = add(meta, 'span', 'label', pick(ko, 'Read ', '읽은 날 '));
          add(read, 'time', 'stamp', block.read).dateTime = block.read;
        }
        if (block.confidence) {
          add(meta, 'span', 'badge', `${pick(ko, 'Confidence', '신뢰도')} ${confidences[block.confidence][ko ? 1 : 0]}`).dataset.confidence = block.confidence;
        }
        break;
      }
      case 'agent-run': {
        const header = add(card, 'div', 'credit');
        add(header, 'span', 'label', pick(ko, 'Recorded run', '실행 기록'));
        add(header, 'strong', 'writer', block.agent);
        const { start, finish } = block;
        if (start && finish) {
          const seconds = (Date.parse(finish) - Date.parse(start)) / 1000;
          const minutes = Math.floor(seconds / 60);
          const duration = minutes ? `${minutes}${pick(ko, 'm', '분')} ` : '';
          add(header, 'span', 'label', `${duration}${seconds % 60}${pick(ko, 's', '초')}`);
        }
        add(card, 'div', 'result', block.result);
        if (block.summary) add(card, 'div', 'summary', block.summary);
        if (start || finish) {
          const range = add(card, 'div', 'label');
          const format = new Intl.DateTimeFormat(ko ? 'ko-KR' : 'en-US', { dateStyle: 'medium', timeStyle: 'medium' });
          for (const stamp of [start, finish]) {
            if (!stamp) continue;
            range.append(range.firstChild ? ' – ' : start ? pick(ko, 'Started ', '시작 ') : pick(ko, 'Finished ', '종료 '));
            const time = add(range, 'time', 'stamp', format.format(Date.parse(stamp)));
            time.dateTime = time.title = stamp;
          }
        }
        if (block.steps?.length) {
          const steps = add(card, 'ol', 'steps');
          for (const step of block.steps) add(steps, 'li', 'step', step);
        }
        if (block.changes?.length) {
          add(card, 'div', 'label', pick(ko, 'Changed pages', '변경한 페이지'));
          const changes = add(card, 'ul', 'changes');
          for (const change of block.changes) pageLink(add(changes, 'li', 'change'), change, ko);
        }
        if (start && finish) {
          action(card, pick(ko, 'View changes in Inbox', '받은 편지함에서 변경 내용 보기'), () => {
            getHost().openRunDiffs(block.agent, Date.parse(start), Date.parse(finish));
          });
        }
        break;
      }
    }
    target.replaceChildren(card);
  }
  draw();
  const live = block.kind === 'stats' ? block.items.some(item => item.from)
    : block.kind === 'timeline' ? Boolean(block.from) || Boolean(block.items?.some(item => item.link))
      : block.kind === 'agent-run' && Boolean(block.changes?.length);
  return live ? subscribeMirror(draw) : () => {};
}
