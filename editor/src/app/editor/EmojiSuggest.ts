import { Extension } from '@tiptap/core';
import { PluginKey } from '@tiptap/pm/state';
import Suggestion from '@tiptap/suggestion';
import { loadEmoji, readRecent, rememberEmoji, type EmojiEntry } from '../components/EmojiPicker';
import { t } from '../i18n';
import { renderSuggestion, type MenuItem } from './SuggestionMenu';

const normalize = (value: string) => value.trim().toLowerCase().replace(/\s+/g, ' ');

function rank(entry: EmojiEntry, phrase: string): number {
  const title = normalize(entry.label);
  if (title.startsWith(phrase)) return 0;
  if (title.includes(` ${phrase}`)) return 1;
  if (entry.tags.some((tag) => normalize(tag).startsWith(phrase))) return 2;
  if (title.includes(phrase)) return 3;
  return -1;
}

export function matchEmoji(list: EmojiEntry[], query: string, recent: string[] = []): EmojiEntry[] {
  const phrase = normalize(query);
  if (!phrase) return [];
  const recency = new Map(recent.map((glyph, index) => [glyph, index]));
  const hits: { entry: EmojiEntry; rank: number; recency: number }[] = [];
  for (const entry of list) {
    const score = rank(entry, phrase);
    if (score >= 0) hits.push({ entry, rank: score, recency: recency.get(entry.unicode) ?? Infinity });
  }
  hits.sort((a, b) => a.rank - b.rank || a.recency - b.recency);
  return hits.map(({ entry }) => entry);
}

export const EmojiSuggest = Extension.create({
  name: 'emojiSuggest',
  addProseMirrorPlugins() {
    return [Suggestion<MenuItem, MenuItem>({
      editor: this.editor,
      pluginKey: new PluginKey('emojiSuggest'),
      char: ':',
      allow: ({ editor, state }) => editor.isEditable && !state.selection.$from.parent.type.spec.code
        && !state.selection.$from.marks().some((mark) => mark.type.spec.code || mark.type.name === 'link'),
      async items({ query }) {
        if (!query.trim()) return [];
        return matchEmoji(await loadEmoji(), query, readRecent()).slice(0, 8)
          .map((entry) => ({ id: entry.unicode, title: entry.label, emoji: entry.unicode }));
      },
      command({ editor, range, props }) {
        if (editor.commands.insertContentAt(range, { type: 'text', text: props.id })) rememberEmoji(props.id);
      },
      render: renderSuggestion(() => t('emoji.emoji'), '', () => t('editor.suggestion.actionInsert')),
    })];
  },
});
