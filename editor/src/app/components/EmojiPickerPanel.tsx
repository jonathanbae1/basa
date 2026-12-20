import { Combobox as BaseCombobox } from '@base-ui/react/combobox';
import { useEffect, useMemo, useRef, useState } from 'react';
import { t } from '../i18n';
import { Emoji } from './Emoji';
import { CATEGORIES, listFor, loadEmoji, readRecent, rememberEmoji } from './EmojiPicker';
import type { EmojiEntry } from './EmojiPicker';
import { useOverlayClose } from './overlayClose';
import { edgePadding } from './safeArea';

const DISTANCE = 6;
const EDGE = 8;

function rowsOf(entries: EmojiEntry[], columns: number): EmojiEntry[][] {
  const rows: EmojiEntry[][] = [];
  for (let at = 0; at < entries.length; at += columns) rows.push(entries.slice(at, at + columns));
  return rows;
}

// The picker for the icon of a page: a search field, the categories, and the recent choices above the whole list.
// `current` is the icon the page has now, which the picker can remove. The field and the grid are Base UI's Combobox
// with the field inside the panel: the arrow keys move over the grid, and Enter takes the emoji they stopped on, else the
// first one the grid lists.
export default function EmojiPickerPanel({
  anchor,
  current,
  onPick,
  onClose,
}: {
  anchor: HTMLElement;
  current: string | null;
  onPick: (icon: string | null) => void;
  onClose: () => void;
}) {
  const [remembered] = useState(readRecent);
  // Base UI moves by rows. Match the number of touch targets drawn across the grid.
  const [columns] = useState(() => window.matchMedia('(pointer: coarse)').matches ? 6 : 10);
  const [entries, setEntries] = useState<EmojiEntry[] | null>(null);
  const [failed, setFailed] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const [category, setCategory] = useState<number | null>(null);
  const [query, setQuery] = useState('');
  const leave = useOverlayClose(onClose, anchor);
  const margin = useMemo(() => edgePadding(EDGE), []);
  const highlighted = useRef<EmojiEntry | undefined>(undefined);

  useEffect(() => {
    if (failed) return;
    let mounted = true;
    void loadEmoji().then(
      (loaded) => { if (mounted) setEntries(loaded); },
      () => { if (mounted) setFailed(true); },
    );
    return () => {
      mounted = false;
    };
  }, [failed]);

  const searching = query !== '';
  const shown = useMemo(() => (entries && listFor(entries, query, category)), [entries, query, category]);
  // one group, so that the grid is a list of rows of items, as Base UI's grid wants it
  const groups = useMemo(() => [{ value: 'emoji', items: shown ?? [] }], [shown]);

  const choose = (icon: string) => {
    rememberEmoji(icon);
    onPick(icon);
    leave();
  };

  return (
    <BaseCombobox.Root<EmojiEntry, true>
      open
      multiple
      grid
      modal={false}
      items={groups}
      filter={null}
      value={[]}
      inputValue={query}
      itemToStringLabel={(entry) => entry.label}
      onValueChange={() => {}}
      onInputValueChange={(next, details) => {
        if (!details.isItemPress) setQuery(next);
      }}
      onItemHighlighted={(entry) => {
        highlighted.current = entry;
      }}
      onOpenChange={(open, details) => {
        if (open || details.reason === 'item-press') return;
        if (details.reason === 'outside-press' && details.event.target instanceof Node && anchor.contains(details.event.target)) {
          details.cancel();
          return;
        }
        leave();
      }}
    >
      <BaseCombobox.Portal>
        <BaseCombobox.Positioner className="combobox-layer" anchor={anchor} positionMethod="fixed" side="bottom" align="start" sideOffset={DISTANCE} collisionPadding={margin}>
          <BaseCombobox.Popup className="popover panel-popover emoji-picker" style={{ '--emoji-columns': columns } as React.CSSProperties}
            aria-label={t('emoji.chooseIcon')} initialFocus finalFocus={false}>
            <div className="emoji-top">
              <BaseCombobox.Input
                ref={search}
                className="text-input"
                aria-label={t('emoji.search')}
                placeholder={t('emoji.search')}
                onKeyDown={(event) => {
                  const first = shown?.[0];
                  if (event.nativeEvent.isComposing || event.key !== 'Enter' || highlighted.current !== undefined) return;
                  // with nothing highlighted Enter is the picker's, and not Base UI's, which would close the panel
                  event.preventBaseUIHandler();
                  if (first) choose(first.unicode);
                }}
              />
              {current !== null && (
                <button
                  type="button"
                  className="button small"
                  onClick={() => {
                    onPick(null);
                    leave();
                  }}
                >
                  {t('emoji.remove')}
                </button>
              )}
            </div>
            {!searching && (
              <div className="emoji-groups" role="tablist" aria-label={t('emoji.categories')}>
                <button type="button" role="tab" aria-selected={category === null} className={category === null ? 'is-active' : ''} onClick={() => setCategory(null)}>
                  {t('emoji.all')}
                </button>
                {CATEGORIES.map((tab) => (
                  <button
                    key={tab.group}
                    type="button"
                    role="tab"
                    aria-label={tab.name}
                    aria-selected={category === tab.group}
                    className={category === tab.group ? 'is-active' : ''}
                    onClick={() => setCategory(tab.group)}
                  >
                    <Emoji emoji={tab.glyph} />
                  </button>
                ))}
              </div>
            )}
            {!searching && category === null && remembered.length > 0 && (
              <>
                <p className="emoji-section">{t('emoji.recent')}</p>
                <div className="emoji-grid">
                  {remembered.map((icon) => (
                    <button key={icon} type="button" className="emoji-choice" aria-label={icon} onClick={() => choose(icon)}>
                      <Emoji emoji={icon} />
                    </button>
                  ))}
                </div>
              </>
            )}
            {shown === null || shown.length === 0 ? (
              <div className="emoji-all" role="status" aria-label={t('emoji.emoji')}>
                <p className="muted">{failed ? t('emoji.failed') : shown === null ? t('emoji.loading') : t('editor.noResults')}</p>
                {(failed || searching && shown !== null) && (
                  <button type="button" className="link-button" onClick={() => {
                    if (failed) setFailed(false);
                    else setQuery('');
                    search.current?.focus();
                  }}>
                    {failed ? t('emoji.retry') : t('emoji.clear')}
                  </button>
                )}
              </div>
            ) : (
              <BaseCombobox.List className="emoji-all" aria-label={t('emoji.emoji')}>
                {(group: { value: string; items: EmojiEntry[] }) => (
                  <BaseCombobox.Group key={group.value} items={group.items}>
                    {rowsOf(group.items, columns).map((row) => (
                      <BaseCombobox.Row key={row[0]!.order} className="emoji-grid">
                        {row.map((entry) => (
                          <BaseCombobox.Item key={entry.order} value={entry} className="emoji-choice" aria-label={entry.label} title={entry.label} onClick={() => choose(entry.unicode)}>
                            <Emoji emoji={entry.unicode} />
                          </BaseCombobox.Item>
                        ))}
                      </BaseCombobox.Row>
                    ))}
                  </BaseCombobox.Group>
                )}
              </BaseCombobox.List>
            )}
          </BaseCombobox.Popup>
        </BaseCombobox.Positioner>
      </BaseCombobox.Portal>
    </BaseCombobox.Root>
  );
}
