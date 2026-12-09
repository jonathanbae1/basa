// The web view's storage keeps this machine's editor choices (recent emoji, the chosen view of a database, ...) under
// `basa.` keys. An older version used another prefix, which the core names (LEGACY_STORAGE_PREFIX); moveOlderKeys()
// renames those keys once, at start, and keeps a value already stored under the new name.
import { LEGACY_STORAGE_PREFIX } from '../core/loader';

export const STORAGE_PREFIX = 'basa.';

export function moveOlderKeys(storage: Storage = localStorage): void {
  // an empty prefix would match every key: initCore has not filled the constant yet
  if (!LEGACY_STORAGE_PREFIX) throw new Error('moveOlderKeys runs after initCore');
  const older: string[] = [];
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i);
    if (key?.startsWith(LEGACY_STORAGE_PREFIX)) older.push(key);
  }
  for (const key of older) {
    const renamed = STORAGE_PREFIX + key.slice(LEGACY_STORAGE_PREFIX.length);
    const value = storage.getItem(key);
    if (value !== null && storage.getItem(renamed) === null) storage.setItem(renamed, value);
    storage.removeItem(key);
  }
}
