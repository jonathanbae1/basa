import { Repeat as RepeatIcon } from 'lucide-react';
import { useRef, useState } from 'react';
import type { PageId, PageMeta, WorkspaceState } from '../../core/model';
import { displayTitle } from '../../core/model';
import { foldText } from '../../core/search';
import { findTemplatesPage } from '../../core/templates';
import { ancestorsOf } from '../../core/tree';
import { findKey } from '../../core/vault/frontmatter';
import { templateForOf } from '../../host/mirror';
import { getPreferences } from '../../host/preferences';
import { runAll, useWorkspace } from '../../host/workspace';
import { t } from '../i18n';
import { Popover } from './Popover';
import { Select } from './Select';

export const REPEAT_KEY = 'repeat';
export const SCHEDULER_KEY = 'repeatScheduler';
export const INTO_KEY = 'repeat-into';
export const LAST_KEY = 'repeat-last';

export const REPEATS = ['daily', 'weekdays', 'weekly', 'monthly'] as const;
export type Repeat = (typeof REPEATS)[number];

type Extra = Record<string, unknown>;

// the value a template keeps under `name`, found whatever the case of the key
const valueOf = (extra: Extra, name: string): unknown => {
  const key = findKey(extra, name);
  return key === undefined ? undefined : extra[key];
};

export function repeatOf(extra: Extra): Repeat | null {
  const value = valueOf(extra, REPEAT_KEY);
  const period = typeof value === 'string' ? value.trim().toLowerCase() : '';
  return REPEATS.find((known) => known === period) ?? null;
}

// the page a repeating template makes its pages in, as the text of the link that names it
export function destinationOf(extra: Extra): string | null {
  const value = valueOf(extra, INTO_KEY);
  if (typeof value !== 'string') return null;
  const target = value.replace(/^\[\[/, '').replace(/\]\]$/, '').split('|')[0]!.trim();
  return target === '' ? null : target;
}

// the keys of `extra` with `changes` applied: a null removes the key, a key keeps the spelling and place it has
export function withRecurrence(extra: Extra, changes: Extra): Extra {
  const next = { ...extra };
  for (const [name, value] of Object.entries(changes)) {
    const key = findKey(next, name) ?? name;
    if (value === null || value === undefined) delete next[key];
    else next[key] = value;
  }
  return next;
}

// the titles of a page and of the pages above it, from the top, as one path
export function pagePath(state: WorkspaceState, id: PageId): string {
  const page = state.pages[id];
  if (!page) return '';
  return [...ancestorsOf(state.pages, id).reverse(), page].map((step) => displayTitle(step)).join('/');
}

export function isTemplatePage(state: WorkspaceState, page: PageMeta): boolean {
  const templates = findTemplatesPage(state);
  return templates !== null && page.parentId === templates.id;
}

const fields = (page: PageMeta, extra: Extra) => ({ type: 'page.setFields' as const, id: page.id, extra, now: Date.now() });

interface Target {
  page: PageMeta;
  depth: number;
}

// the pages a template may send its pages to, in order of title with each page's children below it. Pages that are in the
// trash, and the Templates page with all it holds, are not offered.
function destinations(state: WorkspaceState): Target[] {
  const templates = findTemplatesPage(state);
  const children = new Map<PageId | null, Array<{ page: PageMeta; title: string }>>();
  for (const page of Object.values(state.pages)) {
    if (page.trashedAt !== null || page.id === templates?.id) continue;
    const siblings = children.get(page.parentId) ?? [];
    siblings.push({ page, title: displayTitle(page) });
    children.set(page.parentId, siblings);
  }
  const listed: Target[] = [];
  const walk = (parent: PageId | null, depth: number) => {
    for (const { page } of (children.get(parent) ?? []).sort((a, b) => a.title.localeCompare(b.title))) {
      listed.push({ page, depth });
      walk(page.id, depth + 1);
    }
  };
  walk(null, 0);
  return listed;
}

