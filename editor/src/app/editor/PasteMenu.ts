import { Extension } from '@tiptap/core';
import { Plugin, PluginKey, type EditorState } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { mediaKind, youtubeId } from '../../core/loader';
import { parseRich } from '../../core/richBlocks';
import { fetchLinkPreview } from '../../host/desktop';
import { t } from '../i18n';

const picture = /\.(?:png|jpe?g|gif|webp|svg|avif|bmp)(?:\?[^#]*)?$/i;
const rooted = /^(?:\/(?!\/)|[a-z]:[/\\]|file:\/\/)/i;
const web = /^https?:\/\//i;

export function pastedKind(text: string): 'link' | 'local' | 'picture' | 'youtube' | null {
  if (!text || /\s/.test(text)) return null;
  if (youtubeId(text)) return 'youtube';
  if (web.test(text)) return picture.test(text) ? 'picture' : 'link';
  if (!rooted.test(text)) return null;
  const kind = mediaKind(text);
  return picture.test(text) || kind === 'audio' || kind === 'video' ? 'local' : null;
}

interface PastedRange { from: number; to: number; text: string }
const rangeKey = new PluginKey<PastedRange | null>('pasteMenu');
const choice = { picture: 'editor.pasteShowPicture', youtube: 'editor.pasteEmbedVideo', local: 'editor.pastePlayHere' } as const;

export interface PasteMenuItem {
  label: string;
  run(): void;
}

export interface PastePopup {
  show(view: EditorView, items: PasteMenuItem[]): void;
  close(): void;
  keyDown(event: KeyboardEvent): boolean;
}

// The views with a paste choice on screen: the link toolbar, which a pasted link would open at the same place, waits.
const choosing = new WeakSet<EditorView>();

export function pasteChoiceOpen(view: EditorView): boolean { return choosing.has(view); }

/** The floating choice menu shared by paste alternatives (links, pictures, pasted tables). */
export function createPastePopup(): PastePopup {
  let popup: HTMLElement | null = null;
  let shownIn: EditorView | null = null;
  let stopOutside: (() => void) | null = null;
  let actions: HTMLButtonElement[] = [];
  let items: PasteMenuItem[] = [];
  let active = 0;

  function close() {
    stopOutside?.();
    stopOutside = null;
    popup?.remove();
    popup = null;
    if (shownIn) choosing.delete(shownIn);
    shownIn = null;
    actions = [];
    items = [];
  }

  function activate(index: number) {
    active = index;
    actions.forEach((button, row) => button.classList.toggle('is-active', row === active));
  }

  function show(view: EditorView, choices: PasteMenuItem[]) {
    close();
    items = choices;
    shownIn = view;
    choosing.add(view);
    const owner = view.dom.ownerDocument;
    const menu = owner.createElement('div');
    menu.className = 'menu popover floating-layer paste-menu';
    menu.setAttribute('role', 'menu');
    menu.style.position = 'fixed';
    const anchor = view.coordsAtPos(view.state.selection.head);
    menu.style.left = `${anchor.left}px`;
    menu.style.top = `${anchor.bottom + 4}px`;
    popup = menu;
    actions = choices.map(({ label }) => {
      const button = owner.createElement('button');
      button.type = 'button';
      // Keys stay with the editor instead of tabbing into the transient popup.
      button.tabIndex = -1;
      button.className = 'menu-item';
      button.setAttribute('role', 'menuitem');
      const text = owner.createElement('span');
      text.className = 'menu-label';
      text.textContent = label;
      button.append(text);
      return button;
    });
    function rowAt(event: Event): number {
      const button = (event.target as Element | null)?.closest?.<HTMLButtonElement>('button.menu-item');
      return button ? actions.indexOf(button) : -1;
    }
    menu.addEventListener('pointerover', (event) => {
      const row = rowAt(event);
      if (row !== -1 && row !== active) activate(row);
    });
    menu.addEventListener('mousedown', (event) => { if (rowAt(event) !== -1) event.preventDefault(); });
    menu.addEventListener('click', (event) => {
      const row = rowAt(event);
      if (row === -1) return;
      const item = items[row];
      close();
      item?.run();
    });
    menu.append(...actions);
    owner.body.append(menu);
    activate(0);
    const outside = (event: PointerEvent) => { if (!menu.contains(event.target as Node)) close(); };
    owner.addEventListener('pointerdown', outside, true);
    stopOutside = () => owner.removeEventListener('pointerdown', outside, true);
  }

  return {
    show,
    close,
    keyDown(event) {
      if (!popup) return false;
      if (event.key === 'Escape') close();
      else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') activate((active + 1) % actions.length);
      else if (event.key === 'Enter') actions[active]?.click();
      else return false;
      return true;
    },
  };
}

// The header of a `source` callout holds the address between `|` and `]`, so an address with either cannot be one.
function bookmarkMeta(url: string): string { return `url:${url}|kind:link`; }

function hostName(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return '';
  }
}

// A bookmark replaces the paragraph that holds the link, so it is offered only where a callout can stand in that
// place, and only for an address the core accepts as the source of a callout.
function bookmarkable(state: EditorState, url: string): boolean {
  const { $from } = state.selection;
  const callout = state.schema.nodes.callout;
  const title = hostName(url);
  if (!callout || !title || /[|\]]/.test(url) || $from.parent.type.name !== 'paragraph' || $from.depth < 1) return false;
  return $from.node(-1).canReplaceWith($from.index(-1), $from.indexAfter(-1), callout)
    && 'block' in parseRich('source', '', bookmarkMeta(url), title);
}

