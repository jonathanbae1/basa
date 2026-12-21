import { Extension } from '@tiptap/core';
import type { Node as ProseNode } from '@tiptap/pm/model';
import { Plugin, PluginKey, type Selection } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { remapDecorations } from './changedSpan';

// Long addresses in the text of a page (a Sentry DSN, a tracking link) run over several lines. They are drawn shortened in
// the middle, "https://0123456789abcdef0123456789ab…io/4500000000000001", and the whole address is the hover title of what is
// drawn. This is only a drawing: decorations hide the middle and put an ellipsis in its place, so the document, the
// Markdown file and the clipboard (which ProseMirror fills from the document, not from the screen) keep the whole address.
// The address a cursor is in is drawn whole, so that it can be edited.

// an address of more characters than this is shortened; shorter ones are drawn whole
export const LONG_URL_MIN = 64;
// the characters kept at the start and at the end of a shortened address (the end gives up its leading separators)
export const URL_HEAD = 36;
export const URL_TAIL = 20;

export interface LongUrl {
  from: number;
  to: number;
  url: string;
}

const ADDRESS = /https?:\/\/[^\s<>"'`]+/gi;
const OPENERS: Record<string, string> = { ')': '(', ']': '[', '}': '{' };

// where an address found in the text ends: the punctuation that follows it in a sentence, and a closing bracket nothing
// in the address opened, are not part of it
function addressEnd(text: string): number {
  const count = (within: string, character: string) => within.split(character).length - 1;
  let end = text.length;
  while (end > 0) {
    const last = text[end - 1]!;
    const opener = OPENERS[last];
    if (/[.,;:!?]/.test(last) || (opener !== undefined && count(text.slice(0, end), last) > count(text.slice(0, end), opener))) end -= 1;
    else break;
  }
  return end;
}

// the number of characters kept at the start and at the end of an address, or null when it is drawn whole
export function shortened(url: string): { head: number; tail: number } | null {
  if (url.length <= LONG_URL_MIN) return null;
  let head = URL_HEAD;
  let tail = URL_TAIL;
  // the end does not start with a separator, which the ellipsis would run into (".…" is read as a row of dots)
  while (tail > 1 && /[.:/?&=#@_-]/.test(url[url.length - tail]!)) tail -= 1;
  // never cut between the two halves of a surrogate pair
  if (/[\uD800-\uDBFF]/.test(url[head - 1]!)) head -= 1;
  if (/[\uDC00-\uDFFF]/.test(url[url.length - tail]!)) tail += 1;
  return { head, tail };
}

// the long addresses written as text between two positions of a document, the whole document being 0 to its size: not in
// code, and not those split by a mark in the middle
function longUrlsBetween(doc: ProseNode, from: number, to: number): LongUrl[] {
  const found: LongUrl[] = [];
  doc.nodesBetween(from, to, (node, pos, parent) => {
    if (parent?.type.spec.code) return false;
    if (!node.isText || node.marks.some((mark) => mark.type.spec.code)) return;
    for (const match of node.text!.matchAll(ADDRESS)) {
      const url = match[0].slice(0, addressEnd(match[0]));
      if (shortened(url)) found.push({ from: pos + match.index!, to: pos + match.index! + url.length, url });
    }
  });
  return found;
}

// the long addresses written as text in a document
export function findLongUrls(doc: ProseNode): LongUrl[] {
  return longUrlsBetween(doc, 0, doc.content.size);
}

// whether the selection is in the address, or at either edge of it with no text selected, which is when it is edited; a
// selection that only takes the address along, as a paragraph copied whole, leaves it shortened
export function isBeingEdited(selection: Pick<Selection, 'from' | 'to' | 'empty'>, url: LongUrl): boolean {
  const { from, to, empty } = selection;
  if (empty) return from >= url.from && from <= url.to;
  return (from > url.from && from < url.to) || (to > url.from && to < url.to);
}

function ellipsis(): HTMLElement {
  const dots = document.createElement('span');
  dots.className = 'url-ellipsis';
  // word joiners on both sides: a line is not broken at the ellipsis, only where it could be broken in the address itself
  dots.textContent = '\u2060…\u2060';
  dots.setAttribute('aria-hidden', 'true');
  return dots;
}

// the text a position is in: the addresses of it are drawn again when any of it changes
function textblockAround(doc: ProseNode, pos: number): [number, number] | null {
  const $pos = doc.resolve(pos);
  return $pos.parent.isTextblock ? [$pos.start(), $pos.end()] : null;
}

// what is drawn for each address: the whole of it (the one the selection is looked up by), the middle that is hidden, and
// the ellipsis in its place
function drawn(urls: LongUrl[]): Decoration[] {
  return urls.flatMap((url) => {
    const { head, tail } = shortened(url.url)!;
    return [
      Decoration.inline(url.from, url.to, { class: 'url-long', title: url.url }, { url: url.url }),
      Decoration.inline(url.from + head, url.to - tail, { class: 'url-elided' }),
      Decoration.widget(url.from + head, ellipsis, { side: -1, ignoreSelection: true, key: `url-${url.url}` }),
    ];
  });
}

// every long address is drawn shortened in the state, and the ones the selection is in are taken out when drawing
const key = new PluginKey<DecorationSet>('longUrl');

const plugin = new Plugin<DecorationSet>({
  key,
  state: {
    init: (_, { doc }) => DecorationSet.create(doc, drawn(findLongUrls(doc))),
    apply: (tr, set, old, state) => (tr.docChanged
      ? remapDecorations(set, tr, old.doc, state.doc, textblockAround, (from, to) => drawn(longUrlsBetween(state.doc, from, to)))
      : set),
  },
  props: {
    decorations(state) {
      const all = key.getState(state)!;
      const { selection } = state;
      const edited = all.find(selection.from, selection.to, (spec) => typeof spec.url === 'string')
        .map((deco) => ({ from: deco.from, to: deco.to, url: (deco.spec as { url: string }).url }))
        .filter((url) => isBeingEdited(selection, url));
      if (!edited.length) return all;
      return all.remove(edited.flatMap((url) => all.find(url.from, url.to).filter((deco) => deco.from >= url.from && deco.to <= url.to)));
    },
  },
});

export const LongUrl = Extension.create({
  name: 'longUrl',
  addProseMirrorPlugins: () => [plugin],
});