function DestinationPicker({
  state,
  anchor,
  onChoose,
  onClose,
}: {
  state: WorkspaceState;
  anchor: HTMLElement;
  onChoose: (target: PageMeta | null) => void;
  onClose: () => void;
}) {
  const [typed, setTyped] = useState('');
  const needle = foldText(typed.trim());
  const searching = needle !== '';
  const targets = destinations(state).filter(({ page }) => !searching || foldText(displayTitle(page)).includes(needle));
  const placeholder = t('dialogs.move.placeholder');
  const topLevel = t('dialogs.move.topLevel');
  const choose = (target: PageMeta | null) => {
    onChoose(target);
    onClose();
  };

  return (
    <Popover anchor={anchor} onClose={onClose} label={t('repeat.whereNewPagesGo')} className="repeat-picker">
      <input className="text-input small" placeholder={placeholder} aria-label={placeholder} value={typed} onChange={(event) => setTyped(event.target.value)} />
      <ul role="listbox" aria-label={t('dialogs.move.ariaList')} className="move-list">
        {!searching && (
          <li>
            <button type="button" className="move-target" onClick={() => choose(null)}>
              {topLevel}
            </button>
          </li>
        )}
        {targets.map((target) => (
          <li key={target.page.id}>
            <button type="button" className="move-target" style={{ paddingLeft: searching ? 12 : 12 + 16 * target.depth }} onClick={() => choose(target.page)}>
              {displayTitle(target.page)}
            </button>
          </li>
        ))}
        {searching && targets.length === 0 && <li className="move-empty muted">{t('dialogs.move.noMatches')}</li>}
      </ul>
    </Popover>
  );
}

// The line under the title of a template that says how often it makes a page, and where. The Templates page names
// the device that makes them, which the first period set here claims for this device.
export function RepeatBar({ page, editable }: { page: PageMeta; editable: boolean }) {
  const state = useWorkspace();
  const destination = useRef<HTMLButtonElement>(null);
  const [choosing, setChoosing] = useState(false);
  const templates = findTemplatesPage(state);
  const deviceId = getPreferences().deviceId;
  const period = repeatOf(page.extra);
  const unclaimed = templates !== null && typeof templates.extra[SCHEDULER_KEY] !== 'string';

  const setPeriod = (next: Repeat | 'never') => {
    if (next === 'never') {
      runAll([fields(page, withRecurrence(page.extra, { [REPEAT_KEY]: null, [INTO_KEY]: null, [LAST_KEY]: null }))]);
      return;
    }
    const batch = [fields(page, withRecurrence(page.extra, { [REPEAT_KEY]: next }))];
    if (deviceId && templates && unclaimed) batch.push(fields(templates, { ...templates.extra, [SCHEDULER_KEY]: deviceId }));
    runAll(batch);
  };

  const claim = () => {
    if (templates && deviceId) runAll([fields(templates, { ...templates.extra, [SCHEDULER_KEY]: deviceId })]);
  };

  const shownDestination = (): string => {
    const named = destinationOf(page.extra);
    if (named !== null) return named;
    const database = templateForOf(page);
    return database === null ? t('repeat.topLevel') : pagePath(state, database);
  };

  const options: Array<{ value: Repeat | 'never'; label: string }> = [
    { value: 'never', label: t('repeat.never') },
    { value: 'daily', label: t('repeat.everyDay') },
    { value: 'weekdays', label: t('repeat.everyWeekday') },
    { value: 'weekly', label: t('repeat.everyWeek') },
    { value: 'monthly', label: t('repeat.everyMonth') },
  ];

  return (
    <div className="repeat-bar">
      <RepeatIcon size={14} strokeWidth={2} />
      <Select label={t('repeat.repeat')} value={period ?? 'never'} options={options} onChange={setPeriod} disabled={!editable} />
      {period !== null && (
        <>
          <span className="muted">{t('repeat.makesPageIn')}</span>
          <button ref={destination} type="button" className="button small" disabled={!editable} onClick={() => setChoosing(true)}>
            {shownDestination()}
          </button>
        </>
      )}
      {editable && period !== null && deviceId && unclaimed && (
        <>
          <span className="muted">{t('repeat.noDevice')}</span>
          <button type="button" className="button small" onClick={claim}>
            {t('repeat.makeHere')}
          </button>
        </>
      )}
      {choosing && destination.current && (
        <DestinationPicker
          state={state}
          anchor={destination.current}
          onClose={() => setChoosing(false)}
          onChoose={(target) =>
            runAll([fields(page, withRecurrence(page.extra, { [INTO_KEY]: target === null ? null : `[[${pagePath(state, target.id)}]]` }))])
          }
        />
      )}
    </div>
  );
}
