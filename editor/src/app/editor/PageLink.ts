import { InputRule, Node, type Editor, type Range } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import Suggestion from '@tiptap/suggestion';
import { FileText, FilePlus } from 'lucide-react';
import { parseDateKey } from '../../core/daily';
import { parseWikiLink } from '../../core/markdown/parse';
import type { PageId } from '../../core/model';
import { emojiElement } from '../components/Emoji';
import { fallbackPageIcon, ownIcon } from '../components/ownIcon';
import { t } from '../i18n';
import { renderSuggestion, type MenuItem } from './SuggestionMenu';

export const PAGE_DRAG_TYPE = 'application/x-basa-page';
const viewPrefix = 'view=';
export const viewAnchor = (view: string): string => `${viewPrefix}${view}`;
export const viewOfAnchor = (anchor: string | null): string | null => anchor?.startsWith(viewPrefix) ? anchor.slice(viewPrefix.length) : null;

export interface PageLinkOptions {
  getTitle(id: PageId): string | null;
  getIcon?(id: PageId): string | null;
  subscribe(listener: () => void): () => void;
  open(id: PageId, anchor: string | null): void;
  peek?(id: PageId, anchor: string | null, origin: HTMLAnchorElement): void;
  linkMenu?(id: PageId, anchor: string | null, origin: HTMLAnchorElement, point: DOMRect): void;
  findPages(query: string): { id: PageId; title: string; path: string }[];
  createPage(title: string): { id: PageId; done: Promise<boolean> } | null;
  resolveTarget(target: string): PageId | null;
  createFromTarget(target: string): PageId | null;
  renderEmbed(id: PageId, anchor: string | null): string | null;
  mountEmbed?(id: PageId, element: HTMLElement, editable: boolean, view: string | null): (() => void) | null;
}

interface LinkAttrs {
  id: PageId | null;
  label: string | null;
  target: string | null;
  anchor: string | null;
  alias: string | null;
  embed: boolean | null;
}
interface Candidate extends MenuItem {
  page: PageId | null;
  pageTitle: string;
  source: string;
}

export async function removeRefusedLinks(editor: Editor, child: { id: PageId; done: Promise<boolean> }): Promise<void> {
  if (await child.done || editor.isDestroyed) return;
  const ranges: Range[] = [];
  const { state } = editor;
  state.doc.descendants((node, pos, parent, index) => {
    if (node.type.name !== 'pageLink' || node.attrs.id !== child.id) return;
    const next = parent?.maybeChild(index + 1);
    ranges.push({ from: pos, to: pos + node.nodeSize + (next?.text?.startsWith(' ') ? 1 : 0) });
  });
  if (!ranges.length) return;
  const tr = state.tr.setMeta('addToHistory', false);
  for (let i = ranges.length - 1; i >= 0; i--) {
    const { from, to } = ranges[i]!;
    tr.delete(from, to);
  }
  editor.view.dispatch(tr);
}

function withAnchor(title: string, anchor: string | null): string {
  return anchor ? `${title} › ${viewOfAnchor(anchor) ?? anchor}` : title;
}

function dataAttr(name: string) {
  return { default: null, rendered: false, parseHTML: (element: HTMLElement) => element.getAttribute(`data-${name}`) };
}

