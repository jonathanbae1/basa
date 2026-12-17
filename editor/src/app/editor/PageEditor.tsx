import { Editor, Extension } from '@tiptap/core';
import type { Slice } from '@tiptap/pm/model';
import { AllSelection, NodeSelection, TextSelection } from '@tiptap/pm/state';
import { EditorContent } from '@tiptap/react';
import { ArrowUpRight, CalendarDays, Eye, Link, SquarePlus, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { JSX } from 'react';
import { createPortal } from 'react-dom';
import type { PageSession } from '../../bridge/pageSession';
import { isBlockAnchor } from '../../core/anchors';
import { dateKey } from '../../core/daily';
import { docToMarkdown } from '../../core/markdown/serialize';
import { displayTitle } from '../../core/model';
import type { DocNode, PageId } from '../../core/model';
import { findPagesByTitle, foldText, resolveLinkTarget } from '../../core/search';
import { getHost } from '../../host/EditorHost';
import { subscribeMirror } from '../../host/mirror';
import { createLinkedPage, createPage, openToday } from '../../host/operations';
import { getPreferences, usePreferences } from '../../host/preferences';
import { addReminder, remindersFor, removeReminders } from '../../host/reminders';
import { openPage, openTag } from '../../host/router';
import { toast } from '../../host/ui';
import { getState, pathOf, useWorkspace } from '../../host/workspace';
import { Menu, type MenuEntry } from '../components/Menu';
import { Popover } from '../components/Popover';
import { EmbeddedDatabase } from '../components/database/EmbeddedDatabase';
import { t } from '../i18n';
import { blockShortcuts } from './BlockActions';
import { blockMenuAt, type BlockMenuRequest } from './BlockHandle';
import { findMatches } from './Blocks';
import { BlockMenu, FormattingMenu, LinkMenu, TableGripMenu, openHref } from './EditorMenus';
import { DuePicker } from './DuePicker';
import { FindBar } from './FindBar';
import { viewOfAnchor, type PageLinkOptions } from './PageLink';
import type { TableMenuRequest } from './TableControls';
import { focusedEditor, registerCommit, setFocusedEditor } from './commits';
import { createExtensions } from './extensions';
import { momentOn, notPast, timeLabel } from './reminderTime';
import { titleHandoff } from './titleHandoff';

interface Props {
  pageId: PageId;
  doc?: DocNode;
  editable: boolean;
  find: string | null;
  anchor?: string | null;
  onExitTop: () => void;
  session: PageSession;
  onFilled?: (editor: Editor) => void;
}

type Control =
  | { kind: 'block'; request: BlockMenuRequest }
  | { kind: 'table'; request: TableMenuRequest }
  | { kind: 'date' | 'time'; date: Date; anchor: HTMLElement }
  | { kind: 'due'; pos: number; anchor: DOMRect }
  | { kind: 'linkMenu'; pageId: PageId; destination: string | null; anchor: HTMLAnchorElement; point: DOMRect }
  | { kind: 'peek'; pageId: PageId; destination: string | null; anchor: HTMLAnchorElement };

type DatabaseMount = { key: number; target: HTMLElement; id: PageId; view: string | null };

function livePage(id: PageId) {
  const page = getState().pages[id];
  return page && page.trashedAt == null ? page : null;
}

function titleOf(id: PageId): string | null {
  const page = livePage(id);
  return page ? displayTitle(page) : null;
}

function pageLinks(pageId: PageId): PageLinkOptions {
  const host = getHost();
  const create = (title: string, parentId = livePage(pageId)?.parentId ?? null) => createPage({ title, parentId });
  return {
    getTitle: titleOf,
    getIcon: id => livePage(id)?.icon ?? null,
    subscribe(listener) {
      const stopMirror = subscribeMirror(listener);
      const stopEmbeds = host.subscribeEmbeds(listener);
      return () => { stopMirror(); stopEmbeds(); };
    },
    open: (id, anchor) => openPage(id, null, anchor),
    findPages: query => findPagesByTitle(getState(), query).map(page => ({
      id: page.id, title: displayTitle(page), path: pathOf(page.id) ?? '',
    })),
    createPage: title => createLinkedPage({ title, parentId: pageId, kind: 'page' }),
    resolveTarget: target => resolveLinkTarget(getState(), target),
    createFromTarget(target) {
      const slash = target.lastIndexOf('/');
      const title = target.slice(slash + 1).replace(/\.md$/i, '').trim();
      if (!title) return null;
      if (slash < 0) return create(title);
      const parent = resolveLinkTarget(getState(), target.slice(0, slash));
      return parent ? create(title, parent) : null;
    },
    renderEmbed: (id, anchor) => host.embedHtml(id, anchor),
  };
}

function copyPageLink(id: PageId, anchor: string | null) {
  const target = pathOf(id)?.replace(/\.md$/i, '') ?? titleOf(id);
  const text = docToMarkdown({ type: 'doc', content: [
    { type: 'paragraph', content: [{ type: 'pageLink', attrs: { id, anchor } }] },
  ] }, { titleOf: () => target }).trimEnd();
  void getHost().copyText(text).then(copied => {
    if (copied) toast(t('editor.linkCopied'));
    else toast(t('editor.couldNotCopy'), { tone: 'error' });
  });
}

function PagePeekBody({ pageId, destination }: { pageId: PageId; destination: string | null }) {
  const body = useRef<HTMLDivElement>(null);
  const [message, setMessage] = useState<string | null>(() => t('editor.peekLoading'));

  useEffect(() => {
    let open = true;
    const host = getHost();
    const target = body.current!;
    void host.readPageHtml(pageId, destination).then((html) => {
      if (!open) return;
      if (html === null) {
        setMessage(t('editor.peekUnavailable'));
        return;
      }
      // The host renders inert HTML, but its links must not navigate out of the peek.
      const preview = document.createElement('template');
      preview.innerHTML = html;
      const fragment = preview.content;
      if (!fragment.textContent?.trim() && !fragment.querySelector('img, hr')) {
        setMessage(t('editor.peekEmpty'));
        return;
      }
      for (const link of fragment.querySelectorAll('a[href]')) link.removeAttribute('href');
      for (const table of fragment.querySelectorAll('.table')) table.setAttribute('tabindex', '0');
      target.replaceChildren(fragment);
      setMessage(null);
    });
    return () => { open = false; };
  }, [pageId, destination]);

  return (
    <div className="page-peek-body" tabIndex={0} data-autofocus>
      <div ref={body} />
      {message && <p className="muted" role="status">{message}</p>}
    </div>
  );
}

function copyText(slice: Slice): string {
  const only = slice.content.childCount === 1 ? slice.content.firstChild : null;
  if (only?.isTextblock && slice.openStart > 0 && slice.openEnd > 0) {
    let plain = true;
    only.forEach(child => { if (!child.isText) plain = false; });
    if (plain) return only.textContent;
  }
  const doc = { type: 'doc', content: slice.content.toJSON() ?? [] } as DocNode;
  return docToMarkdown(doc, { titleOf }).trimEnd();
}

function pageKeys(commit: () => void) {
  return Extension.create({
    name: 'basaShortcuts',
    addKeyboardShortcuts() {
      return {
        'Mod-s': () => { commit(); return true; },
        'Mod-f': () => { window.dispatchEvent(new CustomEvent('basa:find')); return true; },
        'Mod-k': ({ editor }) => {
          if (!editor.isEditable || editor.state.selection.empty) return false;
          editor.view.dom.dispatchEvent(new Event('basa:edit-link'));
          return true;
        },
        'Mod-a': ({ editor }) => {
          const { selection, doc } = editor.state;
          const { $from, $to, from, to } = selection;
          if ($from.sameParent($to) && $from.parent.isTextblock) {
            const start = $from.start();
            const end = $from.end();
            if (start < end && (from !== start || to !== end)) {
              return editor.commands.setTextSelection({ from: start, to: end });
            }
          }
          editor.view.dispatch(editor.state.tr.setSelection(new AllSelection(doc)));
          return true;
        },
      };
    },
  });
}

function saveReminder(pageId: PageId, day: Date, hour: number, minute = 0): boolean {
  const time = momentOn(day, hour, minute);
  if (!notPast(time)) return false;
  addReminder(pageId, dateKey(day), hour, minute);
  toast(t('reminders.set', { time: timeLabel(time) }));
  return true;
}

export function dateMenuEntries(pageId: PageId, date: Date, pickTime: () => void): MenuEntry[] {
  const entries: MenuEntry[] = [{ icon: CalendarDays, label: t('reminders.openNote'), onSelect: () => openToday(date) }];
  const key = dateKey(date);
  if (key < dateKey(new Date())) return entries;
  const { notificationsAllowed } = getPreferences();
  const current = remindersFor(pageId, key);
  entries.push({ heading: t('reminders.remindMe') });
  if (notificationsAllowed === false) {
    entries.push({ heading: t('reminders.notificationsOff') }, {
      label: t('reminders.openSystemSettings'),
      onSelect: () => getHost().openExternal('x-apple.systempreferences:com.apple.Notifications-Settings.extension'),
    });
  }
  for (const hour of [9, 13, 18]) {
    const time = momentOn(date, hour);
    const checked = current.some(reminder => reminder.at === time.getTime());
    entries.push({
      label: t('reminders.atHour', { time: timeLabel(time) }), checked,
      onSelect: () => { if (checked) removeReminders(pageId, key); else saveReminder(pageId, date, hour); },
    });
  }
  entries.push({ label: t('reminders.otherTime'), onSelect: pickTime });
  if (current.length) entries.push({ label: t('reminders.remove'), onSelect: () => removeReminders(pageId, key) });
  return entries;
}

function ReminderTime({ pageId, date, anchor, close }: { pageId: PageId; date: Date; anchor: HTMLElement; close: () => void }) {
  return (
    <Popover anchor={anchor} onClose={close} className="reminder-time" label={t('reminders.remind')}>
      <form onSubmit={event => {
        event.preventDefault();
        const time = new FormData(event.currentTarget).get('time') as string;
        const [hour, minute] = time.split(':').map(Number);
        if (saveReminder(pageId, date, hour!, minute)) close();
      }}>
        <input type="time" name="time" className="text-input" aria-label={t('reminders.remind')} defaultValue="09:00" required />
        <button type="submit" className="button">{t('reminders.remind')}</button>
        <button type="button" className="button" onClick={close}>{t('common.dismiss')}</button>
      </form>
    </Popover>
  );
}

// A click on a date mention leaves it selected as a node, and the next character typed would replace it. When the menu
// that click opened closes, focus goes back through ProseMirror's own selection first (as for the block menu), and a node
// selection that is still over an inline atom afterwards becomes a caret right after it. It is checked after the action
// of the menu, if one was chosen, has run: whatever selection that action set stays, unless it is the mention again.
function caretAfterAtom(editor: Editor): void {
  if (editor.isDestroyed) return;
  const { selection, doc } = editor.state;
  if (!(selection instanceof NodeSelection) || !selection.node.isInline || !selection.node.isAtom) return;
  editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(doc, selection.to)));
}

