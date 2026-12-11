// The editor's text lookup. The language is chosen once, when the editor starts (`initLocale`, called by main.tsx
// before anything is drawn), from the languages the host reports: `navigator.languages` lists the person's languages in
// order of preference in a browser or a web view. A language the editor has no table for, or a host that reports
// none, gives English. A key a table lacks is read from the English one. Until `initLocale` has run the language is
// English, which is what the tests and a host that never calls it get.
import { en } from './strings';
import type { TranslationKey, TranslationParams } from './types';

export type { TranslationKey, TranslationParams } from './types';

type Table = Readonly<Partial<Record<TranslationKey, string>>>;

// The tables other than English are separate chunks, fetched only when their language is chosen, so that they add
// nothing to what an English start-up loads.
const loaders = {
  en: async (): Promise<Table> => en,
  ko: async (): Promise<Table> => (await import('./strings.ko')).ko,
} as const;

export type Locale = keyof typeof loaders;

let locale: Locale = 'en';
let active: Table = en;

const has = (table: Table, key: string): boolean => Object.hasOwn(table, key);

// the first of `languages` (BCP 47 tags such as `ko-KR` or `en`) that has a table, else English
export function pickLocale(languages: readonly string[]): Locale {
  for (const tag of languages) {
    const language = tag.toLowerCase().split(/[-_]/, 1)[0]!;
    if (Object.hasOwn(loaders, language)) return language as Locale;
  }
  return 'en';
}

// Chooses the language from `languages` (the host's, by default) and loads its table. Call it once before the first
// text is read; the tests call it again to read another language.
export async function initLocale(languages: readonly string[] = typeof navigator === 'undefined' ? [] : navigator.languages): Promise<void> {
  const next = pickLocale(languages);
  active = await loaders[next]();
  locale = next;
}

// the table `key` is read from: the active language's when it has the key, else English's, else none
function tableOf(key: string): Table | undefined {
  if (has(active, key)) return active;
  return has(en, key) ? en : undefined;
}

// `text` with {name} replaced by params.name in one pass, so an inserted value is never read again; a {name} with no
// parameter stays as written
function fill(text: string, params: TranslationParams | undefined): string {
  if (!params) return text;
  return text.replace(/\{([A-Za-z]+)\}/g, (placeholder, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : placeholder,
  );
}

// the text of `key`. A key that is not in the dictionary comes back as written (a caller that holds its own text can
// test for that).
export function t(key: TranslationKey, params?: TranslationParams): string {
  const table = tableOf(key);
  return table ? fill(table[key]!, params) : key;
}

// `key + 'One'` when the count is exactly 1 and the language the text comes from has it, else `key`; {count} is
// filled from `count`
export function tp(key: TranslationKey, count: number, params?: TranslationParams): string {
  const table = tableOf(key);
  if (!table) return key;
  const one = `${key}One` as TranslationKey;
  return fill(table[count === 1 && has(table, one) ? one : key]!, { count, ...params });
}

// the locale argument of the date formatters
export const dateLocale = (): string => locale;
