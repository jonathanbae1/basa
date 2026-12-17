import { dateKey } from '../../../core/daily';
import type { ChartBlock, CompareBlock, RichBlock } from '../../../core/richBlocks';
import { getHost } from '../../../host/EditorHost';
import './cards.css';

function add<K extends keyof HTMLElementTagNameMap>(parent: HTMLElement, tag: K, name: string, text?: string) {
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

function sourceUrl(value: string): URL | null {
  if (!/^https?:\/\//i.test(value)) return null;
  try {
    return new URL(value);
  } catch {
    return null;
  }
}

const states: Record<Extract<RichBlock, { kind: 'status' }>['state'], [string, string]> = {
  'on track': ['On track', '순조롭게 진행 중'],
  'at risk': ['At risk', '주의 필요'],
  blocked: ['Blocked', '진행 불가'],
  paused: ['Paused', '일시 중지'],
  done: ['Done', '완료'],
};

export function renderCard(target: HTMLElement, block: Exclude<RichBlock, ChartBlock | CompareBlock>, ko: boolean): void {
  const card = document.createElement('div');
  card.className = 'rich-card';
  card.contentEditable = 'false';
  if (block.title) add(card, 'div', 'title', block.title);
  switch (block.kind) {
    case 'stats': {
      const grid = add(card, 'div', 'stats');
      for (const item of block.items) {
        const cell = add(grid, 'div', 'metric');
        add(cell, 'div', 'label', item.label);
        const number = add(cell, 'div', 'number', String(item.value));
        if (item.unit) add(number, 'span', 'unit', item.unit);
        if (item.delta != null) {
          add(cell, 'div', 'delta', `${item.delta > 0 ? '+' : ''}${item.delta}`);
        }
      }
      break;
    }
    case 'timeline': {
      const today = dateKey(new Date());
      const list = add(card, 'div', 'timeline');
      list.role = 'list';
      for (const item of block.items ?? []) {
        const row = add(list, 'div', 'event');
        row.role = 'listitem';
        const when = item.date < today ? 'past' : item.date === today ? 'today' : 'planned';
        row.dataset.when = when;
        const phase = ko ? { past: '지난 일정', today: '오늘', planned: '예정' }[when] : when;
        add(row, 'time', 'label', `${item.date} · ${phase}`).dateTime = item.date;
        add(row, 'div', 'title', item.label);
        if (item.detail) add(row, 'div', 'detail', item.detail);
      }
      break;
    }
    case 'status': {
      add(card, 'div', 'state', states[block.state][ko ? 1 : 0]).dataset.state = block.state;
      const grid = add(card, 'dl', 'fields');
      for (const field of block.fields) {
        const pair = add(grid, 'div', 'field');
        if (field.label.trim().toLowerCase() === 'needs you') pair.classList.add('rich-needed');
        add(pair, 'dt', 'label', field.label);
        add(pair, 'dd', 'value', field.value);
      }
      break;
    }
    case 'source': {
      if (block.quote) add(card, 'div', 'quote', block.quote);
      const credit = add(card, 'div', 'credit');
      if (block.sourceKind) add(credit, 'span', 'label', block.sourceKind);
      // Keep navigation in the host. No href for the web view to follow or prefetch.
      const url = sourceUrl(block.url);
      if (url) {
        const link = action(credit, url.host, () => getHost().openExternal(url.href));
        link.setAttribute('role', 'link');
        link.title = url.href;
      } else add(credit, 'span', 'label', block.url);
      break;
    }
    case 'agent-run': {
      const header = add(card, 'div', 'credit');
      add(header, 'span', 'title', block.agent);
      add(header, 'span', 'label', block.result);
      const range = add(card, 'div', 'label');
      const format = new Intl.DateTimeFormat(ko ? 'ko-KR' : 'en-US', { dateStyle: 'medium', timeStyle: 'medium' });
      for (const stamp of [block.start, block.finish]) {
        if (!stamp) continue;
        if (range.firstChild) range.append(' – ');
        const time = add(range, 'time', 'stamp', format.format(Date.parse(stamp)));
        time.dateTime = time.title = stamp;
      }
      if (block.summary) add(card, 'div', 'summary', block.summary);
      if (block.steps?.length) {
        const steps = add(card, 'ol', 'steps');
        for (const step of block.steps) add(steps, 'li', 'step', step);
      }
      const { start, finish } = block;
      if (start && finish) {
        action(card, ko ? '받은 편지함에서 변경 내용 보기' : 'View changes in Inbox', () => {
          getHost().openRunDiffs(block.agent, Date.parse(start), Date.parse(finish));
        });
      }
      break;
    }
  }
  target.replaceChildren(card);
}
