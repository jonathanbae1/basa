// The editor's text lookup. English only: no locale, no preference and no host is read, so these are pure.
import { en } from './strings';
import type { TranslationKey, TranslationParams } from './types';

export type { TranslationKey, TranslationParams } from './types';

const has = (key: string): boolean => Object.hasOwn(en, key);

// the text of `key` with {name} replaced by params.name in one pass, so an inserted value is never read again.
// A key that is not in the dictionary comes back as written (a caller that holds its own text can test for that);
// a {name} with no parameter stays as written.
export function t(key: TranslationKey, params?: TranslationParams): string {
  if (!has(key)) return key;
  const text: string = en[key];
  if (!params) return text;
  return text.replace(/\{([A-Za-z]+)\}/g, (placeholder, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : placeholder,
  );
}

// `key + 'One'` when the count is exactly 1 and the table has it, else `key`; {count} is filled from `count`
export function tp(key: TranslationKey, count: number, params?: TranslationParams): string {
  const one = `${key}One`;
  return t((count === 1 && has(one) ? one : key) as TranslationKey, { count, ...params });
}

// the locale argument of the date formatters
export const dateLocale = (): string => 'en';
