import { lazyOverlay } from './lazyOverlay';

// one emoji of the list that the picker and the `:` suggestions offer
export interface EmojiEntry {
  label: string;
  unicode: string;
  tags: string[];
  group: number;
  order: number;
}

// emojibase's groups, less the skin tones and components (group 2) that nobody picks on their own
export const CATEGORIES: Array<{ group: number; name: string; glyph: string }> = [
  { group: 0, name: 'Smileys', glyph: '😀' },
  { group: 1, name: 'People', glyph: '👋' },
  { group: 3, name: 'Nature', glyph: '🌿' },
  { group: 4, name: 'Food', glyph: '🍎' },
  { group: 5, name: 'Travel', glyph: '✈\uFE0F' },
  { group: 6, name: 'Activities', glyph: '⚽' },
  { group: 7, name: 'Objects', glyph: '💡' },
  { group: 8, name: 'Symbols', glyph: '❤\uFE0F' },
  { group: 9, name: 'Flags', glyph: '🏳\uFE0F' },
];

const RECENT_KEY = 'basa.recentEmoji';
const RECENT_LIMIT = 24;

let loading: Promise<EmojiEntry[]> | undefined;

// The emoji to offer, in the order of the data. The data is a chunk of its own that loads on the first call.
export function loadEmoji(): Promise<EmojiEntry[]> {
  loading ??= import('emojibase-data/en/compact.json').then(({ default: all }) =>
    all.flatMap((entry) =>
      entry.group === undefined || entry.group === 2 || entry.order === undefined
        ? []
        : [{ unicode: entry.unicode, label: entry.label, group: entry.group, order: entry.order, tags: entry.tags ?? [] }],
    ),
  ).catch((error) => {
    loading = undefined;
    throw error;
  });
  return loading;
}

// the emoji picked most recently, newest first
export function readRecent(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]');
    return Array.isArray(stored) ? stored.filter((item): item is string => typeof item === 'string') : [];
  } catch {
    return [];
  }
}

export function rememberEmoji(icon: string): void {
  const recent = [icon, ...readRecent().filter((item) => item !== icon)].slice(0, RECENT_LIMIT);
  localStorage.setItem(RECENT_KEY, JSON.stringify(recent));
}

// every word of the query is part of the label or starts one of the tags
function matches(entry: EmojiEntry, words: string[]): boolean {
  const label = entry.label.toLowerCase();
  return words.every((word) => label.includes(word) || entry.tags.some((tag) => tag.toLowerCase().startsWith(word)));
}

// what the grid lists: the matches of a query over every emoji, else one category, else all of them
export function listFor(all: EmojiEntry[], query: string, category: number | null): EmojiEntry[] {
  if (query !== '') {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return all.filter((entry) => matches(entry, words));
  }
  return category === null ? all : all.filter((entry) => entry.group === category);
}

// the picker is the Base UI Combobox, in a chunk of its own (see lazyOverlay)
export const EmojiPicker = lazyOverlay<{
  anchor: HTMLElement;
  current: string | null;
  onPick: (icon: string | null) => void;
  onClose: () => void;
}>(() => import('./EmojiPickerPanel'));
