import { Menu as BaseMenu } from '@base-ui/react/menu';
import { ChevronRight } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import type { KeyboardEvent as ReactKeyEvent, ReactNode } from 'react';
import { formatShortcut, matchesShortcut } from '../../host/actions';
import { useOverlayClose } from './overlayClose';
import { sides } from './placement';
import type { ActionEntry, MenuEntry, MenuProps, SubmenuEntry } from './Menu';
import { edgePadding } from './safeArea';

const GAP = 4;
const EDGE = 8;
const FIRST_ITEM = '.menu-item:not(:disabled)';
const SEARCH = '.menu-search';

const isSubmenu = (entry: MenuEntry): entry is SubmenuEntry => 'submenu' in entry;
const isAction = (entry: MenuEntry): entry is ActionEntry => 'onSelect' in entry;
const isItem = (entry: MenuEntry): entry is ActionEntry | SubmenuEntry => isAction(entry) || isSubmenu(entry);

// an action found by a search, and the labels of the submenus it sits in; those labels take part in the search
interface Found {
  action: ActionEntry;
  parents: string[];
}

function byShortcut(entries: MenuEntry[], event: KeyboardEvent): ActionEntry | null {
  for (const entry of entries) {
    const hit = isSubmenu(entry) ? byShortcut(entry.submenu, event)
      : isAction(entry) && !entry.disabled && entry.shortcut && matchesShortcut(entry.shortcut, event) ? entry : null;
    if (hit) return hit;
  }
  return null;
}

function search(entries: MenuEntry[], needle: string, parents: string[] = []): Found[] {
  const found: Found[] = [];
  for (const entry of entries) {
    if (isSubmenu(entry)) {
      found.push(...search(entry.submenu, needle, [...parents, entry.label]));
    } else if (isAction(entry) && [...parents, entry.label].some((text) => text.toLowerCase().includes(needle))) {
      found.push({ action: entry, parents });
    }
  }
  return found;
}