export function leaveMention(editor: Editor, close: () => void): void {
  const { view } = editor;
  view.focus();
  close();
  queueMicrotask(() => caretAfterAtom(editor));
  // A press outside the menu closes it on pointerdown, and the browser then moves focus to what was pressed, or to the
  // body when that cannot take focus, after the focus given back above. Pressing something that takes focus keeps it.
  setTimeout(() => {
    const { activeElement, body } = view.dom.ownerDocument;
    if (!editor.isDestroyed && (!activeElement || activeElement === body)) view.focus();
  }, 0);
}

function anchorElement(editor: Editor, anchor: string): HTMLElement | null {
  const blockId = isBlockAnchor(anchor) ? anchor.slice(1) : null;
  const heading = blockId === null ? foldText(anchor.trim()) : null;
  let found: HTMLElement | null = null;
  editor.state.doc.descendants((node, pos) => {
    if (found) return false;
    const matches = blockId !== null ? node.attrs.blockId === blockId
      : (node.type.name === 'heading' || (node.type.name === 'detailsSummary' && node.attrs.level))
        && foldText(node.textContent.trim()) === heading;
    if (!matches) return true;
    const element = editor.view.nodeDOM(pos);
    if (element instanceof HTMLElement) found = element;
    return false;
  });
  return found;
}

