import type { SuggestionKeyDownProps, SuggestionProps } from '@tiptap/suggestion';
import type { LucideIcon } from 'lucide-react';
import { forwardRef, useImperativeHandle, useLayoutEffect, useRef, useState, type MouseEvent, type Ref } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { Emoji } from '../components/Emoji';
import { lazyOverlay } from '../components/lazyOverlay';
import { t } from '../i18n';

export type MenuItem = {
  id: string;
  title: string;
  description?: string;
  icon?: LucideIcon;
  emoji?: string;
  hint?: string;
  section?: string;
};

export interface SuggestionMenuHandle {
  onKeyDown(event: KeyboardEvent): boolean;
}

interface MenuProps {
  items: MenuItem[];
  emptyText: string;
  label: string;
  action: string;
  onSelect: (item: MenuItem) => void;
}

function actionWord(action: string): string {
  switch (action) {
    case 'choose': return t('editor.suggestion.actionChoose');
    case 'insert': return t('editor.suggestion.actionInsert');
    case 'link': return t('editor.suggestion.actionLink');
    default: return action;
  }
}

function optionIndex(event: MouseEvent<HTMLDivElement>): number | undefined {
  if (!(event.target instanceof Element)) return;
  const option = event.target.closest<HTMLButtonElement>('button[data-index]');
  if (option?.parentElement?.parentElement === event.currentTarget) return Number(option.dataset.index);
}

export const SuggestionMenu = forwardRef<SuggestionMenuHandle, MenuProps>(function SuggestionMenu(
  { items, emptyText, label, action, onSelect }, ref,
) {
  const [cursor, setCursor] = useState({ items, index: 0 });
  const activeButton = useRef<HTMLButtonElement>(null);
  const active = cursor.items === items ? cursor.index : 0;
  if (cursor.items !== items) setCursor({ items, index: 0 });
  useLayoutEffect(() => {
    activeButton.current?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  useImperativeHandle(ref, () => {
    const count = items.length;
    return {
      onKeyDown: ({ key }) => {
        if (count === 0) return false;
        if (key === 'ArrowDown' || key === 'ArrowUp') {
          const step = key === 'ArrowDown' ? 1 : -1;
          setCursor(({ index }) => ({ items, index: (index + step + count) % count }));
          return true;
        }
        if (key !== 'Enter' && key !== 'Tab') return false;
        onSelect(items[active]!);
        return true;
      },
    };
  }, [items, active, onSelect]);

  const empty = items.length === 0;
  if (empty && !emptyText) return null;

  return (
    <div className="suggestion-menu popover" role="listbox" aria-label={label}>
      <div
        className="suggestion-list"
        onMouseMove={(event) => {
          const index = optionIndex(event);
          if (index !== undefined && index !== active) setCursor({ items, index });
        }}
        onMouseDown={(event) => {
          if (optionIndex(event) !== undefined) event.preventDefault();
        }}
        onClick={(event) => {
          const index = optionIndex(event);
          if (index !== undefined) onSelect(items[index]!);
        }}
      >
        {empty ? <div className="suggestion-empty">{emptyText}</div> : items.map((item, index) => {
          const { icon: Icon, emoji, title, description, hint } = item;
          return (
            <div key={item.id}>
              {item.section && item.section !== items[index - 1]?.section && (
                <div className="suggestion-section">{item.section}</div>
              )}
              <button
                ref={active === index ? activeButton : undefined}
                className="suggestion-item"
                type="button"
                role="option"
                data-index={index}
                aria-selected={active === index}
              >
                {(emoji || Icon) && (
                  <span className="suggestion-icon">
                    {emoji ? <Emoji emoji={emoji} /> : Icon && <Icon size={16} />}
                  </span>
                )}
                <span className="suggestion-text">
                  <span className="suggestion-title">{title}</span>
                  {description && <span className="suggestion-description">{description}</span>}
                </span>
                {hint && <kbd className="suggestion-hint">{hint}</kbd>}
              </button>
            </div>
          );
        })}
      </div>
      {!empty && (
        <div className="suggestion-footer" aria-hidden="true">
          <span><kbd>↑</kbd><kbd>↓</kbd> {t('editor.suggestion.toChoose')}</span>
          <span><kbd>↵</kbd> {t('editor.suggestion.toAction', { action: actionWord(action) })}</span>
          <span><kbd>esc</kbd> {t('editor.suggestion.toClose')}</span>
        </div>
      )}
    </div>
  );
});

export interface SuggestionPanelProps extends MenuProps {
  // the caret's rectangle, null while the editor has none to give
  rect: DOMRect | null;
  handle: Ref<SuggestionMenuHandle>;
}

// the list beside the caret, on Base UI's Popover in a chunk of its own (see lazyOverlay)
const PositionedMenu = lazyOverlay<SuggestionPanelProps>(() => import('./SuggestionPanel'));

type Text = string | (() => string);
const resolve = (text: Text) => typeof text === 'function' ? text() : text;

export function renderSuggestion(label: Text, emptyText: Text, action: Text = 'choose') {
  return () => {
    let mounted: { host: HTMLDivElement; root: Root } | undefined;
    let handle: SuggestionMenuHandle | null = null;
    let command: SuggestionProps<MenuItem, MenuItem>['command'];
    const setHandle = (value: SuggestionMenuHandle | null) => { handle = value; };
    const onSelect = (item: MenuItem) => command(item);
    const update = (props: SuggestionProps<MenuItem, MenuItem>) => {
      if (!mounted) return;
      command = props.command;
      mounted.root.render(
        <PositionedMenu rect={props.clientRect?.() ?? null} handle={setHandle}
          items={props.items} label={resolve(label)} emptyText={resolve(emptyText)}
          action={resolve(action)} onSelect={onSelect} />,
      );
    };
    const exit = () => {
      if (!mounted) return;
      const { host, root } = mounted;
      mounted = undefined;
      handle = null;
      host.remove();
      root.unmount();
    };
    return {
      onStart(props: SuggestionProps<MenuItem, MenuItem>) {
        exit();
        // the node the list's React root belongs to; the list itself is drawn by the popover, in the body of the page
        const host = document.createElement('div');
        host.className = 'react-renderer';
        document.body.append(host);
        mounted = { host, root: createRoot(host) };
        update(props);
      },
      onUpdate: update,
      onKeyDown({ event }: SuggestionKeyDownProps) {
        if (event.key !== 'Escape') return handle?.onKeyDown(event) ?? false;
        exit();
        return true;
      },
      onExit: exit,
    };
  };
}