// The menu of a button or a right click: items with shortcuts, checks and submenus. With `search` it also has a field that
// looks through every action, the submenus' included, on Base UI's menu filter: the field keeps focus, the arrow keys
// move a highlight through the matches and Enter runs the highlighted one. It goes away on Escape, Tab, a press outside,
// a click on an item, and when the window is resized or loses focus.
//
// The caller shows it by mounting it and hides it by unmounting it from `onClose` (see useOverlayClose, which also gives
// focus back to the button that opened the menu, or to ProseMirror when it was opened from the page).
export default function MenuPanel(props: MenuProps) {
  const { anchor, entries, label, noResults } = props;
  const searchLabel = props.search;
  const leave = useOverlayClose(props.onClose, anchor);
  const [popup, setPopup] = useState<HTMLDivElement | null>(null);
  const [text, setText] = useState('');

  // a rectangle (a right click, a block handle) is positioned against as if it were an element
  const reference = useMemo(() => (anchor instanceof HTMLElement ? anchor : { getBoundingClientRect: () => anchor }), [anchor]);
  const { side, align } = sides(props.placement ?? 'bottom-start');
  const margin = useMemo(() => edgePadding(EDGE), []);
  const needle = text.trim().toLowerCase();
  const found = searchLabel !== undefined && needle !== '' ? search(entries, needle) : null;

  useEffect(() => {
    const away = () => leave();
    // On a touch screen the soft keyboard showing or hiding changes only the height, and focus moving to the menu
    // closes the keyboard: closing on that resize would tear the menu down as it opens. A width change still closes.
    let width = window.innerWidth;
    const resized = () => {
      const next = window.innerWidth;
      if (window.matchMedia?.('(pointer: coarse)').matches && next === width) return;
      width = next;
      away();
    };
    window.addEventListener('blur', away);
    window.addEventListener('resize', resized);
    return () => {
      window.removeEventListener('blur', away);
      window.removeEventListener('resize', resized);
    };
  }, []);

  const run = (action: ActionEntry) => {
    leave();
    action.onSelect();
  };

  // `trail` names the submenus a search result sits in
  const item = (entry: ActionEntry | SubmenuEntry, index: number, trail?: string[]): ReactNode => {
    if (isSubmenu(entry)) {
      return (
        <BaseMenu.SubmenuRoot key={index}>
          <BaseMenu.SubmenuTrigger
            render={<button type="button" />}
            nativeButton
            label={entry.label}
            data-menu-index={index}
            className={(state) => (state.open ? 'menu-item is-active' : 'menu-item')}
          >
            <span className="menu-icon">{entry.icon ? <entry.icon size={15} strokeWidth={1.75} /> : null}</span>
            <span className="menu-label">{entry.label}</span>
            <ChevronRight size={14} strokeWidth={1.75} className="menu-chevron" />
          </BaseMenu.SubmenuTrigger>
          <BaseMenu.Portal>
            <BaseMenu.Positioner className="menu-layer" positionMethod="fixed" sideOffset={GAP} collisionPadding={margin}>
              <BaseMenu.Popup className="menu popover" aria-label={entry.label}>
                {listing(entry.submenu)}
              </BaseMenu.Popup>
            </BaseMenu.Positioner>
          </BaseMenu.Portal>
        </BaseMenu.SubmenuRoot>
      );
    }
    const content = (
      <>
        <span className="menu-icon">{entry.icon ? <entry.icon size={15} strokeWidth={1.75} /> : null}</span>
        <span className="menu-label">{entry.label}</span>
        {trail && <span className="menu-trail">{trail.join(' › ')}</span>}
        {entry.checked === true && <span className="menu-check">✓</span>}
        {entry.shortcut ? <kbd className="menu-shortcut">{formatShortcut(entry.shortcut)}</kbd> : null}
      </>
    );
    const radio = entry.checked !== undefined;
    // Base UI keeps a disabled item reachable by the arrow keys; a native menu, and this one before it, skips it. So a
    // disabled entry is a plain button that Base UI does not know about, which the keys, the hover and the typeahead pass by.
    if (entry.disabled) {
      return (
        <button key={index} type="button" role={radio ? 'menuitemradio' : 'menuitem'} aria-checked={radio ? entry.checked : undefined} data-menu-index={index} className={entry.danger ? 'menu-item is-danger' : 'menu-item'} disabled>
          {content}
        </button>
      );
    }
    return (
      <BaseMenu.Item
        key={index}
        render={<button type="button" />}
        nativeButton
        label={entry.label}
        {...(radio ? { role: 'menuitemradio', 'aria-checked': entry.checked } : {})}
        data-menu-index={index}
        className={entry.danger ? 'menu-item is-danger' : 'menu-item'}
        // the menu closes before the item runs, which is why Base UI's own close on click is off
        closeOnClick={false}
        onClick={() => run(entry)}
      >
        {content}
      </BaseMenu.Item>
    );
  };

  // A heading labels the items after it, up to the next heading, divider or footer, so those are grouped under it.
  // Indexes count every entry, as `data-menu-index` always did.
  const listing = (list: MenuEntry[]): ReactNode[] => {
    const nodes: ReactNode[] = [];
    let at = 0;
    while (at < list.length) {
      const entry = list[at]!;
      if ('heading' in entry) {
        const first = at;
        const members: ReactNode[] = [];
        for (at += 1; at < list.length; at++) {
          const next = list[at]!;
          if (!isItem(next)) break;
          members.push(item(next, at));
        }
        nodes.push(
          <BaseMenu.Group key={first} className="menu-group">
            <BaseMenu.GroupLabel className="menu-section" title={entry.title}>{entry.heading}</BaseMenu.GroupLabel>
            {members}
          </BaseMenu.Group>,
        );
        continue;
      }
      if ('separator' in entry) nodes.push(<BaseMenu.Separator key={at} className="menu-separator" />);
      else if ('footer' in entry) {
        nodes.push(
          <div key={at} className="menu-footer">
            {entry.footer.map((line, lineAt) => <div key={lineAt}>{line}</div>)}
          </div>,
        );
      } else nodes.push(item(entry, at));
      at += 1;
    }
    return nodes;
  };

  // Focus goes to the search field, or else to the first enabled item, as the menu opens. The effect runs after the
  // popup's items have registered with Base UI, so its arrow keys go on from there; focusing from the popup's ref would
  // be too early for that.
  useEffect(() => {
    if (!popup || popup.contains(document.activeElement)) return;
    popup.querySelector<HTMLElement>(searchLabel !== undefined ? SEARCH : FIRST_ITEM)?.focus({ preventScroll: true });
  }, [popup]);

  // The shortcuts the menu shows work while it is open: Delete removes the block, as its row says. Once the search field
  // has text, the keys edit that text.
  const onKeyDown = (event: ReactKeyEvent<HTMLDivElement>) => {
    if (event.key === 'Tab') {
      leave();
      return;
    }
    if (text !== '') return;
    const action = byShortcut(entries, event.nativeEvent);
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    run(action);
  };

  const rows = found
    ? found.length > 0
      ? found.map((hit, index) => item(hit.action, index, hit.parents))
      : noResults !== undefined && <div className="menu-empty">{noResults}</div>
    : listing(entries);

  const menu = (
    <BaseMenu.Root
      open
      modal={false}
      onOpenChange={(open, details) => {
        if (open) return;
        // a press on the anchor belongs to the anchor's own click, which decides whether the menu stays
        if (details.reason === 'outside-press' && anchor instanceof HTMLElement && details.event.target instanceof Node && anchor.contains(details.event.target)) {
          details.cancel();
          return;
        }
        leave();
      }}
    >
      <BaseMenu.Portal>
        <BaseMenu.Positioner className="menu-layer" anchor={reference} positionMethod="fixed" side={side} align={align} sideOffset={GAP} collisionPadding={margin}>
          <BaseMenu.Popup ref={setPopup} className="menu popover" aria-label={label} finalFocus={false} onKeyDown={onKeyDown}>
            {searchLabel !== undefined ? (
              <>
                <div className="menu-search-row">
                  <BaseMenu.Input className="menu-search" placeholder={searchLabel} aria-label={searchLabel} spellCheck={false} autoComplete="off" />
                </div>
                <BaseMenu.List aria-label={label}>{rows}</BaseMenu.List>
              </>
            ) : rows}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  );

  // the matches are listed here, in one list, so that the submenus' actions are among them: Base UI does not filter them
  return searchLabel !== undefined ? (
    <BaseMenu.FilterProvider filter={null} autoHighlight value={text} onValueChange={(next, details) => { if (details.reason !== 'popup-close') setText(next); }}>
      {menu}
    </BaseMenu.FilterProvider>
  ) : menu;
}