export function PageEditor(props: Props): JSX.Element {
  const { pageId, session, editable, find, anchor } = props;
  const liveProps = useRef(props);
  const [body, setBody] = useState<Editor | null>(null);
  const [control, setControl] = useState<Control | null>(null);
  const [mounts, setMounts] = useState<DatabaseMount[]>([]);
  const [query, setQuery] = useState<{ text: string; n: number } | null>(null);
  const page = useWorkspace().pages[pageId];
  const { spellcheck, canOpenPageInNewTab } = usePreferences();
  const locked = useSyncExternalStore(session.subscribe, () => session.readOnly || session.conflicted);
  const canEdit = editable && !locked;
  const close = () => setControl(null);
  const closeMention = () => { if (body) leaveMention(body, close); else close(); };
  // A press on the chip that has the picker open closes the picker on pointer down, and its click would open it again:
  // a click that comes right after the picker closed is that press.
  const dueClosed = useRef(0);
  const closeDue = () => { dueClosed.current = performance.now(); closeMention(); };

  useLayoutEffect(() => { liveProps.current = props; });
  useLayoutEffect(() => {
    let disposing = false;
    let nextMount = 0;
    const links = pageLinks(pageId);
    const openBlock = (request: BlockMenuRequest) => setControl({ kind: 'block', request });
    const commit = () => { session.commit(); };
    const view = new Editor({
      element: document.createElement('div'),
      editable: liveProps.current.editable && !session.readOnly && !session.conflicted,
      editorProps: {
        attributes: { class: 'prose', role: 'textbox', 'aria-label': 'Page content', translate: 'no' },
        clipboardTextSerializer: copyText,
        handleClick(pm, _pos, event) {
          const link = event.target instanceof Element ? event.target.closest('a[href]:not(.page-link)') : null;
          const href = link?.getAttribute('href');
          if (!href || (pm.editable && !event.metaKey && !event.ctrlKey)) return false;
          event.preventDefault();
          openHref(href);
          return true;
        },
        handleDOMEvents: {
          contextmenu(pm, event) {
            const request = blockMenuAt(pm, event);
            if (!request) return false;
            event.preventDefault();
            openBlock(request);
            return true;
          },
        },
      },
      onFocus: ({ editor }) => setFocusedEditor(editor),
      extensions: [
        ...createExtensions({
          ...links,
          onBlockMenu: openBlock,
          linkMenu: (id, destination, anchor, point) => setControl({ kind: 'linkMenu', pageId: id, destination, anchor, point }),
          peek: (id, destination, anchor) => setControl((active) => active?.kind === 'peek' && active.anchor === anchor
            ? null : { kind: 'peek', pageId: id, destination, anchor }),
          onTableMenu: request => setControl({ kind: 'table', request }),
          resolvePage(target) {
            // Even at the root a duplicate title can have a distinct filename, e.g. Field 2.md.
            const path = target.replace(/\.md$/i, '');
            const file = `${path}.md`;
            const pages = getState().pages;
            for (const id in pages) {
              const page = pages[id]!;
              if (page.trashedAt == null && (page.path === file || page.path === path)) return id;
            }
            // A qualified link must not fall back to a namesake in a different folder.
            return target.includes('/') ? null : links.resolveTarget(target);
          },
          createChild: kind => createLinkedPage({ parentId: pageId, kind }),
          currentPage: () => ({ id: pageId, title: titleOf(pageId) ?? t('page.untitled') }),
          openTag,
          openDate: openToday,
          dateMenu: (date, element) => setControl({ kind: 'date', date, anchor: element }),
          dueChip: request => { if (performance.now() - dueClosed.current > 300) setControl({ kind: 'due', ...request }); },
          mountEmbed(id, target, _editable, viewName) {
            if (!livePage(id)?.database) return null;
            const inside = document.createElement('span');
            inside.style.display = 'contents';
            target.append(inside);
            const mount = { key: nextMount++, target: inside, id, view: viewName };
            setMounts(items => [...items, mount]);
            return () => {
              inside.remove();
              if (!disposing) setMounts(items => items.filter(item => item !== mount));
            };
          },
        }),
        pageKeys(commit),
        blockShortcuts(() => titleOf(pageId) ?? ''),
        titleHandoff(() => liveProps.current.onExitTop()),
        Extension.create({ name: 'blockIdentity', addProseMirrorPlugins: () => [session.plugin()] }),
      ],
    });
    const unregister = registerCommit(commit);
    const openFind = (event: Event) => {
      if (event.currentTarget !== event.target) return;
      const { from, to } = view.state.selection;
      const text = view.state.doc.textBetween(from, to, ' ');
      setQuery(last => ({ text, n: (last?.n ?? 0) + 1 }));
    };
    window.addEventListener('basa:find', openFind);
    setBody(view);
    return () => {
      session.unmount();
      unregister();
      window.removeEventListener('basa:find', openFind);
      if (focusedEditor() === view) setFocusedEditor(null);
      disposing = true;
      view.destroy();
    };
  }, [pageId, session]);

  useLayoutEffect(() => {
    if (!body) return;
    session.attach(body);
    liveProps.current.onFilled?.(body);
  }, [body, session]);

  useLayoutEffect(() => {
    if (!body) return;
    if (body.isEditable !== canEdit) body.setEditable(canEdit, false);
    body.view.dom.spellcheck = spellcheck;
  }, [body, canEdit, spellcheck]);

  useEffect(() => {
    if (!body || !find) return;
    const match = findMatches(body.state, find, false)[0];
    if (match) body.chain().setTextSelection(match).scrollIntoView().run();
  }, [body, find]);

  useEffect(() => {
    if (!body || !anchor) return;
    const target = anchorElement(body, anchor);
    if (!target) return;
    target.scrollIntoView({ block: 'center' });
    const color = getComputedStyle(target).getPropertyValue('--accent-soft');
    const animation = target.animate?.([{ backgroundColor: color }, { backgroundColor: 'transparent' }], { duration: 1000 });
    return () => animation?.cancel();
  }, [body, anchor]);

  const shell = body?.view.dom.closest('.view');
  const link = control?.kind === 'linkMenu' || control?.kind === 'peek' ? control : null;
  const linkTitle = link && titleOf(link.pageId);
  const destination = link && viewOfAnchor(link.destination) === null ? link.destination : null;
  const follow = () => {
    close();
    if (link) openPage(link.pageId, null, destination);
  };
  return (
    <div className="editor-host">
      {!body && <div className="editor-loading" aria-hidden="true">{[1, 0.92, 0.97, 0.6].map((share) => <div key={share} className="loading-bar" style={{ width: `${share * 100}%` }} />)}</div>}
      <EditorContent editor={body} className="editor-surface" />
      {body && canEdit && <>
        <FormattingMenu editor={body} />
        <LinkMenu editor={body} />
        {control?.kind === 'block' && <BlockMenu editor={body} request={control.request} pageTitle={page ? displayTitle(page) : ''} updatedAt={page?.updatedAt ?? null} onClose={close} />}
        {control?.kind === 'table' && <TableGripMenu editor={body} request={control.request} onClose={close} />}
        {control?.kind === 'due' && <DuePicker editor={body} pos={control.pos} anchor={control.anchor} onClose={closeDue} />}
      </>}
      {control?.kind === 'date' && <Menu anchor={control.anchor} label={t('reminders.dateMenu')} onClose={closeMention}
        entries={dateMenuEntries(pageId, control.date, () => setControl({ ...control, kind: 'time' }))} />}
      {control?.kind === 'time' && <ReminderTime pageId={pageId} date={control.date} anchor={control.anchor} close={closeMention} />}
      {link?.kind === 'linkMenu' && linkTitle && (
        <Menu anchor={link.point} label={linkTitle} onClose={close} entries={[
          { label: t('editor.openLink'), icon: ArrowUpRight, onSelect: follow },
          ...(canOpenPageInNewTab ? [{
            label: t('editor.openInNewTab'), icon: SquarePlus,
            onSelect: () => getHost().openPage(link.pageId, null, destination, true),
          }] : []),
          { label: t('editor.peek'), icon: Eye, onSelect: () => setControl({ kind: 'peek', pageId: link.pageId, destination, anchor: link.anchor }) },
          { separator: true },
          { label: t('editor.copyLink'), icon: Link, onSelect: () => copyPageLink(link.pageId, link.destination) },
        ]} />
      )}
      {link?.kind === 'peek' && linkTitle && (
        <Popover anchor={link.anchor} placement="right-start" label={t('editor.peekTitle', { title: linkTitle })}
          className="page-peek" onClose={close}>
          <div className="page-peek-head">
            <h2 title={linkTitle}>{linkTitle}</h2>
            <button type="button" className="button small" onClick={follow}>
              {t('common.open')}<ArrowUpRight size={14} aria-hidden="true" />
            </button>
            <button type="button" className="icon-button" aria-label={t('common.dismiss')} onClick={close}><X size={16} aria-hidden="true" /></button>
          </div>
          <PagePeekBody key={JSON.stringify([link.pageId, destination])} pageId={link.pageId} destination={destination} />
        </Popover>
      )}
      {body && query && shell && createPortal(<FindBar editor={body} seed={query} onClose={() => setQuery(null)} />, shell)}
      {mounts.map(mount => createPortal(<EmbeddedDatabase pageId={mount.id} editable={canEdit} view={mount.view} />, mount.target, mount.key))}
    </div>
  );
}