function oneLine(text: string | null): string { return (text ?? '').replace(/\s+/g, ' ').trim(); }

export const PasteMenu = Extension.create({
  name: 'pasteMenu',
  addProseMirrorPlugins() {
    const menu = createPastePopup();

    function pasteImage(view: EditorView) {
      const span = rangeKey.getState(view.state);
      if (!span) return;
      const { tr, schema } = view.state;
      const image = schema.nodes.image!.create({ src: span.text, alt: '' });
      view.dispatch(tr.replaceRangeWith(span.from, span.to, image).setMeta(rangeKey, null).scrollIntoView());
    }

    // The page is read only now, by the host, and the link stays in the page while it is read. The link also stays
    // when the person has changed it meanwhile.
    async function makeBookmark(view: EditorView) {
      const span = rangeKey.getState(view.state);
      if (!span) return;
      const preview = await fetchLinkPreview(span.text).catch(() => null);
      const current = rangeKey.getState(view.state);
      if (view.isDestroyed || !current || current.text !== span.text) return;
      const { tr, schema } = view.state;
      const quote = oneLine(preview?.description ?? null);
      const callout = schema.nodes.callout!.create(
        { kind: 'source', meta: bookmarkMeta(span.text), title: oneLine(preview?.title ?? null) || hostName(span.text) },
        schema.nodes.paragraph!.create(null, quote ? schema.text(quote) : null),
      );
      view.dispatch(tr.replaceRangeWith(current.from, current.to, callout).setMeta(rangeKey, null).scrollIntoView());
    }

    function show(view: EditorView, kind: keyof typeof choice | 'link') {
      const keep = { label: t('editor.pasteKeepLink'), run() {} };
      menu.show(view, kind === 'link'
        ? [keep, { label: t('editor.pasteBookmark'), run() { void makeBookmark(view); } }]
        : [{ label: t(choice[kind]), run() { pasteImage(view); } }, keep]);
    }

    return [new Plugin<PastedRange | null>({
      key: rangeKey,
      state: {
        init: () => null,
        apply(tr, previous) {
          const next = tr.getMeta(rangeKey) as PastedRange | null | undefined;
          if (next !== undefined) return next;
          if (!previous || !tr.docChanged) return previous;
          const from = tr.mapping.map(previous.from, 1);
          const to = tr.mapping.map(previous.to, -1);
          return to >= from && tr.doc.textBetween(from, to) === previous.text ? { ...previous, from, to } : null;
        },
      },
      view: () => ({
        update(view, previous: EditorState) {
          if (previous.selection !== view.state.selection || !rangeKey.getState(view.state)) menu.close();
        },
        destroy: menu.close,
      }),
      props: {
        handlePaste(view, event) {
          menu.close();
          const text = event.clipboardData?.getData('text/plain') ?? '';
          const { selection, schema, tr } = view.state;
          if (!selection.empty || !selection.$from.parent.isTextblock || selection.$from.parent.type.spec.code) return false;
          const kind = pastedKind(text);
          if (!kind || (kind === 'link' ? !bookmarkable(view.state, text) : !schema.nodes.image)) return false;
          const { from } = selection;
          const link = kind !== 'local' ? schema.marks.link?.create({ href: text, target: null }) : null;
          tr.replaceSelectionWith(schema.text(text, link ? [link] : []), false);
          // marked before the paste lands, so the link toolbar does not open for the pasted link under the choice
          choosing.add(view);
          view.dispatch(tr.setMeta(rangeKey, { from, to: from + text.length, text }).scrollIntoView());
          show(view, kind);
          return true;
        },
        handleKeyDown(_view, event) {
          return menu.keyDown(event);
        },
      },
    })];
  },
});
