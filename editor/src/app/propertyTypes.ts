// How the editor edits a frontmatter key that has no database property: the vault-wide choice of a type, kept by the
// host in `property-types.json` in the vault's own folder (`.basa/`). One store serves every component that reads it.
import { getHost } from '../host/EditorHost';
import { useSyncExternalStore } from 'react';

export type ChosenType = 'text' | 'select' | 'url';

const isChosenType = (value: unknown): value is ChosenType => value === 'select' || value === 'url' || value === 'text';

let known: Record<string, ChosenType> = {};
let loading: Promise<void> | null = null;
const watchers = new Set<() => void>();

function publish(next: Record<string, ChosenType>): void {
  known = next;
  for (const watcher of watchers) watcher();
}

// reads the host's types once, however many callers ask. A failed read is remembered: the types stay empty
function load(): Promise<void> {
  loading ??= new Promise<Record<string, string>>((resolve) => resolve(getHost().readPropertyTypes())).then((stored) => {
    publish(Object.fromEntries(Object.entries(stored).filter(([, type]) => isChosenType(type))) as Record<string, ChosenType>);
  });
  return loading;
}

function subscribe(listener: () => void): () => void {
  watchers.add(listener);
  load().catch(() => {});
  return () => {
    watchers.delete(listener);
  };
}

export function usePropertyTypes(): Record<string, ChosenType> {
  return useSyncExternalStore(subscribe, () => known);
}

// sets the type of `key`, or forgets it for `null`, and writes the whole map to the host. The change shows before
// the write finishes and is not taken back when the write fails
export async function setPropertyType(key: string, type: ChosenType | null): Promise<void> {
  await load();
  const next = { ...known };
  if (type === null) delete next[key];
  else next[key] = type;
  publish(next);
  await getHost().writePropertyTypes(next);
}
