import type { en } from './strings';

// exactly the keys of the dictionary, so a misspelt literal does not compile
export type TranslationKey = keyof typeof en;
// the values that fill {name} in the text
export type TranslationParams = Record<string, string | number>;
