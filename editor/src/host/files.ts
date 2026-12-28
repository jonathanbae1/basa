import { getMirror } from './mirror';
import { getHost } from './EditorHost';

// the files the person picks in the system's dialog; `accept` is a list of types as an input element takes it
export function pickFiles(accept: string, multiple: boolean): Promise<File[]> {
  return getHost().pickFiles(accept, multiple);
}

export function settlePickedFiles(files: File[], outcome: 'inserted' | 'cancelled' | 'failed'): void {
  getHost().settlePickedFiles(files, outcome);
}

// the id of a page in the vault format: twelve random bytes as sixteen base64url characters, so no padding is left
export function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(12));
  return btoa(String.fromCharCode(...bytes)).replaceAll('+', '-').replaceAll('/', '_');
}

// an id that no page of the index has
export function newPageId(): string {
  let id = newId();
  while (id in getMirror().pages) id = newId();
  return id;
}