export const PageLink = Node.create<PageLinkOptions>({
  name: 'pageLink',
  group: 'inline',
  inline: true,
  atom: true,
  addOptions() {
    return {
      getTitle: () => null, subscribe: () => () => {}, open: () => {}, findPages: () => [],
      createPage: () => null, resolveTarget: () => null, createFromTarget: () => null, renderEmbed: () => null,
    };
  },
  addAttributes() {
    return {
      id: dataAttr('page-id'), target: dataAttr('target'), anchor: dataAttr('anchor'), alias: dataAttr('alias'),
      label: { default: null, rendered: false, parseHTML: (element) => element.textContent },
      embed: { default: null, rendered: false, parseHTML: (element) => element.hasAttribute('data-embed') || null },
    };
  },
  parseHTML: () => [{ tag: 'a.page-link', priority: 60 }],
  renderHTML({ node, HTMLAttributes }) {
    const { id, label, target, anchor, alias, embed } = node.attrs as LinkAttrs;
    return ['a', {
      ...HTMLAttributes, class: 'page-link', href: `#/page/${id}`,
      'data-page-id': id, 'data-target': target, 'data-anchor': anchor, 'data-alias': alias,
      'data-embed': embed ? '' : null,
    }, label ?? ''];
  },
  renderText: ({ node }) => node.attrs.label ?? '',
  addInputRules() {
    const options = this.options;
    const type = this.type;
    return [new InputRule({
      find: /(!?)\[\[([^\[\]\n]+)\]\]$/,
      handler({ range, state, match }) {
        const link = parseWikiLink(match[2]!, match[1] === '!');
        if (!link.target) return null;
        const id = options.resolveTarget(link.target);
        const dateMention = state.schema.nodes.dateMention;
        if (!id && dateMention && !link.anchor && !link.alias && !link.embed && parseDateKey(link.target)) {
          state.tr.replaceWith(range.from, range.to, dateMention.create({ date: link.target }));
          return;
        }
        state.tr.replaceWith(range.from, range.to, type.create({
          id, target: id ? null : link.target, label: link.alias ?? (id ? options.getTitle(id) : null) ?? link.target,
          anchor: link.anchor, alias: link.alias, embed: link.embed || null,
        }));
      },
    })];
  },
  addNodeView() {
    const options = this.options;
    return ({ node: initial, editor, getPos }) => {
      let node = initial;
      const a = document.createElement('a');
      const wrap = document.createElement('span');
      const body = document.createElement('span');
      body.className = 'page-embed-body';
      wrap.className = 'page-embed';
      const dom = initial.attrs.embed ? wrap : a;
      dom.contentEditable = 'false';
      if (dom === wrap) wrap.append(a, body);
      let effective: PageId | null = null;
      let currentTitle: string | null = null;
      let stopEmbed: (() => void) | null = null;
      let embedKey = '';
      let preview: string | null = null;

      function draw() {
        const { id, label, target, anchor, alias, embed } = node.attrs as LinkAttrs;
        effective = id ?? (target ? options.resolveTarget(target) : null);
        currentTitle = effective ? options.getTitle(effective) : null;
        const missing = !!effective && currentTitle === null;
        const unresolved = !effective && !!target;
        a.className = 'page-link';
        a.classList.toggle('is-embed', !!embed);
        a.classList.toggle('is-missing', missing);
        a.classList.toggle('is-unresolved', unresolved);
        a.href = effective && !missing ? `#/page/${effective}` : '#';
        a.title = missing ? t('editor.linkTrashed') : target && unresolved ? t('editor.linkCreate', { target }) : currentTitle ?? '';
        if (effective && currentTitle !== null && options.peek) {
          a.title = t('editor.peekHint', { title: currentTitle });
          a.tabIndex = 0;
          a.setAttribute('aria-keyshortcuts', 'Space');
        } else {
          a.removeAttribute('tabindex');
          a.removeAttribute('aria-keyshortcuts');
        }
        a.replaceChildren();
        if (effective && !missing) {
          a.dataset.pageId = effective;
          const icon = ownIcon(options.getIcon?.(effective));
          const element: Element = icon ? emojiElement(icon) : fallbackPageIcon();
          element.classList.add('page-link-icon');
          element.setAttribute('aria-hidden', 'true');
          a.append(element);
        } else delete a.dataset.pageId;
        a.append(alias ?? withAnchor(currentTitle ?? label ?? '', anchor));
        if (!embed) return;

        const view = viewOfAnchor(anchor);
        const editable = editor.isEditable;
        const key = JSON.stringify([effective, anchor, missing, editable]);
        if (key !== embedKey) {
          stopEmbed?.();
          stopEmbed = null;
          preview = null;
          body.replaceChildren();
          embedKey = key;
        }
        if (effective && !missing && !stopEmbed && (anchor === null || view !== null)) {
          if (preview !== null) body.replaceChildren();
          stopEmbed = options.mountEmbed?.(effective, body, editable, view) ?? null;
          if (stopEmbed) preview = null;
          else if (preview !== null) body.innerHTML = preview;
        }
        wrap.classList.toggle('is-live', stopEmbed !== null);
        if (stopEmbed) return;
        const html = effective && !missing ? options.renderEmbed(effective, anchor) : null;
        if (html !== preview) {
          preview = html;
          body.innerHTML = html ?? '';
        }
      }

      function destinationAnchor() {
        const { anchor } = node.attrs as LinkAttrs;
        return viewOfAnchor(anchor) === null ? anchor : null;
      }

      // Option-click must not move ProseMirror's selection before the preview takes focus.
      a.addEventListener('mousedown', (event) => {
        if (event.button === 0 && event.altKey && options.peek) event.preventDefault();
      });
      a.addEventListener('contextmenu', (event) => {
        // The href is an editor route, not a file the browser can open or download.
        event.preventDefault();
        if (!effective || currentTitle === null) return;
        const point = event.clientX || event.clientY ? new DOMRect(event.clientX, event.clientY) : a.getBoundingClientRect();
        options.linkMenu?.(effective, node.attrs.anchor, a, point);
      });
      a.addEventListener('keydown', (event) => {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.isComposing) return;
        if (event.key !== 'Enter' && !(event.key === ' ' && options.peek)) return;
        event.preventDefault();
        event.stopPropagation();
        if (event.repeat) return;
        if (event.key === 'Enter') a.click();
        else if (effective && currentTitle !== null) options.peek?.(effective, destinationAnchor(), a);
      });
      a.addEventListener('click', (event) => {
        event.preventDefault();
        if (options.peek && event.altKey) {
          if (effective && currentTitle !== null) options.peek(effective, destinationAnchor(), a);
          return;
        }
        const { target } = node.attrs as LinkAttrs;
        if (effective) {
          if (currentTitle !== null) options.open(effective, destinationAnchor());
          return;
        }
        if (!target) return;
        const id = options.createFromTarget(target);
        if (!id) return;
        if (editor.isEditable && !editor.isDestroyed) {
          const pos = getPos();
          if (typeof pos === 'number') editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, id, target: null }));
        }
        options.open(id, null);
      });

      draw();
      const unsubscribe = options.subscribe(draw);
      return {
        dom,
        update(next) {
          if (next.type !== node.type || next.attrs.embed !== node.attrs.embed) return false;
          node = next;
          draw();
          return true;
        },
        stopEvent: (event) => event.type === 'click' || (dom === wrap && body.contains(event.target as Node & HTMLElement)),
        ignoreMutation: () => true,
        destroy() { unsubscribe(); stopEmbed?.(); },
      };
    };
  },
  addProseMirrorPlugins() {
    const options = this.options;
    const name = this.name;
    return [Suggestion<MenuItem, MenuItem>({
      editor: this.editor,
      pluginKey: new PluginKey('pageLinkSuggest'),
      char: '[[',
      allowedPrefixes: null,
      allow: ({ editor, state }) => editor.isEditable && !state.selection.$from.parent.type.spec.code,
      findSuggestionMatch({ $position }) {
        const previous = $position.nodeBefore;
        const match = previous?.isText && /(!?)\[\[([^\[\]\r\n]*)$/.exec(previous.text ?? '');
        if (!match) return null;
        return { text: match[0], query: match[2]!, range: { from: $position.pos - match[0].length, to: $position.pos } };
      },
      items({ query, editor }) {
        const { target, anchor } = parseWikiLink(query, false);
        const source = editor.state.selection.$from.nodeBefore?.text?.match(/!?\[\[[^\[\]\r\n]*$/)?.[0] ?? `[[${query}`;
        const pages = options.findPages(target);
        const items: Candidate[] = pages.map(({ id, title, path }) => {
          const emoji = ownIcon(options.getIcon?.(id));
          return { id, page: id, pageTitle: title, source, title: withAnchor(title, anchor), description: path || undefined,
            ...(emoji ? { emoji } : { icon: FileText }) };
        });
        if (target && !pages.some(({ title }) => title.toLowerCase() === target.toLowerCase())) {
          items.push({ id: 'new-page', page: null, pageTitle: target, source, title: t('editor.newSubpage', { title: target }), icon: FilePlus });
        }
        return items;
      },
      command({ editor, range, props }) {
        const { page, pageTitle, source } = props as Candidate;
        const child = page === null ? options.createPage(pageTitle) : null;
        const id = page ?? child?.id;
        if (!id) return;
        const embed = source.startsWith('!');
        const link = parseWikiLink(source.slice(embed ? 3 : 2), embed);
        editor.commands.insertContentAt(range, [
          { type: name, attrs: { id, label: link.alias ?? pageTitle, anchor: link.anchor, alias: link.alias, embed: embed || null } },
          { type: 'text', text: ' ' },
        ]);
        if (child) void removeRefusedLinks(editor, child);
      },
      render: renderSuggestion(() => t('editor.linkToPage'), () => t('editor.noPagesFound'), () => t('editor.suggestion.actionLink')),
    }), new Plugin({ props: {
      handleDOMEvents: {
        drop(view, event) {
          const id = event.dataTransfer?.getData(PAGE_DRAG_TYPE);
          if (!id || !view.editable) return false;
          const label = options.getTitle(id);
          if (label === null) return false;
          const hit = view.posAtCoords({ left: event.clientX, top: event.clientY });
          if (!hit) return false;
          const { schema, doc, tr } = view.state;
          const $pos = doc.resolve(hit.pos);
          const before = $pos.nodeBefore?.text;
          const after = $pos.nodeAfter?.text;
          const insert = [schema.nodes[name]!.create({ id, label })];
          if (before && /\S$/.test(before)) insert.unshift(schema.text(' '));
          if (after && /^\S/.test(after)) insert.push(schema.text(' '));
          if ($pos.parent.inlineContent) tr.insert(hit.pos, insert);
          else tr.insert(hit.pos, schema.nodes.paragraph!.create(null, insert));
          event.preventDefault();
          view.dispatch(tr.scrollIntoView());
          return true;
        },
      },
    } })];
  },
});
